//! Server binary: settings, content and world generation, UDP + netcode, then the tick loop.
//! File and socket I/O live here, not in the library.

use std::env::VarError;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::Context as _;
use bevy::app::ScheduleRunnerPlugin;
use bevy::log::LogPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{info, warn};
use bevy::prelude::{App, MinimalPlugins, PluginGroup as _, default};
use game_content::WorldgenSettings;
use game_net::PROTOCOL_ID;
use game_server::{Exposure, ServerConfig, ServerPlugin, ServerWorld, env};
use game_sim::{Blocks, TICK_DURATION};
use game_voxel::BlockRegistry;
use game_worldgen::WorldGenerator;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer, ServerUdpIo, Start};
use lightyear::prelude::{Linked, LocalAddr};

/// Simultaneous connections accepted by netcode.
const MAX_CLIENTS: usize = 16;

fn main() -> anyhow::Result<()> {
    let mut app = App::new();
    // A failing system or observer is logged, never a crash (AGENTS.md).
    // ponytail: no error metric yet; add a counter with the metrics endpoint.
    app.set_error_handler(bevy::ecs::error::error).add_plugins((
        // One frame per tick: without a wait, the runner spins a core at 100%.
        MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(TICK_DURATION)),
        LogPlugin::default(),
        ServerPlugin,
    ));

    // A set but non-Unicode variable reads as "", which no setting accepts: never a silent
    // fallback to a default (the public dev key, for one).
    let (config, exposure) = ServerConfig::from_env(|name| match std::env::var(name) {
        Err(VarError::NotPresent) => None,
        value => Some(value.unwrap_or_default()),
    })?;
    if exposure != Exposure::Loopback {
        warn!(
            addr = %config.addr,
            ?exposure,
            "{}=1: server reachable from the local network. lightyear 0.31.0 lets any connected \
             client exhaust memory (barrier X1, INV-20): never forward this port or expose it \
             beyond a trusted LAN",
            env::ALLOW_LAN
        );
    }
    if config.private_key == game_net::DEV_PRIVATE_KEY {
        info!(
            "netcode: development key (set {} for another key)",
            env::NETCODE_KEY
        );
    }

    let (registry, worldgen) = load_core_pack()?;
    let started = Instant::now();
    let generator =
        WorldGenerator::new(config.seed, &worldgen, &registry).context("world generator")?;
    let world = ServerWorld::generate(&generator, config.radius).context("generating the world")?;
    info!(
        seed = config.seed,
        worldgen_version = worldgen.version,
        radius = config.radius,
        chunks = world.messages.0.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "world generated"
    );
    app.insert_resource(Blocks(registry));
    world.insert_into(&mut app);
    app.finish();
    app.cleanup();

    let server = app
        .world_mut()
        .spawn((
            NetcodeServer::new(NetcodeConfig {
                protocol_id: PROTOCOL_ID,
                private_key: config.private_key,
                // ponytail: every connection queues the whole world (no window before S2);
                // the cap bounds that memory. Default is 256.
                max_clients: MAX_CLIENTS,
                ..default()
            }),
            LocalAddr(config.addr),
            ServerUdpIo,
        ))
        .id();
    app.world_mut().trigger(Start { entity: server });
    app.world_mut().flush();
    // The bind runs in an observer: its error went to the error handler above.
    let bound = app
        .world()
        .get::<LocalAddr>(server)
        .map_or(config.addr, |a| a.0);
    anyhow::ensure!(
        app.world().get::<Linked>(server).is_some(),
        "could not bind UDP {} (see the error above)",
        config.addr
    );
    info!(%bound, protocol_id = PROTOCOL_ID, "server listening");

    app.run();
    Ok(())
}

/// Loads the base game content (`content/core`): its blocks and its world generator
/// settings. The content dir defaults to the repo's `content/`; override it with
/// `VOXEL_CONTENT_DIR`.
fn load_core_pack() -> anyhow::Result<(BlockRegistry, WorldgenSettings)> {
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
