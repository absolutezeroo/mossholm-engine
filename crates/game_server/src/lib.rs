//! Headless, authoritative game server (Bevy without rendering, fixed-step loop).
//!
//! It validates every client intent against its own state; see `crates/game_server/AGENTS.md`.
//! The binary (`main.rs`) reads the settings and the content, generates the world, binds the
//! UDP socket and runs the app; this library holds everything a test can run in-process.
//!
//! Wiring: `MinimalPlugins`, [`ServerPlugin`], the [`game_sim::Blocks`] resource, a
//! [`ServerWorld`] (`insert_into`), then a started netcode server entity on any transport.

mod config;
pub mod edit;
mod session;
pub mod streaming;
mod world;

pub use config::{
    ConfigError, DEFAULT_RADIUS, DEFAULT_SEED, Exposure, ExposureError, MAX_RADIUS, ServerConfig,
    check_exposure, env,
};
pub use world::{ChunkMessages, ServerWorld, SpawnPoint, chunk_data};

use bevy::prelude::*;
use game_net::NetServerPlugin;
use game_sim::{LocalTickPlugin, SimPlugin};

// Placeholder: remove once the crate actually uses this dependency.
use game_persistence as _;

/// lightyear's server and the shared protocol, the simulation driven by lightyear's tick, and
/// the client lifecycle (player spawn, world push).
pub struct ServerPlugin;

impl Plugin for ServerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NetServerPlugin)
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .add_plugins((session::plugin, edit::plugin));
    }
}
