//! Headless, authoritative game server (Bevy without rendering, fixed-step loop).
//!
//! It validates every client intent against its own state (one reader routes them,
//! `intents.rs`); see `crates/game_server/AGENTS.md` for the rules.
//! The binary (`main.rs`) reads the settings, binds the UDP socket and runs the app; the
//! `game` binary runs the same app on a thread with an in-memory link (integrated server,
//! ADR 0018). This library holds what both share and everything a test can run in-process.
//! Its modules are private: what the binaries, the other crates' tests and the examples use is
//! exported here by name, so the compiler names what nothing uses any more.
//!
//! Wiring: a [`ServerConfig`] ([`load_dedicated`] / [`load_integrated`]),
//! [`add_server_plugins`] (or `MinimalPlugins` + [`ServerPlugin`] with default limits), the
//! world folder opened or created ([`open_world`]: seed and generator settings from its
//! `world.ron`, its [`WorldLock`] taken), then its database ([`open_world_database`]: the
//! world's block registry from its name table, inserted as the [`game_sim::Blocks`] resource,
//! the [`WorldDatabase`] resource, and a [`WorldCloser`] to close after the app returns), a
//! [`ServerWorld`] ([`generate_world`]: spawn area generated, `insert_into`), then a started
//! netcode server entity on any transport ([`start_netcode`]). The rest of the
//! world is generated on demand around the players (`world.rs`). Every tick is measured
//! (`metrics.rs`); the `game` binary reads the measurements with [`publish_metrics`].

mod appearance;
mod between_players;
mod cheats;
mod command;
mod commands;
mod config;
mod consuming;
mod creatures;
mod danger;
mod drawing;
mod edit;
mod effects;
mod emotes;
mod explain;
mod exposure;
mod failures;
mod far;
mod flights;
mod gauges;
mod gaze;
mod intents;
mod interrupted;
mod inventory;
mod item_use;
mod joining;
mod lan;
pub mod log_writer;
mod loot;
mod lying;
mod mechanisms;
mod metrics;
mod mode_switch;
mod opening;
mod pack_files;
mod passage;
mod pack_lab;
mod player_interest;
mod protected;
mod rate;
mod realm;
mod realms;
mod rights;
mod roles;
mod round_robin;
mod schedule;
mod screens;
mod scripts;
mod sending;
mod session;
mod shutdown;
pub mod signals;
mod skies;
mod startup;
mod streaming;
mod striking;
#[cfg(test)]
mod test_support;
mod ticks;
mod trail;
mod waiting;
mod world;

