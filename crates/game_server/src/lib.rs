//! Headless, authoritative game server (Bevy without rendering, fixed-step loop).
//!
//! It validates every client intent against its own state; see `crates/game_server/AGENTS.md`.
//! The binary (`main.rs`) reads the settings, binds the UDP socket and runs the app; the
//! `game` binary runs the same app on a thread with an in-memory link (integrated server,
//! ADR 0018). This library holds what both share and everything a test can run in-process.
//!
//! Wiring: a [`ServerConfig`] ([`load_dedicated`] / [`load_integrated`]),
//! [`add_server_plugins`] (or `MinimalPlugins` + [`ServerPlugin`] with default limits), the
//! [`game_sim::Blocks`] resource, the world folder opened or created ([`open_world`]: seed and
//! generator settings from its `world.ron`, its [`WorldLock`] inserted as a resource), a
//! [`ServerWorld`] ([`generate_world`]: spawn area generated, `insert_into`), then a started
//! netcode server entity on any transport ([`start_netcode`]). The rest of the
//! world is generated on demand around the players ([`world`]). Every tick is measured
//! ([`metrics`]); the `game` binary reads the measurements with [`publish_metrics`].

mod config;
pub mod edit;
pub mod metrics;
mod session;
mod startup;
pub mod streaming;
pub mod world;

pub use config::{
    CONFIG_VERSION, DEFAULT_BIND_ADDR, DEFAULT_CONFIG_PATH, DEFAULT_SEED, Exposure, ExposureError,
    LoadedConfig, MAX_PLAYERS, NetcodeKey, ServerConfig, ServerConfigLayer, Sources,
    check_exposure, env, load_dedicated, load_integrated, process_env,
};
pub use metrics::{ServerMetrics, SlowTickSettings, TickTimes, TickWork, publish_metrics};
pub use session::FlightPolicy;
pub use startup::{add_server_plugins, generate_world, load_core_pack, log_world, start_netcode};
pub use world::{
    ChunkMessages, ChunkPayloadError, OpenedWorld, PackWorldgen, ServerWorld, SpawnPoint,
    WorldFolderError, WorldLimits, WorldLock, chunk_data, open_world,
};

use bevy::prelude::*;
use game_net::NetServerPlugin;
use game_sim::{LocalTickPlugin, SimPlugin};

// Placeholder: remove once the crate actually uses this dependency.
use game_persistence as _;

/// lightyear's server and the shared protocol, the simulation driven by lightyear's tick, the
/// client lifecycle (player spawn), edits, chunk streaming, on-demand generation and
/// unloading of the world, and the tick measurement with its slow-tick log ([`metrics`]).
pub struct ServerPlugin;

impl Plugin for ServerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NetServerPlugin)
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .add_plugins((
                session::plugin,
                edit::plugin,
                streaming::plugin,
                world::plugin,
                metrics::plugin,
            ));
    }
}
