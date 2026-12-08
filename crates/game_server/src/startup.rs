//! Startup steps shared by the dedicated binary (`main.rs`) and the integrated server of the
//! `game` binary (ADR 0018): content loading, world generation, the app's plugins, and the
//! started netcode server entity. Logging is the caller's: the dedicated binary adds
//! `LogPlugin`, the integrated server relies on the client's.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Context as _;
use bevy::app::ScheduleRunnerPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::info;
use bevy::prelude::{App, Bundle, Entity, MinimalPlugins, PluginGroup as _};
use game_content::WorldgenSettings;
use game_sim::TICK_DURATION;
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, Start};

use crate::{ServerPlugin, ServerWorld};

/// The server's plugins, one frame per tick when the app runs: an error handler that logs
/// (a failing system or observer is never a crash, AGENTS.md), `MinimalPlugins` and
/// [`ServerPlugin`]. No `LogPlugin`, no transport.
pub fn add_server_plugins(app: &mut App) -> &mut App {
    // ponytail: no error metric yet; add a counter with the metrics endpoint.
    app.set_error_handler(bevy::ecs::error::error).add_plugins((
        // Without a wait, the runner spins a core at 100%.
        MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(TICK_DURATION)),
        ServerPlugin,
    ))
}

/// Loads the base game content (`content/core`): its blocks and its world generator
/// settings. The content dir defaults to the repo's `content/`; override it with
/// `VOXEL_CONTENT_DIR`.
pub fn load_core_pack() -> anyhow::Result<(BlockRegistry, WorldgenSettings)> {
    // ponytail: moved from `main.rs` unchanged; move VOXEL_CONTENT_DIR into the layered
    // configuration (ADR 0020, step C1).
    let dir = std::env::var_os("VOXEL_CONTENT_DIR")
        .map_or_else(
            || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
            PathBuf::from,
        )
        .join("core");
    let read = |file: &str| {
        let path = dir.join(file);
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    };
    let registry = game_content::load_core_pack(&read("pack.ron")?, &read("blocks.ron")?)
        .context("loading the core content pack")?;
    let worldgen = game_content::load_worldgen(&read("worldgen.ron")?, &registry)
        .context("loading the core world generator settings")?;
    Ok((registry, worldgen))
}

/// Generates the world of `seed` (see [`ServerWorld::generate`]) and logs how long it took.
pub fn generate_world(
    seed: u64,
    radius: i32,
    registry: &BlockRegistry,
    worldgen: &WorldgenSettings,
) -> anyhow::Result<ServerWorld> {
    let started = Instant::now();
    let generator = WorldGenerator::new(seed, worldgen, registry).context("world generator")?;
    let world = ServerWorld::generate(&generator, radius).context("generating the world")?;
    info!(
        seed,
        worldgen_version = worldgen.version,
        radius,
        chunks = world.messages.0.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "world generated"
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