pub use appearance::{AppearanceRequest, DEFAULT_APPEARANCE_COOLDOWN_TICKS, PlayerLooks};
pub use between_players::PlayersHarmPlayers;
pub use command::CommandSpec;
pub use commands::{
    AppCommandExt, BASIC, CommandCall, CommandLimiter, CommandLimits, CommandResult, ConsoleInput,
    DEFAULT_COMMAND_REFILL_TICKS, OperatorConsole, console_channel, start_operator_console,
};
pub use config::{
    DEFAULT_BIND_ADDR, DEFAULT_CONFIG_PATH, DEFAULT_MAX_PLAYERS, LOAD_TEST_MAX_PLAYERS,
    LoadedConfig, MAX_PLAYERS, NetcodeKey, ServerConfig, env, load_dedicated, load_integrated,
    process_env,
};
pub use creatures::Creatures;
pub use danger::WorldDanger;
/// The server's decisions on edits, for the `game` binary's block inspector.
pub use edit::{
    AsksNoInventory, EDIT_REFILL_TICKS, EditLimiter, EditLimits, EditRejection,
    MAX_EDIT_REQUESTS_PER_FRAME,
};
pub use edit::{EditDecision, ObservedEdit, publish_edit_decisions};
pub use emotes::{EmoteLimits, EmoteRules};
/// Why the block its host aims at did what it did, for the same inspector.
pub use explain::{BlockReport, publish_block_reports};
pub use exposure::{Exposure, ExposureError, check_exposure};
pub use far::{
    FarLimits, FarWorks, ServerSurface, TileGenerator, TileStream, desired_tiles, tile_columns,
};
pub use intents::IntentLimits;
pub use inventory::{
    DEFAULT_SLOT_ACTION_REFILL_TICKS, HeldStack, Inventory, InventoryLimits, ItemIds, MoversLimits,
    OwedGives, SelectedSlot, SlotActionLimits, StackData, WorksLimits,
};
pub use joining::{
    ContentSnapshot, LastSaved, LinkPhase, PreGameViolations, ServedAssets, ServedAssetsError,
    WorldContentError, WorldMode, insert_world_registry,
};
pub use lan::{
    Announcer, AnnouncerConfig, LanError, TokenLimits, TokenListener, TokenService,
    TokenServiceConfig, access_code, lan_ip, open_lan,
};
pub use lying::Lying;
pub use mechanisms::{
    BlockUpdates, ChunkOwes, CollapseRules, ContentRules, FallRules, FlowRules, FlowUpdates,
    LeadRules, PushRules, ReservoirRules, RevertRules, TouchRules,
};
pub use metrics::{
    MetricsFile, MetricsFileError, Percentiles, ServerMetrics, SlowTickSettings, TickHistograms,
    TickPhase, TickTimes, TickWork, publish_metrics, start_metrics_file,
};
/// The players of a load test, spread over the land before they join (ADR 0030).
#[cfg(any(test, feature = "load_test"))]
pub use opening::scatter_players;
pub use opening::{
    ContentChange, DatabaseReport, LoadedWorld, OpenedStore, WorldCloser, WorldDatabaseError,
    WorldRules, open_world_database, prefill_world,
};
pub use player_interest::{PlayerInterest, PlayerInterestLimits};
pub use realm::{InRealm, MainState, RealmBlocks, RealmChunk, open_realm};
pub use realms::{
    LandColumns, LandMaker, RealmLand, RealmLimits, RealmName, RealmRefused, RealmState,
    WorldRealms, open_land,
};
pub use rights::{Rights, ServerRights};
pub use roles::DefaultRoleFlight;
pub use schedule::{FinalSave, ServerSet, Stopping, running};
pub use screens::{ListLimits, PackScreens};
pub use scripts::{PackScript, ScriptSettings, insert_scripts, known, watch_scripts};
pub use session::{
    HostLink, JoinLimits, JoinRefusal, LanIdentities, LinkIdentity, Placing, PlayerIds,
    SessionPlayer, Sessions,
};
pub use shutdown::{FinalSaveReport, RunOutcome, ShutdownSettings, run};
pub use skies::{WorldDay, WorldWeather};
#[cfg(test)]
pub(crate) use startup::follow_content_change;
pub use startup::{
    GeneratedWorld, StartConsents, add_server_plugins, generate_world, insert_content_rules,
    insert_creatures, insert_default_role_flight, insert_initial_admins, insert_loot, insert_world,
    insert_world_rules, installed_modes, installed_packs, load_content, load_player_looks,
    log_packs, log_world, packs_to_load, start_netcode,
};
pub use streaming::{
    ChunkHolders, ChunkStream, DEFAULT_VIEW_COOLDOWN_TICKS, HYSTERESIS as STREAMING_HYSTERESIS,
    Interest, MAX_BELOW, MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS, StreamingLimits, distance_squared,
    message_cost,
};
pub use world::{
    BlockDataLimits, ChunkGeneration, ChunkGenerator, ChunkMessages, ChunkPayloadError,
    ChunkResidency, ChunkSaves, LoadedData, LoadedFluids, LoadedWork, MAX_PREFILL_HALF_HEIGHT,
    MAX_PREFILL_RADIUS, OpenedWorld, PackWorldgen, STARTED_FILE, SavedBlocks, ServerSky,
    ServerWorld, SkyFacts, SpawnPoint, WORLD_FILE, WorkPlaces, WorldClock, WorldContent,
    WorldDatabase, WorldFolderError, WorldLimits, WorldLoads, WorldLock, WorldPacks,
    WorldPlayerLoads, chunk_data, open_existing_world, open_world, packs_of_world,
};
/// A world made by hand, for the benchmarks (`bench_world`, an example of the `game` crate).
pub mod scene {
    pub use crate::opening::{Laid, LaidStack, Scene, Station, lay_scene};
}
/// A world's missing content (ADR 0037): checked before its database opens, removed with
/// consent after a verified backup.
pub mod missing_content {
    pub use crate::opening::{
        BACKUPS_DIR, ContentStatus, ItemOverflow, MissingContentError, MixedCell, Overflow,
        PendingRemoval, RemovalPlan, RemovalReport, StackCheck, WorldCheck, WorldCheckError,
        apply_removal, check_missing_content, check_stacks, check_world, content_status,
        open_world_store,
    };
}

