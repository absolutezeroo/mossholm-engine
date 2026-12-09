//! Startup steps shared by the dedicated binary (`main.rs`) and the integrated server of the
//! `game` binary (ADR 0018): content loading, the spawn area's generation, the app's plugins, and the
//! started netcode server entity. Logging is the caller's: the dedicated binary adds
//! `LogPlugin`, the integrated server relies on the client's.

use std::path::Path;
use std::time::Instant;

use anyhow::Context as _;
use bevy::app::ScheduleRunnerPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{debug, info};
use bevy::prelude::{App, Bundle, Entity, MinimalPlugins, PluginGroup as _};
use game_content::WorldgenSettings;
use game_sim::TICK_DURATION;
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};

use crate::{ServerConfig, ServerPlugin, ServerWorld};

/// The server's plugins, one frame per tick when the app runs: an error handler that logs
/// (a failing system or observer is never a crash, AGENTS.md), `MinimalPlugins` and
/// [`ServerPlugin`], then the limits of `config` as resources
/// ([`EditLimits`](crate::edit::EditLimits),
/// [`InputLimits`](game_net::InputLimits),
/// [`StreamingLimits`](crate::streaming::StreamingLimits),
/// [`WorldLimits`](crate::WorldLimits), [`FlightPolicy`](crate::FlightPolicy)). No
/// `LogPlugin`, no transport.
pub fn add_server_plugins<'a>(app: &'a mut App, config: &ServerConfig) -> &'a mut App {
    // ponytail: no error metric yet; add a counter with the metrics endpoint.
    app.set_error_handler(bevy::ecs::error::error)
        .add_plugins((
            // Without a wait, the runner spins a core at 100%.
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(TICK_DURATION)),
            ServerPlugin,
        ))
        // After the plugins, which initialize them to the defaults.
        .insert_resource(config.edit_limits())
        .insert_resource(config.input_limits())
        .insert_resource(config.streaming_limits())
        .insert_resource(config.world_limits())
        .insert_resource(config.flight_policy())
}

/// Loads the base game content (`content_dir/core`): its blocks and its world generator
/// settings. `content_dir` is the server setting (`VOXEL_CONTENT_DIR`, default the repo's
/// `content/`).
pub fn load_core_pack(content_dir: &Path) -> anyhow::Result<(BlockRegistry, WorldgenSettings)> {
    let dir = content_dir.join("core");
    let read = |file: &str| {
        let path = dir.join(file);
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    };
    let registry = game_content::load_core_pack(
        &dir.display().to_string(),
        &read("pack.ron")?,
        &read_block_files(&dir.join("blocks"))?,
    )
    .context("loading the core content pack")?;
    let worldgen = game_content::load_worldgen(&read("worldgen.ron")?, &registry)
        .context("loading the core world generator settings")?;
    Ok((registry, worldgen))
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder, for
/// [`game_content::load_core_pack`], which validates the names: every entry except dotfiles
/// (editor swap files), a subfolder as `name/` so that it is reported, **sorted by name**
/// (`read_dir` order is unspecified).
// ponytail: same lines as `read_block_files` in `game_client::content` and in
// `game_worldgen`'s `worldmap` example (the client may not depend on the server and
// `game_content` does no I/O); keep the three identical, each has the same test. The client's
// goes away once it receives the registry from the server (ADR 0012).
fn read_block_files(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            files.push((format!("{name}/"), String::new()));
        } else {
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            files.push((name, contents));
        }
    }
    files.sort();
    Ok(files)
}

/// Builds the world generator of the configured seed, places the spawn point and generates
/// the spawn area (see [`ServerWorld::new`]), synchronously, and logs how long it took. The
/// rest of the world is generated on demand once the app runs. The seed is logged at `debug`
/// only: it reveals the whole world.
pub fn generate_world(
    config: &ServerConfig,
    registry: &BlockRegistry,
    worldgen: &WorldgenSettings,
) -> anyhow::Result<ServerWorld> {
    let (seed, radius) = (config.seed.value, config.spawn_pregen_radius.value);
    let started = Instant::now();
    let generator = WorldGenerator::new(seed, worldgen, registry)
        .context("world generator")?
        .with_column_cache(config.worldgen_column_cache.value);
    let world = ServerWorld::new(generator, radius).context("generating the spawn area")?;
    debug!(seed, origin = %config.seed.origin, "world seed");
    info!(
        worldgen_version = worldgen.version,
        spawn_pregen_radius = radius,
        chunks = world.messages.0.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "spawn area generated"
    );
    Ok(world)
}

/// Spawns the netcode server entity with `transport` (e.g. a UDP socket; nothing for an
/// in-memory server whose links are spawned by the caller) and starts it. Call after
/// `finish()`/`cleanup()`. Errors of the start observers (a failed bind) go to the app's
/// error handler: check the entity afterwards.
pub fn start_netcode(app: &mut App, config: NetcodeConfig, transport: impl Bundle) -> Entity {
    let world = app.world_mut();
    let server = world.spawn((NetcodeServer::new(config), transport)).id();
    world.trigger(Start { entity: server });
    world.flush();
    server
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_content::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};

    #[test]
    fn the_repository_core_pack_loads_from_disk() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (registry, _) = load_core_pack(content).unwrap();
        let embedded =
            game_content::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap();
        assert_eq!(registry, embedded);
    }

    #[test]
    fn block_listing_is_sorted_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_server_blocks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("wood")).unwrap();
        for (name, contents) in [
            ("stone.ron", "s"),
            (".stone.ron.swp", "x"),
            ("air.ron", "a"),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        let files = read_block_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            files.unwrap(),
            [
                ("air.ron".to_owned(), "a".to_owned()),
                ("stone.ron".to_owned(), "s".to_owned()),
                ("wood/".to_owned(), String::new()),
            ]
        );
    }
}
