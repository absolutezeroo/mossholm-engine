//! Headless, authoritative game server (Bevy without rendering, fixed-step loop).
//!
//! It validates every client intent against its own state (one reader routes them,
//! `intents.rs`); see `crates/game_server/AGENTS.md` for the rules.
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
//! world is generated on demand around the players ([`world`]). Every tick is measured
//! ([`metrics`]); the `game` binary reads the measurements with [`publish_metrics`].

pub mod appearance;
pub mod cheats;
pub mod command;
pub mod commands;
mod config;
pub mod edit;
pub mod failures;
pub mod far;
mod intents;
mod inventory;
pub mod lan;
pub mod log_writer;
pub mod metrics;
pub mod player_interest;
pub mod roles;
pub mod schedule;
mod session;
pub mod shutdown;
pub mod signals;
mod startup;
pub mod streaming;
#[cfg(test)]
mod test_support;
pub mod world;

pub use config::{
    DEFAULT_BIND_ADDR, DEFAULT_CONFIG_PATH, DEFAULT_MAX_PLAYERS, Exposure, ExposureError,
    LOAD_TEST_MAX_PLAYERS, LoadedConfig, MAX_PLAYERS, NetcodeKey, ServerConfig, check_exposure,
    env, load_dedicated, load_integrated, process_env,
};
/// The server's decisions on edits, for the `game` binary's block inspector (audit D12 O02-c).
pub use edit::{EditDecision, ObservedEdit, publish_edit_decisions};
pub use inventory::{HeldStack, Inventory, InventoryLimits, ItemIds};
pub use metrics::{
    MetricsFile, MetricsFileError, Percentiles, ServerMetrics, SlowTickSettings, TickHistograms,
    TickPhase, TickTimes, TickWork, publish_metrics, start_metrics_file,
};
pub use session::{
    ContentSnapshot, HostLink, JoinLimits, JoinRefusal, LanIdentities, LastSaved, LinkIdentity,
    LinkPhase, Placing, PlayerIds, PreGameViolations, SessionPlayer, Sessions, WorldContentError,
    insert_world_registry,
};
pub use shutdown::{
    FinalSave, FinalSaveReport, RunOutcome, ShutdownSettings, Stopping, run, running,
};
pub use startup::{
    add_server_plugins, follow_content_change, game_to_load, generate_world, insert_content_rules,
    insert_default_role_flight, insert_initial_admins, insert_world_rules, load_content,
    load_player_looks, log_world, start_netcode,
};
pub use world::{
    ChunkMessages, ChunkPayloadError, ContentChange, DatabaseReport, LoadedWorld, OpenedStore,
    OpenedWorld, PackWorldgen, ServerSky, ServerWorld, SkyFacts, SpawnPoint, WorldClock,
    WorldCloser, WorldDatabase, WorldDatabaseError, WorldFolderError, WorldLimits, WorldLock,
    WorldRules, chunk_data, open_existing_world, open_world, open_world_database,
};
/// A world's missing content (ADR 0037): checked before its database opens, removed with
/// consent after a verified backup.
pub mod missing_content {
    pub use crate::world::{
        BACKUPS_DIR, ContentStatus, MissingContentError, MixedCell, PendingRemoval, RemovalPlan,
        RemovalReport, WorldCheck, WorldCheckError, apply_removal, check_missing_content,
        check_world, content_status, open_world_store,
    };
}

/// A world whose chunks around the spawn point cannot be read: refused, then repaired with
/// consent after a verified backup (ADR 0037, amendment of 2026-12-23).
pub mod spawn_repair {
    pub use crate::world::{DamagedSpawn, SpawnRepairError, damaged_spawn};
}

/// The world store the menus use (step M0-5): the worlds of a worlds folder listed, created
/// and deleted, without Bevy.
pub mod world_store {
    pub use crate::world::{
        DELETING_FILE, MAX_DISPLAY_NAME_CHARS, NewWorld, StoreError, WorldEntry, WorldStatus,
        create, delete, display_name_or, folder_ids, list, slug, validate_display_name,
    };
}

use bevy::prelude::*;
use game_net::NetServerPlugin;
use game_sim::{LocalTickPlugin, SimPlugin};

/// lightyear's server and the shared protocol, the simulation driven by lightyear's tick, the
/// client lifecycle (player spawn), edits, chunk streaming, the far view's tiles, on-demand
/// generation and unloading of the world, and the tick measurement with its slow-tick log ([`metrics`]).
pub struct ServerPlugin;

impl Plugin for ServerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NetServerPlugin)
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            // The UDP guards: outside peers ignored, unauthenticated links reaped (LAN-1).
            .add_plugins(lan::plugin)
            .add_plugins(cheats::plugin)
            // Which players each client receives (ADR 0032).
            .add_plugins(player_interest::plugin)
            // The stages of the tick in `Update`, which every plugin below puts its systems in.
            .add_plugins(schedule::plugin)
            .add_plugins((
                session::plugin,
                edit::plugin,
                intents::plugin,
                appearance::plugin,
                commands::plugin,
                // What players hold, and the ids of new stacks.
                inventory::plugin,
                streaming::plugin,
                // The far view (ADR 0046): after the chunks, from what they leave.
                far::plugin,
                world::plugin,
                metrics::plugin,
                shutdown::plugin,
            ));
    }
}
