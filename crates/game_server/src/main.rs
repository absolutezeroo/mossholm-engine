//! Dedicated server binary: settings, content and world generation, UDP + netcode, then the
//! tick loop. The steps shared with the `game` binary's integrated server are in the library
//! (`startup.rs`).

use std::env::VarError;

use bevy::log::LogPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{info, warn};
use bevy::prelude::{App, default};
use game_net::PROTOCOL_ID;
use game_server::{Exposure, ServerConfig, env};
use game_sim::Blocks;
use lightyear::prelude::server::{NetcodeConfig, ServerUdpIo};
use lightyear::prelude::{Linked, LocalAddr};

/// Simultaneous connections accepted by netcode.
const MAX_CLIENTS: usize = 16;

fn main() -> anyhow::Result<()> {
    let mut app = App::new();
    // First, so that everything below logs.
    app.add_plugins(LogPlugin::default());
    game_server::add_server_plugins(&mut app);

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

    let (registry, worldgen) = game_server::load_core_pack()?;
    let world = game_server::generate_world(config.seed, config.radius, &registry, &worldgen)?;
    app.insert_resource(Blocks(registry));
    world.insert_into(&mut app);
    app.finish();
    app.cleanup();

    let server = game_server::start_netcode(
        &mut app,
        NetcodeConfig {
            protocol_id: PROTOCOL_ID,
            private_key: config.private_key,
            // ponytail: every connection queues the whole world (no window before S2);
            // the cap bounds that memory. Default is 256.
            max_clients: MAX_CLIENTS,
            ..default()
        },
        (LocalAddr(config.addr), ServerUdpIo),
    );
    // The bind runs in an observer: its error went to the error handler.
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