/// Creatures lived in on a flat field, without the game (ADR 0097): `cargo xtask creature-lab`.
pub mod creature_lab {
    /// What many of them cost: `cargo xtask creature-lab --scene`.
    pub use crate::creatures::lab::load::{
        CreatureLoad, CreatureLoadReport, LoadLine, Scene, run_creature_load,
    };
    pub use crate::creatures::lab::{
        CreatureLab, CreatureLabError, CreatureLabReport, DeedReport, GaugeReport, KindReport,
        run_creature_lab,
    };
}

/// What the files of a pack promise, played, and what nobody checked (`docs/specs/playtesting.md`).
pub mod pack_checks {
    pub use crate::pack_lab::{
        Count, Entry, Ledger, Outcome, PackLab, PackLabError, run_pack_lab,
    };
}

/// How what a block gives is drawn, told to whoever writes a pack (ADR 0092).
pub mod loot_explained {
    pub use crate::loot::explain::{MAX_TIMES, Question, explain};
    pub use crate::loot::yields::{Yields, changes, yields_of};
}

/// A world whose chunks around the spawn point cannot be read: refused, then repaired with
/// consent after a verified backup (ADR 0037, amendment of 2026-12-23).
pub mod spawn_repair {
    pub use crate::opening::{DamagedSpawn, SpawnRepairError, damaged_spawn};
}

/// A world whose land another version of the generator made: refused, then gone on with this build's
/// where nobody went, with consent after a verified backup (ADR 0020, amendment of 2026-12-25).
pub mod new_land {
    pub use crate::opening::{NewLand, NewLandError, accept_new_land, new_land};
}

/// The world store the menus use: the worlds of a worlds folder listed, created, renamed, copied
/// and deleted, without Bevy.
pub mod world_store {
    pub use crate::world::{
        COPYING_FILE, CopiedWorld, DELETING_FILE, MAX_DISPLAY_NAME_CHARS, MAX_PREVIEW_BYTES,
        NAME_FILE, NewWorld, PREVIEW_FILE, PreviewError, PreviewStamp, StoreError, WorldEntry,
        WorldStatus, copy, create, delete, display_name_or, folder_ids, list, read_preview,
        remove_stale_copies, rename, slug, validate_display_name, world_folder,
    };
}

use bevy::prelude::*;
use game_net::NetServerPlugin;
use game_sim::{LocalTickPlugin, OneWorldPlugin, SimPlugin};

/// lightyear's server and the shared protocol, the simulation driven by lightyear's tick, the
/// client lifecycle (player spawn), edits, chunk streaming, the far view's tiles, on-demand
/// generation and unloading of the world, and the tick measurement with its slow-tick log (`metrics.rs`).
pub struct ServerPlugin;

impl Plugin for ServerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NetServerPlugin)
            .add_plugins(
                (SimPlugin.build())
                    .disable::<LocalTickPlugin>()
                    .disable::<OneWorldPlugin>(),
            )
            // The blocks of each realm, and the players' moves through them (ADR 0109).
            .add_plugins(realm::plugin)
            // The UDP guards: outside peers ignored, unauthenticated links reaped (LAN-1).
            .add_plugins(lan::plugin)
            .add_plugins(cheats::plugin)
            // Which players each client receives (ADR 0032).
            .add_plugins(player_interest::plugin)
            // The stages of the tick in `Update`, which every plugin below puts its systems in.
            .add_plugins(schedule::plugin)
            .add_plugins((
                (session::plugin, joining::plugin),
                edit::plugin,
                intents::plugin,
                appearance::plugin,
                (gaze::plugin, gauges::plugin, consuming::plugin, drawing::plugin, item_use::plugin, striking::plugin, flights::plugin),
                emotes::plugin,
                commands::plugin,
                // What players hold, and the ids of new stacks.
                inventory::plugin,
                (
                    skies::plugin,
                    between_players::plugin,
                    danger::plugin,
                    effects::plugin,
                    explain::plugin,
                    scripts::plugin,
                    lying::plugin,
                    creatures::plugin,
                ),
                (streaming::plugin, sending::plugin),
                // The far view (ADR 0046): after the chunks, from what they leave.
                far::plugin,
                (realms::plugin, passage::plugin, waiting::plugin),
                (world::plugin, opening::plugin),
                metrics::plugin,
                shutdown::plugin,
            ));
    }
}
