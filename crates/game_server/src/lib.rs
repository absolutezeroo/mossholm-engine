//! Headless, authoritative game server (Bevy without rendering, fixed-step loop).
//!
//! It validates every client intent against its own state; see `crates/game_server/AGENTS.md`.
//! The binary (`main.rs`) reads the settings, binds the UDP socket and runs the app; the
//! `game` binary runs the same app on a thread with an in-memory link (integrated server,
//! ADR 0018). This library holds what both share and everything a test can run in-process.
//!
//! Wiring: a [`ServerConfig`] ([`load_dedicated`] / [`load_integrated`]),
//! [`add_server_plugins`] (or `MinimalPlugins` + [`ServerPlugin`] with default limits), the
//! world folder opened or created ([`open_world`]: seed and generator settings from its
//! `world.ron`, its [`WorldLock`] taken), then its database ([`open_world_database`]: the
//! world's block registry from its name table, inserted as the [`game_sim::Blocks`] resource,
//! the [`WorldDatabase`] resource, and a [`WorldCloser`] to close after the app returns), a
//! [`ServerWorld`] ([`generate_world`]: spawn area generated, `insert_into`), then a started
//! netcode server entity on any transport ([`start_netcode`]). The rest of the
//! world is generated on demand around the players ([`world`]).

mod config;
pub mod edit;
mod session;
mod startup;
pub mod streaming;
pub mod world;

pub use config::{
    CONFIG_VERSION, DEFAULT_BIND_ADDR, DEFAULT_CONFIG_PATH, DEFAULT_SEED, Exposure, ExposureError,
    LoadedConfig, MAX_PLAYERS, NetcodeKey, ServerConfig, ServerConfigLayer, Sources,
    check_exposure, env, load_dedicated, load_integrated, process_env,
};
pub use session::FlightPolicy;
pub use startup::{add_server_plugins, generate_world, load_core_pack, log_world, start_netcode};
pub use world::{
    ChunkMessages, ContentChange, DatabaseReport, LoadedWorld, OpenedStore, OpenedWorld,
    PackWorldgen, ServerWorld, SpawnPoint, WorldCloser, WorldDatabase, WorldDatabaseError,
    WorldFolderError, WorldLimits, WorldLock, chunk_data, open_world, open_world_database,
};

use bevy::prelude::*;
use game_net::NetServerPlugin;
use game_sim::{LocalTickPlugin, SimPlugin};

/// lightyear's server and the shared protocol, the simulation driven by lightyear's tick, the
/// client lifecycle (player spawn), edits, chunk streaming, and on-demand generation and
/// unloading of the world.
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
            ));
    }
}
