//! [`ServerConfig`]: every server setting with its default, range and source, merged from
//! `server.ron` ([`ServerConfigLayer`]) and the allowlisted variables, validated once.
//!
//! The settings only the file sets are one table (`server_settings!` below): one row gives a
//! setting's type, default, bounds, field doc and template text, and the macro writes the
//! rest (its fields in both structs, its value from the file, its bound check, its template
//! entry, its start-up log line and its test helpers). The settings an environment variable
//! may set, and the checks across settings (each run right after its row's bound), are
//! written out by hand.

mod checks;
mod limits;
mod load;
#[macro_use]
mod table;
mod text;

use std::collections::BTreeSet;
use std::fmt::{self, Display};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::RangeInclusive;
use std::path::PathBuf;

use game_content::config::{ConfigErrors, ConfigOrigin, Sourced, Template, check_range};
use game_content::pack::OnDeath;
use game_net::{DEFAULT_SERVER_PORT, MAX_INPUT_MESSAGES_PER_FRAME};
use game_persistence::{
    DEFAULT_BUSY_TIMEOUT_MS, DEFAULT_CHECKPOINT_INTERVAL_SECS, DEFAULT_COMMIT_RETRY_MS,
    DEFAULT_JOURNAL_SIZE_LIMIT_MIB, DEFAULT_QUEUE_CAPACITY, DEFAULT_READ_CONNECTIONS,
};
use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};
use game_worldgen::DEFAULT_COLUMN_CACHE;
use serde::Deserialize;

use super::key::NetcodeKey;
use crate::appearance::{DEFAULT_APPEARANCE_COOLDOWN_TICKS, MAX_APPEARANCE_COOLDOWN_TICKS};
use crate::commands::{
    COMMAND_BURST_RANGE, COMMAND_MAX_BYTES_RANGE, COMMAND_REFILL_TICKS_RANGE,
    COMMAND_SILENCE_AFTER_RANGE, DEFAULT_COMMAND_BURST, DEFAULT_COMMAND_MAX_BYTES,
    DEFAULT_COMMAND_REFILL_TICKS, DEFAULT_COMMAND_SILENCE_AFTER,
};
use crate::creatures::{
    CREATURE_GROUPS_RANGE, CREATURE_SAVE_INTERVAL_RANGE, CREATURE_WAY_PLACES_RANGE,
    CREATURE_WAY_THREADS_RANGE, CREATURE_WAYS_PER_TICK_RANGE, CREATURES_ALIVE_RADIUS_RANGE,
    CREATURES_MOST_RANGE, CREATURES_MOVED_PER_TICK_RANGE, CREATURES_TOLD_RADIUS_RANGE,
    DEFAULT_CREATURE_GROUPS, DEFAULT_CREATURE_SAVE_INTERVAL, DEFAULT_CREATURE_WAY_PLACES,
    DEFAULT_CREATURE_WAY_THREADS, DEFAULT_CREATURE_WAYS_PER_TICK, DEFAULT_CREATURES_ALIVE_RADIUS,
    DEFAULT_CREATURES_MOST, DEFAULT_CREATURES_MOVED_PER_TICK, DEFAULT_CREATURES_TOLD_RADIUS,
};
use crate::edit::{
    EDIT_BURST, EDIT_BURST_RANGE, EDIT_REFILL_TICKS, EDIT_REFILL_TICKS_RANGE, INTERACT_BURST,
    INTERACT_REFILL_TICKS, MAX_EDIT_REQUESTS_PER_FRAME, MINING_TOLERANCE_RANGE,
    MINING_TOLERANCE_TICKS,
};
use crate::emotes::{DEFAULT_EMOTE_COOLDOWN_TICKS, EMOTE_COOLDOWN_TICKS_RANGE};
use crate::exposure::Exposure;
use crate::failures::{
    DEFAULT_FAILED_SYSTEM_LOG_INTERVAL_MS, DEFAULT_FAILED_SYSTEM_STOP_TICKS,
    FAILED_SYSTEM_LOG_INTERVAL_MS_RANGE, FAILED_SYSTEM_STOP_TICKS_RANGE,
};
use crate::far::{
    DEFAULT_FAR_BUILD_THREADS, DEFAULT_FAR_BUILDS_PER_TICK, DEFAULT_FAR_EDIT_DELAY_MS,
    DEFAULT_FAR_MAX_BUILD_TASKS, DEFAULT_FAR_TILE_CACHE, DEFAULT_FAR_VIEW_RADIUS,
    DEFAULT_FAR_WINDOW, FAR_BUILD_THREADS_RANGE, FAR_BUILDS_PER_TICK_RANGE,
    FAR_EDIT_DELAY_MS_RANGE, FAR_MAX_BUILD_TASKS_RANGE, FAR_TILE_CACHE_RANGE,
    FAR_VIEW_RADIUS_RANGE, FAR_WINDOW_RANGE,
};
use crate::flights::{
    DEFAULT_PROJECTILES_MOVED_PER_TICK, DEFAULT_PROJECTILES_PER_PLAYER,
    PROJECTILES_MOVED_PER_TICK_RANGE, PROJECTILES_PER_PLAYER_RANGE,
};
use crate::gauges::{DEATH_LINES_S_RANGE, DEFAULT_DEATH_LINES_S};
use crate::gaze::{DEFAULT_GAZE_UPDATE_TICKS, GAZE_UPDATE_TICKS_RANGE};
use crate::intents::{DEFAULT_MAX_INTENTS_PER_FRAME, MAX_INTENTS_PER_FRAME_RANGE};
use crate::inventory::{
    DEFAULT_INNER_STACKS, DEFAULT_INVENTORY_SLOTS, DEFAULT_MOVES_PER_TICK,
    DEFAULT_SLOT_ACTION_BURST, DEFAULT_SLOT_ACTION_REFILL_TICKS, DEFAULT_STACK_DATA_BYTES,
    DEFAULT_WORKS_CHANGES_PER_TICK, INNER_STACKS_RANGE, INVENTORY_SLOTS_RANGE,
    MOVES_PER_TICK_RANGE, SLOT_ACTION_BURST_RANGE, SLOT_ACTION_REFILL_TICKS_RANGE,
    STACK_DATA_BYTES_RANGE, WORKS_CHANGES_PER_TICK_RANGE,
};
use crate::lan::{
    DEFAULT_LAN_ANNOUNCE_INTERVAL_MS, DEFAULT_LAN_CODE_ATTEMPTS_PER_MINUTE,
    DEFAULT_LAN_CODE_FAILURES_PER_MINUTE, DEFAULT_LAN_CONNECTIONS_PER_MINUTE,
    DEFAULT_LAN_LINK_TIMEOUT_MS, DEFAULT_LAN_PORT, DEFAULT_LAN_REQUEST_TIMEOUT_MS,
    DEFAULT_LAN_TOKEN_LIFETIME_SECS, DEFAULT_LINK_BYTES_PER_SECOND,
    DEFAULT_LINK_PACKETS_PER_SECOND, DEFAULT_MAX_PENDING_UDP_LINKS,
    DEFAULT_MAX_PENDING_UDP_LINKS_PER_ADDRESS, DEFAULT_PENDING_LINK_PACKETS_PER_SECOND,
    LAN_ANNOUNCE_INTERVAL_MS_RANGE, LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE,
    LAN_CODE_FAILURES_PER_MINUTE_RANGE, LAN_CONNECTIONS_PER_MINUTE_RANGE,
    LAN_LINK_TIMEOUT_MS_RANGE, LAN_PORT_RANGE, LAN_REQUEST_TIMEOUT_MS_RANGE,
    LAN_TOKEN_LIFETIME_SECS_RANGE, LINK_BYTES_PER_SECOND_RANGE, LINK_PACKETS_PER_SECOND_RANGE,
    MAX_PENDING_UDP_LINKS_PER_ADDRESS_RANGE, MAX_PENDING_UDP_LINKS_RANGE,
    PENDING_LINK_PACKETS_PER_SECOND_RANGE,
};
use crate::lying::{
    DEFAULT_DEATH_DROP_LIFETIME_S, DEFAULT_LYING_LIFETIME_S, DEFAULT_LYING_MOVED_PER_TICK,
    DEFAULT_LYING_PER_CHUNK, DEFAULT_LYING_TOLD_RADIUS, LYING_LIFETIME_S_RANGE,
    LYING_MOVED_PER_TICK_RANGE, LYING_PER_CHUNK_RANGE, LYING_TOLD_RADIUS_RANGE,
};
use crate::metrics::{
    DEFAULT_METRICS_INTERVAL_MS, DEFAULT_SLOW_TICK_LOG_INTERVAL_MS, DEFAULT_SLOW_TICK_MS,
    METRICS_INTERVAL_MS_RANGE, SLOW_TICK_LOG_INTERVAL_MS_RANGE, SLOW_TICK_MS_RANGE,
};
use crate::player_interest::{
    CAP_RECOMPUTES_PER_TICK_RANGE, CROSSINGS_PER_TICK_RANGE, DEFAULT_CAP_RECOMPUTES_PER_TICK,
    DEFAULT_CROSSINGS_PER_TICK, DEFAULT_HYSTERESIS, DEFAULT_MAX_VISIBLE, DEFAULT_RADIUS,
    DEFAULT_SWAP_MARGIN, HYSTERESIS_RANGE, MAX_VISIBLE_RANGE, RADIUS_RANGE, SWAP_MARGIN_RANGE,
};
use crate::protected::SAFE_SPAWN_RANGE;
use crate::realms::{
    DEFAULT_PACK_REALMS_MADE_PER_HOUR, DEFAULT_PLAYER_REALMS_MADE_PER_HOUR,
    DEFAULT_REALM_IDLE_SECS, DEFAULT_REALM_MEMORY_MIB, DEFAULT_REALM_PASSAGE_COOLDOWN_MS,
    DEFAULT_REALMS_MADE_PER_HOUR, DEFAULT_REALMS_OPEN_MOST, DEFAULT_REALMS_OPENING_AT_ONCE,
    NeverLent, REALM_IDLE_SECS_RANGE, REALM_MEMORY_MIB_RANGE, REALM_PASSAGE_COOLDOWN_MS_RANGE,
    REALMS_MADE_PER_HOUR_RANGE, REALMS_OPEN_MOST_RANGE, REALMS_OPENING_AT_ONCE_RANGE, RealmGuards,
};
use crate::rights::{AdminList, MAX_INITIAL_ADMINS};
use crate::roles::DEFAULT_MAX_FLY_SPEED;
use crate::screens::{
    DEFAULT_LIST_BYTES_PER_PLAYER, DEFAULT_LIST_BYTES_PER_TICK, LIST_BYTES_PER_PLAYER_RANGE,
    LIST_BYTES_PER_TICK_RANGE,
};
use crate::scripts;
use crate::session::{
    DEFAULT_MAX_NEW_PLAYERS_PER_HOUR, DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
    DEFAULT_MAX_RISE_BLOCKS, DEFAULT_PLAYER_LOAD_TIMEOUT_MS, DEFAULT_PRE_GAME_TIMEOUT_MS,
    DEFAULT_PRE_GAME_VIOLATION_LIMIT, DEFAULT_SAVE_INTERVAL_TICKS,
    MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE, MAX_NEW_PLAYERS_PER_HOUR_RANGE,
    MAX_RISE_BLOCKS_RANGE, PLAYER_LOAD_TIMEOUT_MS_RANGE, PRE_GAME_TIMEOUT_MS_RANGE,
    PRE_GAME_VIOLATION_LIMIT_RANGE, SAVE_INTERVAL_TICKS_RANGE,
};
use crate::shutdown::{
    DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS, DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS,
    SHUTDOWN_CLOSE_RESERVE_MS_RANGE, SHUTDOWN_SAVE_TIMEOUT_MS_RANGE,
};
use crate::streaming::{
    ACK_ABUSE_THRESHOLD_RANGE, DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES,
    DEFAULT_BYTES_PER_TICK, DEFAULT_GROUND_LAYERS, DEFAULT_VIEW_BONUS, DEFAULT_VIEW_COOLDOWN_TICKS,
    DEFAULT_WINDOW, Interest, MAX_BELOW, MAX_BURST_BYTES, MAX_BYTES_PER_TICK, MAX_HALF_HEIGHT,
    MAX_STREAMING_RADIUS, MAX_VIEW_BONUS, MAX_VIEW_COOLDOWN_TICKS, MAX_WINDOW,
};
use crate::striking::{DEFAULT_STRIKE_REWIND_MS, STRIKE_REWIND_MS_RANGE};
use crate::world::{
    AUTO_GENERATION_THREADS, BLOCK_DATA_BYTES_RANGE, CHUNK_DATA_BYTES_RANGE,
    DEFAULT_BLOCK_DATA_BYTES, DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINT_EDITS,
    DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_CHUNK_DATA_BYTES, DEFAULT_GENERATION_MAX_TASKS,
    DEFAULT_GENERATION_RESULTS_PER_TICK, DEFAULT_GENERATION_TASKS_PER_TICK,
    DEFAULT_LOAD_RETRY_TICKS, DEFAULT_MAX_JOURNAL_ROWS, DEFAULT_MAX_MODIFIED_CHUNKS,
    DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT, DEFAULT_MAX_UNLOAD_WAITS, DEFAULT_UNLOAD_DELAY_TICKS,
    DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS, MAX_CHECKPOINT_AGE_TICKS, MAX_CHECKPOINT_EDITS,
    MAX_CHECKPOINTS_PER_TICK, MAX_GENERATION_MAX_TASKS, MAX_GENERATION_RESULTS_PER_TICK,
    MAX_GENERATION_TASKS_PER_TICK, MAX_GENERATION_THREADS, MAX_JOURNAL_ROWS_TOTAL,
    MAX_LOAD_RETRY_TICKS, MAX_MODIFIED_CHUNKS, MAX_UNLOAD_DELAY_TICKS, MAX_UNLOAD_WAITS,
    MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS, MIN_JOURNAL_ROWS, MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
};
use game_script::Limits;

use checks::floor_and_ceiling;
#[cfg(test)]
pub(super) use limits::{INTEGRATED_BURST_BYTES, INTEGRATED_BYTES_PER_TICK, INTEGRATED_WINDOW};
pub use load::LoadedConfig;
pub(crate) use load::Sources;
use load::from_file;

/// Version of the `server.ron` format. A file with another version is refused (migrations
/// come with the first change of format, ADR 0020).
pub(crate) const CONFIG_VERSION: u32 = 1;
/// Default bind address: this machine only.
pub const DEFAULT_BIND_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_SERVER_PORT);
/// Default seed of new worlds: any constant works, this one is just recognisable.
pub(crate) const DEFAULT_SEED: u64 = 0x564F_584D_0000_0001;
/// Default `max_players`: simultaneous connections, each holding a chunk stream (bounded by
/// the interest cylinder and the in-flight window).
pub const DEFAULT_MAX_PLAYERS: usize = 16;
/// Code ceiling of `max_players` (a `server.ron` may lower it, never raise it): the default in
/// every shipped build, until load tests with bots measure more (ADR 0029). Only a build with
/// the non-default `load_test` feature (ADR 0030, step LT-3) raises it, to
/// [`LOAD_TEST_MAX_PLAYERS`]; `cargo xtask deps-check` refuses any crate that turns the
/// feature on outside its tests.
#[cfg(not(feature = "load_test"))]
pub const MAX_PLAYERS: usize = DEFAULT_MAX_PLAYERS;
/// See the other `MAX_PLAYERS`: a load test build.
#[cfg(feature = "load_test")]
pub const MAX_PLAYERS: usize = LOAD_TEST_MAX_PLAYERS;
/// The ceiling of `max_players` in a `load_test` build: bots for ADR 0029's 1000-player
/// target, with room above it to find the knee.
pub const LOAD_TEST_MAX_PLAYERS: usize = 1_024;
/// Default of `max_lan_guests`: the players besides the host an integrated server makes room
/// for when it is created (ADR 0018 amendment of 2026-12-12: netcode fixes its size then).
pub const DEFAULT_MAX_LAN_GUESTS: u32 = 4;
/// Range of `max_lan_guests`: with the host, at most `DEFAULT_MAX_PLAYERS` (checked at compile
/// time; a shipped build's ceiling).
pub const MAX_LAN_GUESTS_RANGE: std::ops::RangeInclusive<u32> = 0..=15;
const _: () = assert!((*MAX_LAN_GUESTS_RANGE.end() as usize) < DEFAULT_MAX_PLAYERS);
/// Default log filter (`tracing` `EnvFilter` syntax), after `game_net::LIGHTYEAR_LOG_FILTER`,
/// which `main` always puts before it: a file that says something else keeps those bounds.
const DEFAULT_LOG_FILTER: &str = "info";
/// About 512 KiB to 2 GiB of cached chunk columns (32 KiB each). Here rather than next to its
/// default: `game_worldgen` has no configuration.
const COLUMN_CACHE_RANGE: RangeInclusive<usize> = 16..=65_536;
/// World database (ADR 0006 amendment of 2026-12-10), here rather than next to their defaults
/// in `game_persistence`, which leaves the ranges to its callers. Up to an hour between
/// checkpoints (the power-cut window under `NORMAL`), a minute of busy wait, 4 GiB of WAL kept.
const DB_CHECKPOINT_INTERVAL_SECS_RANGE: RangeInclusive<u32> = 1..=3_600;
const DB_BUSY_TIMEOUT_MS_RANGE: RangeInclusive<u32> = 0..=60_000;
/// A minute at most: the ticks queued behind the failed one are lost with it.
const DB_COMMIT_RETRY_MS_RANGE: RangeInclusive<u32> = 0..=60_000;
const DB_JOURNAL_SIZE_LIMIT_MIB_RANGE: RangeInclusive<u32> = 1..=4_096;
/// Each read connection is a SQLite worker thread.
const DB_READ_CONNECTIONS_RANGE: RangeInclusive<u32> = 1..=8;
/// Bytes of rewritten chunks per transaction of a content removal (ADR 0037): a batch bounds
/// the WAL, the memory and the work a crash loses.
const DEFAULT_REMOVAL_BATCH_KIB: u32 = 8 * 1024;
const REMOVAL_BATCH_KIB_RANGE: RangeInclusive<u32> = 64..=256 * 1024;
/// Requests queued for the writer: below 16 a busy tick would refuse writes for nothing.
const DB_QUEUE_CAPACITY_RANGE: RangeInclusive<usize> = 16..=65_536;

server_settings! {
    /// One `server.ron` file: every field optional (missing = lower source or default), unknown
    /// keys refused with their position. No key for the netcode key: a secret never goes in it.
    #[derive(Default, Debug, PartialEq, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ServerConfigLayer {
        pub version: Option<u32>,
        pub bind_addr: Option<SocketAddr>,
        pub allow_lan: Option<bool>,
        pub max_players: Option<usize>,
        pub world_name: Option<String>,
        pub worlds_dir: Option<PathBuf>,
        pub seed: Option<u64>,
        pub allow_cheats: Option<bool>,
        pub on_death: Option<OnDeath>,
        pub mode: Option<String>,
        pub game_pack: Option<String>,
        pub packs: Option<BTreeSet<String>>,
        /// Deprecated name of `spawn_pregen_radius` (the world was once a finite island of this
        /// radius): read with a warning, `spawn_pregen_radius` wins.
        pub world_radius: Option<i32>,
        pub spawn_pregen_radius: Option<i32>,
        pub content_dir: Option<PathBuf>,
    }

    /// The effective server configuration, each value with its source. `Debug` never shows the
    /// netcode key; `Display` (the start-up log) shows neither the key nor the seed.
    ///
    /// Not a resource: the systems read the narrow resources derived from it
    /// ([`EditLimits`](crate::edit::EditLimits), [`InputLimits`](game_net::InputLimits), inserted
    /// by `add_server_plugins`), so the key never sits in the ECS world.
    #[derive(Debug)]
    pub struct ServerConfig {
        pub bind_addr: Sourced<SocketAddr>,
        pub allow_lan: Sourced<bool>,
        /// What `bind_addr` reaches, checked against INV-20 on the merged values. Private: set
        /// once by the validated load, never by a caller after it ([`ServerConfig::exposure`]).
        exposure: Exposure,
        pub max_players: Sourced<usize>,
        /// The world to open or create: the folder `worlds_dir/world_name/` (`world::open_world`).
        /// Validated by [`validate_world_name`](crate::world::validate_world_name).
        pub world_name: Sourced<String>,
        /// Folder holding the worlds, relative to the working directory unless absolute. The
        /// `game` binary passes the player's data folder ([`Self::default_worlds_dir`]).
        pub worlds_dir: Sourced<PathBuf>,
        /// Seed of a **new** world. An existing world keeps the seed of its `world.ron`; a seed
        /// set here (file or environment) that differs from it refuses the start
        /// (`world::open_world`), the default does not.
        pub seed: Sourced<u64>,
        /// Whether a **new** world allows cheats (ADR 0031; file only, default
        /// `false`). An existing world keeps its own (`world.ron`); a value set in the file that
        /// differs refuses the start (`world::open_world`), the default does not.
        pub allow_cheats: Sourced<bool>,
        /// What becomes of the stacks a player holds when they die, in a **new** world (ADR 0091;
        /// file only, default what its game pack proposes). An existing world keeps its own
        /// (`world.ron`); a value set in the file that differs refuses the start.
        pub on_death: Sourced<Option<OnDeath>>,
        /// The mode the players of a **new** world start in (ADR 0099; file only, default the one its packs
        /// propose), by its name. An existing world keeps its own (`world.ron`); a value set in the file that
        /// differs refuses the start.
        pub mode: Sourced<Option<String>>,
        /// The game pack a **new** world is made with (ADR 0039 amendment; file only, default
        /// empty: the only game pack of the content folder). An existing world keeps its own
        /// (`world.ron`); a value set in the file that differs refuses the start.
        pub game_pack: Sourced<String>,
        /// The add-on packs a **new** world plays with (ADR 0072; file only, default none). An
        /// existing world keeps its own (`world.ron`); a list set in the file that differs
        /// refuses the start, no list does not.
        pub packs: Sourced<BTreeSet<String>>,
        /// Radius, in chunks, of the spawn area loaded or generated at startup
        /// (`world::spawn_area`).
        pub spawn_pregen_radius: Sourced<i32>,
        /// Whether the file's value of `spawn_pregen_radius` came from its deprecated key
        /// `world_radius` (for error messages).
        pregen_from_world_radius: bool,
        pub content_dir: Sourced<PathBuf>,
        @file_settings;
        pub netcode_key: Sourced<NetcodeKey>,
    }

    // In template order, which is also the order of the start-up log and of the errors.
    file_settings {
        streaming_radius: i32 = Interest::DEFAULT.radius(), ceiling(2, MAX_STREAMING_RADIUS),
            format!(
                "Horizontal radius of the chunks sent around a player, in chunks.\n\
                 Range: 2 to {MAX_STREAMING_RADIUS} (code ceiling)."
            );
        streaming_half_height: i32 = Interest::DEFAULT.half_height(), ceiling(1, MAX_HALF_HEIGHT),
            format!(
                "Vertical half-height of the chunks sent around a player, in chunks.\n\
                 Range: 1 to {MAX_HALF_HEIGHT} (code ceiling)."
            );
        streaming_window: usize = DEFAULT_WINDOW, ceiling(1, MAX_WINDOW),
            format!(
                "Chunks sent and not yet acknowledged per client.\n\
                 Range: 1 to {MAX_WINDOW} (code ceiling)."
            );
        streaming_bytes_per_tick: usize = DEFAULT_BYTES_PER_TICK, ceiling(1, MAX_BYTES_PER_TICK),
            format!(
                "Bytes of chunk data a client may be sent per server tick, whatever it\n\
                 acknowledges. The server stops while a burst and half a second of this\n\
                 are sent and not confirmed by the client's packets.\n\
                 Range: 1 to {MAX_BYTES_PER_TICK} (code ceiling)."
            );
        streaming_burst_bytes: usize = DEFAULT_BURST_BYTES,
            ceiling(1, MAX_BURST_BYTES) then check_burst_covers_refill,
            format!(
                "Unused per-tick budget a client may save up, in bytes.\n\
                 Range: streaming_bytes_per_tick to {MAX_BURST_BYTES} (code ceiling)."
            );
        streaming_ack_abuse_threshold: u32 = DEFAULT_ACK_ABUSE_THRESHOLD,
            range(ACK_ABUSE_THRESHOLD_RANGE),
            format!(
                "Excess plus dropped chunk acks after which a client's stream is throttled.\n\
                 Range: {} to {}.",
                ACK_ABUSE_THRESHOLD_RANGE.start(),
                ACK_ABUSE_THRESHOLD_RANGE.end()
            );
        /// Player interest (ADR 0032): a player is replicated to the clients whose player is
        /// within this many chunk columns (Chebyshev distance).
        entity_interest_radius: u32 = DEFAULT_RADIUS,
            range(RADIUS_RANGE) then check_interest_within_drawn,
            format!(
                "Players are sent to the clients whose player is within this many chunk\n\
                 columns (32 blocks each, square around the player).\n\
                 Range: {} to {}, and at most streaming_radius - 2 (the drawn terrain).",
                RADIUS_RANGE.start(),
                RADIUS_RANGE.end()
            );
        /// Player interest (ADR 0032): a visible player is hidden again only past
        /// `entity_interest_radius` plus this many columns, so a border is no flicker.
        entity_interest_hysteresis: u32 = DEFAULT_HYSTERESIS, range(HYSTERESIS_RANGE),
            format!(
                "Extra chunk columns before a visible player is hidden again, so that walking\n\
                 along a border does not show and hide it over and over.\n\
                 Range: {} to {}.",
                HYSTERESIS_RANGE.start(),
                HYSTERESIS_RANGE.end()
            );
        /// Player interest (ADR 0032): players whose change of column is handled per tick;
        /// the others wait for the next ticks, keeping what they saw.
        interest_crossings_per_tick: u32 = DEFAULT_CROSSINGS_PER_TICK,
            range(CROSSINGS_PER_TICK_RANGE),
            format!(
                "Players changing chunk column whose visibility is updated per tick; the rest\n\
                 wait for the next ticks (bounds the work of a crowd crossing at once).\n\
                 Range: {} to {}.",
                CROSSINGS_PER_TICK_RANGE.start(),
                CROSSINGS_PER_TICK_RANGE.end()
            );
        /// Visible cap (ADR 0032, IM-10): players a client receives at most, the nearest
        /// first among those within `entity_interest_radius`.
        interest_max_visible: u32 = DEFAULT_MAX_VISIBLE, range(MAX_VISIBLE_RANGE),
            format!(
                "Players a client receives at most, the nearest first (a crowd's cost per\n\
                 client stops growing past it).\n\
                 Range: {} to {}.",
                MAX_VISIBLE_RANGE.start(),
                MAX_VISIBLE_RANGE.end()
            );
        /// Visible cap: a received player is replaced only by one nearer by more than this
        /// many blocks, so a crowd standing still swaps nobody.
        interest_swap_margin: u32 = DEFAULT_SWAP_MARGIN, range(SWAP_MARGIN_RANGE),
            format!(
                "Blocks by which a player must be nearer than a received one to replace it\n\
                 when a client is at interest_max_visible.\n\
                 Range: {} to {}.",
                SWAP_MARGIN_RANGE.start(),
                SWAP_MARGIN_RANGE.end()
            );
        /// Visible cap: clients whose nearest players are chosen again per tick.
        interest_cap_recomputes_per_tick: u32 = DEFAULT_CAP_RECOMPUTES_PER_TICK,
            range(CAP_RECOMPUTES_PER_TICK_RANGE),
            format!(
                "Clients whose nearest players are chosen again per tick (those whose\n\
                 players changed first, then every client in turn).\n\
                 Range: {} to {}.",
                CAP_RECOMPUTES_PER_TICK_RANGE.start(),
                CAP_RECOMPUTES_PER_TICK_RANGE.end()
            );
        /// Server ticks between two view distance changes applied to one client (ADR 0014,
        /// amendment of 2026-12-09).
        view_distance_cooldown_ticks: u32 = DEFAULT_VIEW_COOLDOWN_TICKS,
            ceiling(1, MAX_VIEW_COOLDOWN_TICKS),
            format!(
                "Server ticks (30 per second) between two view distance changes applied to a\n\
                 client (its requests in between replace the pending one). A client's view\n\
                 distance is capped by streaming_radius.\n\
                 Range: 1 to {MAX_VIEW_COOLDOWN_TICKS} (code ceiling)."
            );
        /// Server ticks between two looks applied to one player (ADR 0043 amendment of
        /// 2026-12-21, `appearance`).
        appearance_cooldown_ticks: u32 = DEFAULT_APPEARANCE_COOLDOWN_TICKS,
            ceiling(1, MAX_APPEARANCE_COOLDOWN_TICKS),
            format!(
                "Server ticks (30 per second) between two changes of a player's look (its\n\
                 requests in between replace the pending one).\n\
                 Range: 1 to {MAX_APPEARANCE_COOLDOWN_TICKS} (code ceiling)."
            );
        /// How strongly the send order favours the chunks ahead of each player, in percent
        /// (stage 6 of `research_notes/Rendering performance/view_distance_scaling.md`).
        streaming_view_bonus: u8 = DEFAULT_VIEW_BONUS, range(0..=MAX_VIEW_BONUS),
            format!(
                "How strongly chunks ahead of a player are sent and generated first, in\n\
                 percent: at 50 a chunk straight ahead goes as if half as far, 0 is nearest\n\
                 first. The same chunks are sent either way, only the order changes.\n\
                 Range: 0 to {MAX_VIEW_BONUS}."
            );
        streaming_ground_layers: i32 = DEFAULT_GROUND_LAYERS, range(0..=MAX_BELOW),
            format!(
                "Most extra chunk layers sent below a player flying high, down toward the\n\
                 ground under it (by steps of 4, only as far as the ground), so the terrain\n\
                 below stays in view. 0: never.\n\
                 Range: 0 to {MAX_BELOW}."
            );
        /// The far view (ADR 0046): the largest radius a client's far view is granted, in
        /// chunks; the integrated server grants up to `FAR_VIEW_MAX` unless it is set.
        far_view_radius: u8 = DEFAULT_FAR_VIEW_RADIUS, range(FAR_VIEW_RADIUS_RANGE),
            format!(
                "Largest far view a client is granted, in chunks: the land beyond the full\n\
                 chunks, sent as surface tiles (0: no far view). Single player grants up to\n\
                 {} unless this is set.\n\
                 Range: {} to {}.",
                FAR_VIEW_RADIUS_RANGE.end(),
                FAR_VIEW_RADIUS_RANGE.start(),
                FAR_VIEW_RADIUS_RANGE.end()
            );
        /// The far view: tiles sent and not acknowledged per client.
        far_window: usize = DEFAULT_FAR_WINDOW, range(FAR_WINDOW_RANGE),
            format!(
                "Far view tiles sent and not yet acknowledged per client.\n\
                 Range: {} to {}.",
                FAR_WINDOW_RANGE.start(),
                FAR_WINDOW_RANGE.end()
            );
        /// The far view: built tiles kept in memory, the least recently used dropped first.
        far_tile_cache: usize = DEFAULT_FAR_TILE_CACHE, range(FAR_TILE_CACHE_RANGE),
            format!(
                "Far view tiles kept built in memory (about 1 KB each), shared by every\n\
                 client; the least recently sent go first.\n\
                 Range: {} to {}.",
                FAR_TILE_CACHE_RANGE.start(),
                FAR_TILE_CACHE_RANGE.end()
            );
        /// The far view: tile builds started per server tick.
        far_builds_per_tick: usize = DEFAULT_FAR_BUILDS_PER_TICK, range(FAR_BUILDS_PER_TICK_RANGE),
            format!(
                "Far view tile builds started per server tick.\n\
                 Range: {} to {}.",
                FAR_BUILDS_PER_TICK_RANGE.start(),
                FAR_BUILDS_PER_TICK_RANGE.end()
            );
        /// The far view: tile builds in flight.
        far_max_build_tasks: usize = DEFAULT_FAR_MAX_BUILD_TASKS, range(FAR_MAX_BUILD_TASKS_RANGE),
            format!(
                "Far view tile builds in flight at most.\n\
                 Range: {} to {}.",
                FAR_MAX_BUILD_TASKS_RANGE.start(),
                FAR_MAX_BUILD_TASKS_RANGE.end()
            );
        /// The far view: threads of its own pool, where tiles are built and stored surface rows
        /// read, apart from the chunk generation threads.
        far_build_threads: usize = DEFAULT_FAR_BUILD_THREADS, range(FAR_BUILD_THREADS_RANGE),
            format!(
                "Threads building far view tiles, apart from the chunk generation threads:\n\
                 the far view never delays the chunks around the players.\n\
                 Range: {} to {}.",
                FAR_BUILD_THREADS_RANGE.start(),
                FAR_BUILD_THREADS_RANGE.end()
            );
        /// The far view: time between an edit changing a tile and its new build, so that
        /// edits close together are sent once.
        far_edit_delay_ms: u32 = DEFAULT_FAR_EDIT_DELAY_MS, range(FAR_EDIT_DELAY_MS_RANGE),
            format!(
                "Milliseconds between an edit changing the far view and its new tiles: the\n\
                 edits made meanwhile are sent together.\n\
                 Range: {} to {}.",
                FAR_EDIT_DELAY_MS_RANGE.start(),
                FAR_EDIT_DELAY_MS_RANGE.end()
            );
        /// How often the others are told where a player looks (`gaze`, ADR 0074).
        gaze_update_ticks: u32 = DEFAULT_GAZE_UPDATE_TICKS, range(GAZE_UPDATE_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) between two updates of where a player looks, for\n\
                 the players who see it; nothing is sent while it looks at the same place.\n\
                 Range: {} to {}.",
                GAZE_UPDATE_TICKS_RANGE.start(),
                GAZE_UPDATE_TICKS_RANGE.end()
            );
        /// How often a player may start an emote (`emotes`, ADR 0074).
        emote_cooldown_ticks: u32 = DEFAULT_EMOTE_COOLDOWN_TICKS, range(EMOTE_COOLDOWN_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) before a player may start another emote: each one is\n\
                 sent to the players who see it.\n\
                 Range: {} to {}.",
                EMOTE_COOLDOWN_TICKS_RANGE.start(),
                EMOTE_COOLDOWN_TICKS_RANGE.end()
            );
        /// How far from the spawn point nothing harms a player (ADR 0086).
        safe_spawn_blocks: i32 = 0, range(SAFE_SPAWN_RANGE),
            format!(
                "Blocks around the spawn point, each way, up and down too, where nothing harms a\n\
                 player: no fall, no block, no fluid. 0: nowhere.\n\
                 Range: {} to {}.",
                SAFE_SPAWN_RANGE.start(),
                SAFE_SPAWN_RANGE.end()
            );
        /// The memory of one mod's script (`scripts/`, ADR 0050).
        script_memory_mib: u32 = 16, range(scripts::MEMORY_MIB_RANGE),
            format!(
                "Mebibytes of memory of one mod's script.\n\
                 Range: {} to {}.",
                scripts::MEMORY_MIB_RANGE.start(),
                scripts::MEMORY_MIB_RANGE.end()
            );
        /// Steps a script may take as it loads, at start-up.
        script_load_steps: u64 = Limits::DEFAULT.load_steps, range(scripts::LOAD_STEPS_RANGE),
            format!(
                "Steps (about one an instruction) a script may take as it loads.\n\
                 Range: {} to {}.",
                scripts::LOAD_STEPS_RANGE.start(),
                scripts::LOAD_STEPS_RANGE.end()
            );
        /// Steps a script may take for one event, past which its instance is lost.
        script_event_steps: u64 = Limits::DEFAULT.event_steps, range(scripts::STEPS_RANGE),
            format!(
                "Steps a script may take for one event; past them the event is lost, the script loaded again.\n\
                 Range: {} to {}.",
                scripts::STEPS_RANGE.start(),
                scripts::STEPS_RANGE.end()
            );
        /// Steps of all scripts in one tick, past which the rest waits. What is asked before it is done has as many of
        /// its own: the players' actions, what they do to creatures, what blocks give.
        script_tick_steps: u64 = Limits::DEFAULT.tick_steps, range(scripts::STEPS_RANGE),
            format!(
                "Steps of all scripts in one tick; past them the rest waits, each script\n\
                 keeping an equal share. As many again for each of what they are asked before\n\
                 it is done: the players' actions, those on creatures, what blocks give.\n\
                 Range: {} to {}.",
                scripts::STEPS_RANGE.start(),
                scripts::STEPS_RANGE.end()
            );
        /// The clock's backstop of one call.
        script_call_ms: u64 = Limits::DEFAULT.call_ms, range(scripts::CALL_MS_RANGE),
            format!(
                "Milliseconds one call of a script may take, whatever its steps say.\n\
                 Range: {} to {}.",
                scripts::CALL_MS_RANGE.start(),
                scripts::CALL_MS_RANGE.end()
            );
        /// Questions about the world in one event.
        script_reads: u32 = Limits::DEFAULT.reads, range(scripts::READS_RANGE),
            format!(
                "Questions about the world a script may ask for one event.\n\
                 Range: {} to {}.",
                scripts::READS_RANGE.start(),
                scripts::READS_RANGE.end()
            );
        /// What one answer of a script may make the server allocate.
        script_answer_kib: u32 = 64, range(scripts::ANSWER_KIB_RANGE),
            format!(
                "Kibibytes one answer of a script may make the server allocate.\n\
                 Range: {} to {}.",
                scripts::ANSWER_KIB_RANGE.start(),
                scripts::ANSWER_KIB_RANGE.end()
            );
        /// Events waiting for one script, past which its newest are dropped.
        script_waiting: u32 = 4096, range(scripts::WAITING_RANGE),
            format!(
                "Events that may wait for one script; past them its newest are dropped.\n\
                 Range: {} to {}.",
                scripts::WAITING_RANGE.start(),
                scripts::WAITING_RANGE.end()
            );
        /// What one pack's scripts may keep.
        script_storage_kib: u32 = 1024, range(scripts::STORAGE_KIB_RANGE),
            format!(
                "Kibibytes the scripts of one pack may keep in the world (`storage`).\n\
                 Range: {} to {}.",
                scripts::STORAGE_KIB_RANGE.start(),
                scripts::STORAGE_KIB_RANGE.end()
            );
        /// Keys one pack's scripts may keep.
        script_storage_keys: u32 = 4096, range(scripts::STORAGE_KEYS_RANGE),
            format!(
                "Keys the scripts of one pack may keep in the world.\n\
                 Range: {} to {}.",
                scripts::STORAGE_KEYS_RANGE.start(),
                scripts::STORAGE_KEYS_RANGE.end()
            );
        /// What one pack may set in one tick.
        script_storage_tick_kib: u32 = 64, range(scripts::STORAGE_TICK_KIB_RANGE),
            format!(
                "Kibibytes the scripts of one pack may set in one tick: what is written to disk for it.\n\
                 Range: {} to {}.",
                scripts::STORAGE_TICK_KIB_RANGE.start(),
                scripts::STORAGE_TICK_KIB_RANGE.end()
            );
        /// Timers one script has at once.
        script_timers: u32 = 1024, range(scripts::TIMERS_RANGE),
            format!(
                "Timers one script may have at once (`timers`).\n\
                 Range: {} to {}.",
                scripts::TIMERS_RANGE.start(),
                scripts::TIMERS_RANGE.end()
            );
        /// Seconds in which a script may fail before it is stopped.
        script_failures: u32 = Limits::DEFAULT.failures, range(scripts::FAILURES_RANGE),
            format!(
                "Seconds in which a script may fail, among the last `script_failure_seconds`, before it is\n\
                 stopped until `/scripts reload`; 1 stops it at its first failure. Past 1, an error of a\n\
                 script asked about an action refuses that action and does not count; one that runs too\n\
                 long or out of memory there is stopped at once.\n\
                 Range: {} to {}.",
                scripts::FAILURES_RANGE.start(),
                scripts::FAILURES_RANGE.end()
            );
        /// How far back the failures of a script count.
        script_failure_seconds: u32 = Limits::DEFAULT.failure_seconds,
            range(scripts::FAILURE_SECONDS_RANGE),
            format!(
                "Seconds a failure of a script counts for (`script_failures`).\n\
                 Range: {} to {}.",
                scripts::FAILURE_SECONDS_RANGE.start(),
                scripts::FAILURE_SECONDS_RANGE.end()
            );
        /// Areas one pack protects at once.
        script_areas: u32 = scripts::DEFAULT_AREAS, range(scripts::AREAS_RANGE),
            format!(
                "Areas one pack's scripts may protect at once (`areas`); every edit is looked up in them.\n\
                 Range: {} to {}.",
                scripts::AREAS_RANGE.start(),
                scripts::AREAS_RANGE.end()
            );
        /// Whether scripts may use the experimental modules.
        script_experimental: bool = false, none,
            "Let mods' scripts use the experimental parts of the script API (`emotes`), which may\n\
             change or go with a later version. Off by default: a script that uses one is left out.";
        /// Commands the scripts of one pack ask in one tick.
        script_pack_commands_per_tick: u32 = 512, range(scripts::COMMANDS_PER_TICK_RANGE),
            format!(
                "Commands the scripts of one pack ask in one tick, one that moves many stacks\n\
                 counting for more; past them its next events wait. Asked as a player's action is\n\
                 decided, they have as much again, past which those actions are refused, those on\n\
                 creatures apart from the others; and as blocks give, past which the blocks give\n\
                 what their packs say.\n\
                 Range: {} to {}.",
                scripts::COMMANDS_PER_TICK_RANGE.start(),
                scripts::COMMANDS_PER_TICK_RANGE.end()
            );
        /// Commands the scripts of all packs ask in one tick.
        script_commands_per_tick: u32 = 1024, range(scripts::COMMANDS_PER_TICK_RANGE),
            format!(
                "The same for all packs together. Past it, one asked about an action may still ask for less\n\
                 than an equal share of it, so that a noisy pack has no action of another refused.\n\
                 Range: {} to {}.",
                scripts::COMMANDS_PER_TICK_RANGE.start(),
                scripts::COMMANDS_PER_TICK_RANGE.end()
            );
        /// Lines the scripts may put in the server's log in one tick.
        script_log_lines_per_tick: u32 = scripts::DEFAULT_LOG_LINES_PER_TICK,
            range(scripts::LOG_LINES_PER_TICK_RANGE),
            format!(
                "Lines the scripts may put in the log in one tick; the rest are counted.\n\
                 Range: {} to {}.",
                scripts::LOG_LINES_PER_TICK_RANGE.start(),
                scripts::LOG_LINES_PER_TICK_RANGE.end()
            );
        /// How often the log is warned of what the scripts could not do.
        script_warn_interval_ticks: u32 = scripts::DEFAULT_WARN_INTERVAL_TICKS,
            range(scripts::WARN_INTERVAL_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) between two warnings about the commands the\n\
                 scripts were refused and the events they missed.\n\
                 Range: {} to {}.",
                scripts::WARN_INTERVAL_TICKS_RANGE.start(),
                scripts::WARN_INTERVAL_TICKS_RANGE.end()
            );
        max_input_messages_per_frame: usize = MAX_INPUT_MESSAGES_PER_FRAME,
            ceiling(1, MAX_INPUT_MESSAGES_PER_FRAME),
            format!(
                "Movement input messages read per client and server frame (excess dropped).\n\
                 Range: 1 to {MAX_INPUT_MESSAGES_PER_FRAME} (code ceiling)."
            );
        edit_burst: u32 = EDIT_BURST, range(EDIT_BURST_RANGE),
            format!(
                "Block edits a client may send in a burst (token bucket size).\n\
                 Range: {} to {}.",
                EDIT_BURST_RANGE.start(),
                EDIT_BURST_RANGE.end()
            );
        edit_refill_ticks: u32 = EDIT_REFILL_TICKS, range(EDIT_REFILL_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) per edit token given back.\n\
                 Range: {} to {}.",
                EDIT_REFILL_TICKS_RANGE.start(),
                EDIT_REFILL_TICKS_RANGE.end()
            );
        interact_burst: u32 = INTERACT_BURST, range(EDIT_BURST_RANGE),
            format!(
                "Presses on blocks (interactions) a client may send in a burst, each also\n\
                 one of its block edits.\n\
                 Range: {} to {}.",
                EDIT_BURST_RANGE.start(),
                EDIT_BURST_RANGE.end()
            );
        interact_refill_ticks: u32 = INTERACT_REFILL_TICKS, range(EDIT_REFILL_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) per press given back.\n\
                 Range: {} to {}.",
                EDIT_REFILL_TICKS_RANGE.start(),
                EDIT_REFILL_TICKS_RANGE.end()
            );
        mining_tolerance_ticks: u32 = MINING_TOLERANCE_TICKS, range(MINING_TOLERANCE_RANGE),
            format!(
                "Server ticks (30 per second) a block may break before its mining time is\n\
                 over, for a client's late message. Range: {} to {} (all but no check).",
                MINING_TOLERANCE_RANGE.start(),
                MINING_TOLERANCE_RANGE.end()
            );
        /// The longest command line run, in bytes (`commands`, ADR 0031).
        command_max_bytes: u32 = DEFAULT_COMMAND_MAX_BYTES, range(COMMAND_MAX_BYTES_RANGE),
            format!(
                "The longest command line a player may run, in bytes.\n\
                 Range: {} to {}.",
                COMMAND_MAX_BYTES_RANGE.start(),
                COMMAND_MAX_BYTES_RANGE.end()
            );
        /// Commands a player may send in a burst (`commands`).
        command_burst: u32 = DEFAULT_COMMAND_BURST, range(COMMAND_BURST_RANGE),
            format!(
                "Commands a player may send in a burst (token bucket size).\n\
                 Range: {} to {}.",
                COMMAND_BURST_RANGE.start(),
                COMMAND_BURST_RANGE.end()
            );
        /// Ticks per command token given back (`commands`).
        command_refill_ticks: u32 = DEFAULT_COMMAND_REFILL_TICKS, range(COMMAND_REFILL_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) per command token given back.\n\
                 Range: {} to {}.",
                COMMAND_REFILL_TICKS_RANGE.start(),
                COMMAND_REFILL_TICKS_RANGE.end()
            );
        /// Refusals in a row past which a flooding player is no longer answered (`commands`).
        command_silence_after: u32 = DEFAULT_COMMAND_SILENCE_AFTER,
            range(COMMAND_SILENCE_AFTER_RANGE),
            format!(
                "Commands refused in a row (over the rate limit) after which a player is no\n\
                 longer answered until it slows down. Range: {} to {}.",
                COMMAND_SILENCE_AFTER_RANGE.start(),
                COMMAND_SILENCE_AFTER_RANGE.end()
            );
        /// Players at least `admin` whatever their stored role (ADR 0031).
        admins: AdminList = AdminList::default(), none then check_admins,
            format!(
                "Dedicated server only: players who are at least admin, by their number in the\n\
                 world this server opens (/whoami shows it), whatever their stored role; never\n\
                 stored, so removing one here takes it back. A number the world has not given\n\
                 yet is ignored. Refused on the local network without a netcode key of your own\n\
                 (VOXEL_NETCODE_KEY): anybody there could join as that player.\n\
                 At most {MAX_INITIAL_ADMINS}, none 0, each once."
            );
        max_edit_requests_per_frame: usize = MAX_EDIT_REQUESTS_PER_FRAME,
            ceiling(1, MAX_EDIT_REQUESTS_PER_FRAME),
            format!(
                "Edit requests read per client and server frame (excess dropped).\n\
                 Range: 1 to {MAX_EDIT_REQUESTS_PER_FRAME} (code ceiling)."
            );
        /// Intents read per client and server frame, of every kind (`intents`).
        max_intents_per_frame: usize = DEFAULT_MAX_INTENTS_PER_FRAME,
            range(MAX_INTENTS_PER_FRAME_RANGE),
            format!(
                "Requests of every kind read per client and server frame (excess dropped); a\n\
                 client that goes past it again and again is refused.\n\
                 Range: {} to {}.",
                MAX_INTENTS_PER_FRAME_RANGE.start(),
                MAX_INTENTS_PER_FRAME_RANGE.end()
            );
        worldgen_column_cache: usize = DEFAULT_COLUMN_CACHE, range(COLUMN_CACHE_RANGE),
            format!(
                "Chunk columns the world generator keeps in memory, for the chunks and as many\n\
                 again for the far view (about 80 KiB each).\n\
                 Range: {} to {}.",
                COLUMN_CACHE_RANGE.start(),
                COLUMN_CACHE_RANGE.end()
            );
        generation_tasks_per_tick: usize = DEFAULT_GENERATION_TASKS_PER_TICK,
            ceiling(1, MAX_GENERATION_TASKS_PER_TICK),
            format!(
                "Chunk generation tasks started per server tick.\n\
                 Range: 1 to {MAX_GENERATION_TASKS_PER_TICK} (code ceiling)."
            );
        generation_max_tasks: usize = DEFAULT_GENERATION_MAX_TASKS,
            ceiling(1, MAX_GENERATION_MAX_TASKS),
            format!(
                "Chunk generation tasks in flight at most (run off the tick, on the generation\n\
                 threads). Range: 1 to {MAX_GENERATION_MAX_TASKS} (code ceiling)."
            );
        generation_results_per_tick: usize = DEFAULT_GENERATION_RESULTS_PER_TICK,
            ceiling(1, MAX_GENERATION_RESULTS_PER_TICK),
            format!(
                "Generated chunks loaded into the world per server tick.\n\
                 Range: 1 to {MAX_GENERATION_RESULTS_PER_TICK} (code ceiling)."
            );
        /// Threads of the generation pool; 0 (the default) sizes it from the machine
        /// (`world::auto_generation_threads`, `world::integrated_generation_threads`), hence
        /// a floor of 0.
        generation_threads: usize = AUTO_GENERATION_THREADS, ceiling(0, MAX_GENERATION_THREADS),
            format!(
                "Threads that generate chunks: the server's own pool (in single player, never\n\
                 the threads the client meshes on). 0: half of this machine's logical cores,\n\
                 a quarter in single player, at least 1. Range: 0 to {MAX_GENERATION_THREADS} (code ceiling)."
            );
        chunk_unload_delay_ticks: u32 = DEFAULT_UNLOAD_DELAY_TICKS,
            ceiling(1, MAX_UNLOAD_DELAY_TICKS),
            format!(
                "Server ticks (30 per second) an unmodified chunk no player wants stays in\n\
                 memory (modified chunks stay until worlds are saved).\n\
                 Range: 1 to {MAX_UNLOAD_DELAY_TICKS} (code ceiling)."
            );
        /// Ticks before a chunk whose load failed for a passing reason is tried again.
        chunk_load_retry_ticks: u32 = DEFAULT_LOAD_RETRY_TICKS, ceiling(1, MAX_LOAD_RETRY_TICKS),
            format!(
                "Server ticks before a chunk whose load from the world database failed for a\n\
                 passing reason (a lock held by another program, an I/O error) is tried again;\n\
                 it is never generated meanwhile. After 3 failures the players around it get the\n\
                 other chunks without it, and it is tried 10 times less often.\n\
                 Range: 1 to {MAX_LOAD_RETRY_TICKS} (code ceiling)."
            );
        /// Journal rows after which a chunk's next edit carries a checkpoint.
        chunk_checkpoint_edits: usize = DEFAULT_CHECKPOINT_EDITS, ceiling(1, MAX_CHECKPOINT_EDITS),
            format!(
                "Edits of a chunk journaled after its last full save (checkpoint) before its\n\
                 next edit saves it whole again: bounds the journal replayed when the chunk\n\
                 is loaded. Range: 1 to {MAX_CHECKPOINT_EDITS} (code ceiling)."
            );
        /// Checkpoints the scheduler adds to a tick, beyond the ones edits make due.
        chunk_checkpoints_per_tick: usize = DEFAULT_CHECKPOINTS_PER_TICK,
            ceiling(1, MAX_CHECKPOINTS_PER_TICK),
            format!(
                "Full chunk saves (checkpoints) the scheduler adds to a server tick, beyond the\n\
                 ones edits make due (a chunk's first edit, chunk_checkpoint_edits): chunks\n\
                 waiting to be unloaded, then the longest journals past max_journal_rows, then\n\
                 journals older than chunk_checkpoint_age_ticks, then the first save of each\n\
                 explored chunk. Range: 1 to {MAX_CHECKPOINTS_PER_TICK} (code ceiling)."
            );
        /// Queued block updates checked per tick (blocks losing their support).
        block_updates_per_tick: usize = crate::mechanisms::DEFAULT_BLOCK_UPDATES_PER_TICK,
            ceiling(
                crate::mechanisms::MIN_BLOCK_UPDATES_PER_TICK,
                crate::mechanisms::MAX_BLOCK_UPDATES_PER_TICK
            ),
            format!(
                "Block updates the server checks per tick: after a change, the block above it\n\
                 breaks if it needed the changed one as its support (a block standing on a block\n\
                 that is broken), and its own change queues the next one up. A block that comes\n\
                 down counts as one. The rest waits for the next tick. Range: {} to {} (code\n\
                 ceiling).",
                crate::mechanisms::MIN_BLOCK_UPDATES_PER_TICK,
                crate::mechanisms::MAX_BLOCK_UPDATES_PER_TICK
            );
        /// Owed support checks judged per tick (ADR 0038: the checks a chunk owes when it
        /// loads, after the queued block updates).
        support_catch_up_per_tick: usize = crate::mechanisms::DEFAULT_SUPPORT_CATCH_UP_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SUPPORT_CATCH_UP_PER_TICK),
            format!(
                "Support checks a chunk owes when it loads (a block whose support went while it\n\
                 was unloaded, or after a stop), judged per tick after the block updates: the\n\
                 rest waits for the next tick. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SUPPORT_CATCH_UP_PER_TICK
            );
        /// The most cells one collapse removes (ADR 0045): a structure losing the ground falls
        /// at once, within the smaller of its own cap and this.
        collapse_max_cells: usize = crate::mechanisms::MAX_COLLAPSE_CELLS,
            ceiling(1, crate::mechanisms::MAX_COLLAPSE_CELLS),
            format!(
                "Cells one collapse may bring down at most: breaking a member of a structure\n\
                 (blocks a pack makes fall together when they lose the ground) removes every\n\
                 part no longer held, in one event, if it is no larger than this and the\n\
                 structure's own cap; a larger one only loses the broken block. Range: 1 to {}\n\
                 (code ceiling).",
                crate::mechanisms::MAX_COLLAPSE_CELLS
            );
        /// Fluid cells having their turn per tick (ADR 0047).
        fluid_updates_per_tick: usize = crate::mechanisms::DEFAULT_FLUID_UPDATES_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_FLUID_UPDATES_PER_TICK),
            format!(
                "Fluid cells that may flow per tick, in all: a flood past it goes on in the next\n\
                 ticks, slower. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_FLUID_UPDATES_PER_TICK
            );
        /// Of those, in one chunk.
        fluid_updates_per_chunk_per_tick: usize =
            crate::mechanisms::DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_FLUID_UPDATES_PER_TICK),
            format!(
                "Fluid cells that may flow per tick in one chunk, so that a flood leaves turns\n\
                 to the rest of the world. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_FLUID_UPDATES_PER_TICK
            );
        /// Chunk borders whose fluids meet per tick, after a chunk loads.
        fluid_borders_per_tick: usize = crate::mechanisms::DEFAULT_FLUID_BORDERS_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_FLUID_BORDERS_PER_TICK),
            format!(
                "Borders between loaded chunks looked at per tick, once each after a chunk\n\
                 loads, for fluid that goes on flowing across them. A border full of fluid\n\
                 counts for several and takes several ticks. Range: 1 to {} (code\n\
                 ceiling).",
                crate::mechanisms::MAX_FLUID_BORDERS_PER_TICK
            );
        /// Of the borders to look at, those between two generated chunks that may wait.
        max_waiting_fluid_borders: usize = crate::mechanisms::DEFAULT_MAX_WAITING_FLUID_BORDERS,
            ceiling(1, crate::mechanisms::MAX_WAITING_FLUID_BORDERS),
            format!(
                "Borders between two generated chunks that may wait to be looked at, in a world\n\
                 whose content changed since it was made: past it one is looked at when one of its\n\
                 chunks loads again. Those of a chunk somebody changed always wait their turn.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_WAITING_FLUID_BORDERS
            );
        /// Scheduled block changes made or judged per tick (ADR 0052).
        scheduled_changes_per_tick: usize = crate::mechanisms::DEFAULT_SCHEDULED_CHANGES_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SCHEDULED_CHANGES_PER_TICK),
            format!(
                "Changes blocks owe by themselves (a press that goes back after a while) made per\n\
                 tick, in all: past it they come in the next ticks. Range: 1 to {} (code\n\
                 ceiling).",
                crate::mechanisms::MAX_SCHEDULED_CHANGES_PER_TICK
            );
        /// Of those, in one chunk.
        scheduled_changes_per_chunk_per_tick: usize =
            crate::mechanisms::DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SCHEDULED_CHANGES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SCHEDULED_CHANGES_PER_TICK
            );
        /// Scheduled changes one chunk may hold.
        max_scheduled_per_chunk: usize = crate::mechanisms::DEFAULT_MAX_SCHEDULED_PER_CHUNK,
            ceiling(1, crate::mechanisms::MAX_SCHEDULED_PER_CHUNK),
            format!(
                "Such changes one chunk may have pending: past it an edit that would add one is\n\
                 refused, so no block stays pressed for good. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SCHEDULED_PER_CHUNK
            );
        /// Ticks before such a change that could not be made is tried again.
        revert_retry_ticks: u32 = crate::mechanisms::DEFAULT_REVERT_RETRY_TICKS,
            ceiling(1, crate::mechanisms::MAX_REVERT_RETRY_TICKS),
            format!(
                "Server ticks (30 per second) before a block a player keeps from going back (they\n\
                 stand where it would close) tries again. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_REVERT_RETRY_TICKS
            );
        /// Blocks one fall brings down (ADR 0045, `falls`).
        fall_max_column_cells: usize = crate::mechanisms::DEFAULT_FALL_MAX_COLUMN_CELLS,
            ceiling(1, crate::mechanisms::MAX_FALL_COLUMN_CELLS),
            format!(
                "Blocks of a column that come down together when nothing is left under it, from\n\
                 the lowest: those above follow in a fall of their own. Range: 1 to {} (code\n\
                 ceiling).",
                crate::mechanisms::MAX_FALL_COLUMN_CELLS
            );
        /// Cells one fall goes down.
        fall_max_distance: u16 = crate::mechanisms::DEFAULT_FALL_MAX_DISTANCE,
            ceiling(1, crate::mechanisms::MAX_FALL_DISTANCE),
            format!(
                "Cells such a fall goes down at once: a deeper one goes on at the next tick. A\n\
                 block whose pack says how far it may fall follows its pack. Range: 1 to {}\n\
                 (code ceiling).",
                crate::mechanisms::MAX_FALL_DISTANCE
            );
        /// Ticks before a fall a player is in the way of is tried again.
        fall_retry_ticks: u32 = crate::mechanisms::DEFAULT_FALL_RETRY_TICKS,
            ceiling(1, crate::mechanisms::MAX_FALL_RETRY_TICKS),
            format!(
                "Server ticks (30 per second) before a block that would come down on a player\n\
                 tries again. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_FALL_RETRY_TICKS
            );
        /// Ticks before a push (ADR 0057, `pushes`) a player is in the way of is tried again.
        push_retry_ticks: u32 = crate::mechanisms::DEFAULT_PUSH_RETRY_TICKS,
            ceiling(1, crate::mechanisms::MAX_PUSH_RETRY_TICKS),
            format!(
                "Server ticks (30 per second) before a block that would push others onto a player\n\
                 tries again. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_PUSH_RETRY_TICKS
            );
        /// Events judged per tick for the blocks that answer them (ADR 0058, `responds`).
        responses_per_tick: usize = crate::mechanisms::DEFAULT_RESPONSES_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_RESPONSES_PER_TICK),
            format!(
                "Things that happen to blocks (a press, a change beside them, a step) judged per\n\
                 tick, in all, for those whose pack says what they answer: past it they come in\n\
                 the next ticks. One that changes several cells counts as so many.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_RESPONSES_PER_TICK
            );
        /// Of those, in one chunk.
        responses_per_chunk_per_tick: usize = crate::mechanisms::DEFAULT_RESPONSES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_RESPONSES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_RESPONSES_PER_TICK
            );
        /// How many answers may follow from one another.
        max_response_chain: u16 = crate::mechanisms::DEFAULT_MAX_RESPONSE_CHAIN,
            ceiling(1, crate::mechanisms::MAX_RESPONSE_CHAIN),
            format!(
                "How many answers of blocks may follow from one another, a tick apart, before they\n\
                 stop: blocks that would answer each other without end. Range: 1 to {} (code\n\
                 ceiling).",
                crate::mechanisms::MAX_RESPONSE_CHAIN
            );
        /// Changes made per tick by the blocks that change as time passes (ADR 0053, `timed`).
        timed_changes_per_tick: usize = crate::mechanisms::DEFAULT_TIMED_CHANGES_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_TIMED_CHANGES_PER_TICK),
            format!(
                "Changes made per tick, in all, by the blocks that change by themselves as time\n\
                 passes, in the chunks some player holds: past it they come in the next ticks,\n\
                 and each is then where its time says all the same. Range: 1 to {} (code\n\
                 ceiling).",
                crate::mechanisms::MAX_TIMED_CHANGES_PER_TICK
            );
        /// Of those, in one chunk.
        timed_changes_per_chunk_per_tick: usize =
            crate::mechanisms::DEFAULT_TIMED_CHANGES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_TIMED_CHANGES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_TIMED_CHANGES_PER_TICK
            );
        /// How many of them have their speed judged again per tick.
        timed_checks_per_tick: usize = crate::mechanisms::DEFAULT_TIMED_CHECKS_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_TIMED_CHECKS_PER_TICK),
            format!(
                "How many of those blocks are looked at per tick for what stops them or changes\n\
                 their speed, once something changed around them or their chunk came. One that\n\
                 looks far counts for more. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_TIMED_CHECKS_PER_TICK
            );
        /// How many such blocks one chunk may hold.
        timed_records_per_chunk: usize = crate::mechanisms::DEFAULT_TIMED_RECORDS_PER_CHUNK,
            ceiling(1, crate::mechanisms::MAX_TIMED_RECORDS_PER_CHUNK),
            format!(
                "How many of those blocks one chunk may hold: each is a row of the world\n\
                 database. A player cannot place one past it; one that comes otherwise stays as\n\
                 it is. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_TIMED_RECORDS_PER_CHUNK
            );
        /// The most the time a chunk spends unloaded counts for them.
        timed_max_unloaded_ticks: u32 = crate::mechanisms::DEFAULT_TIMED_MAX_UNLOADED_TICKS,
            ceiling(0, crate::mechanisms::MAX_TIMED_MAX_UNLOADED_TICKS),
            format!(
                "Server ticks (30 per second) the time a chunk spends unloaded counts for, at\n\
                 most, for those blocks when it comes back: the time of the running server, not\n\
                 the time it is stopped. 0: they wait for a player. Range: 0 to {} (code\n\
                 ceiling, a year).",
                crate::mechanisms::MAX_TIMED_MAX_UNLOADED_TICKS
            );
        /// Cells taken per tick by the blocks that spread (ADR 0060, `spreads`).
        spread_changes_per_tick: usize = crate::mechanisms::DEFAULT_SPREAD_CHANGES_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SPREAD_CHANGES_PER_TICK),
            format!(
                "Cells taken per tick, in all, by the blocks that spread onto those around them, in\n\
                 the chunks some player holds: past it they come in the next ticks. One whose\n\
                 tests look far counts for more. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SPREAD_CHANGES_PER_TICK
            );
        /// Of those, in one chunk.
        spread_changes_per_chunk_per_tick: usize =
            crate::mechanisms::DEFAULT_SPREAD_CHANGES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SPREAD_CHANGES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SPREAD_CHANGES_PER_TICK
            );
        /// How many cells are looked at per tick for a block that would take them.
        spread_checks_per_tick: usize = crate::mechanisms::DEFAULT_SPREAD_CHECKS_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SPREAD_CHECKS_PER_TICK),
            format!(
                "How many cells are looked at per tick for a block beside them that would take\n\
                 them, once something changed around them or their chunk came. One that looks far\n\
                 counts for more. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SPREAD_CHECKS_PER_TICK
            );
        /// How many cells of one chunk may wait to be taken.
        max_spreads_per_chunk: usize = crate::mechanisms::DEFAULT_MAX_SPREADS_PER_CHUNK,
            ceiling(1, crate::mechanisms::MAX_SPREADS_PER_CHUNK),
            format!(
                "How many cells of one chunk may wait to be taken by the blocks around them, in\n\
                 memory. One past it stays as it is until something changes near it or its chunk\n\
                 loads again. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SPREADS_PER_CHUNK
            );
        /// Blocks looked at per tick to work out signals (ADR 0075, `signal`).
        signal_cells_per_tick: usize = crate::mechanisms::DEFAULT_SIGNAL_CELLS_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_SIGNAL_CELLS_PER_TICK),
            format!(
                "Blocks looked at per tick, in all, to work out how strong the signals that\n\
                 changed are, in the chunks some player holds; one that changes counts for\n\
                 several. Past it the others wait for the next ticks. Range: 1 to {} (code\n\
                 ceiling).",
                crate::mechanisms::MAX_SIGNAL_CELLS_PER_TICK
            );
        /// How many blocks one change of a signal may have looked at.
        signal_network_max_cells: usize = crate::mechanisms::DEFAULT_SIGNAL_NETWORK_MAX_CELLS,
            ceiling(1, crate::mechanisms::MAX_SIGNAL_NETWORK_MAX_CELLS),
            format!(
                "How many blocks that carry a signal one change of it may have looked at, which\n\
                 are those within twice as many steps as it goes, however far its wires do. Past\n\
                 it the signal stays as it was there. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_SIGNAL_NETWORK_MAX_CELLS
            );
        /// Cells looked at per tick for the structures players build (ADR 0094, `matches`).
        structure_cells_per_tick: usize = crate::mechanisms::DEFAULT_STRUCTURE_CELLS_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_STRUCTURE_CELLS_PER_TICK),
            format!(
                "Cells looked at per tick, in all, to tell whether the structures players build\n\
                 around a block are there, once one of their cells changed or their chunk came.\n\
                 Past it the others wait for the next ticks. Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_STRUCTURE_CELLS_PER_TICK
            );
        /// Moves per tick of the blocks that keep a fluid (ADR 0098).
        fluid_moves_per_tick: usize = crate::mechanisms::DEFAULT_FLUID_MOVES_PER_TICK,
            ceiling(1, crate::mechanisms::MAX_FLUID_MOVES_PER_TICK),
            format!(
                "Moves per tick, in all, of the blocks that draw a fluid and drain it by\n\
                 themselves, those that find nothing to move included, and as many blocks\n\
                 that show how much they hold. Past it the others wait for the next ticks.\n\
                 Range: 1 to {} (code ceiling).",
                crate::mechanisms::MAX_FLUID_MOVES_PER_TICK
            );
        /// Ticks a chunk's journal may grow (from its first row) before it gets a checkpoint.
        chunk_checkpoint_age_ticks: u32 = DEFAULT_CHECKPOINT_AGE_TICKS,
            ceiling(1, MAX_CHECKPOINT_AGE_TICKS),
            format!(
                "Server ticks (30 per second) a chunk's journal may grow, from its first edit\n\
                 after its last checkpoint, before the scheduler saves the chunk whole.\n\
                 Range: 1 to {MAX_CHECKPOINT_AGE_TICKS} (code ceiling)."
            );
        /// Ticks the world's clock goes without being saved while nothing else is.
        world_clock_save_interval_ticks: u32 = DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
            ceiling(
                MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
                MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS
            ),
            format!(
                "Server ticks (30 per second) the world's clock, the time what lasts in the world\n\
                 is counted in, goes without being saved while nothing else is: what a crash of a\n\
                 server where nothing changes takes from the world's time, at most.\n\
                 Range: {MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS} to \
                 {MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS} (code ceiling)."
            );
        /// The world's clock advances while nobody plays.
        world_clock_runs_when_empty: bool = false, none,
            "Let the world's time pass while nobody plays. Off by default: what changes with\n\
             time waits for the players, who find the world as the last of them left it.\n\
             On, it goes on for as long as the server runs, and they find what it did.";
        /// Journal rows of all the loaded chunks past which the longest journals get checkpoints.
        max_journal_rows: usize = DEFAULT_MAX_JOURNAL_ROWS,
            ceiling(MIN_JOURNAL_ROWS, MAX_JOURNAL_ROWS_TOTAL),
            format!(
                "Journaled edits of all the loaded chunks together past which the scheduler\n\
                 saves whole the chunks with the longest journals first.\n\
                 Range: {MIN_JOURNAL_ROWS} to {MAX_JOURNAL_ROWS_TOTAL} (code ceiling)."
            );
        /// Explored chunks held past their unload delay for their first save, at most.
        max_unload_waits: usize = DEFAULT_MAX_UNLOAD_WAITS, ceiling(1, MAX_UNLOAD_WAITS),
            format!(
                "Explored chunks (generated, never saved) kept in memory past their unload\n\
                 delay until their first save, at most: past it, an explored chunk unloads\n\
                 unsaved (generated again identical when needed; logged once, a sign that\n\
                 chunk_checkpoints_per_tick is too low for the players' moves).\n\
                 Range: 1 to {MAX_UNLOAD_WAITS} (code ceiling)."
            );
        max_modified_chunks: usize = DEFAULT_MAX_MODIFIED_CHUNKS, ceiling(1, MAX_MODIFIED_CHUNKS),
            format!(
                "Edited chunks in memory at most (an idle one unloads once its edits are\n\
                 on disk): past it, an edit that would modify one more chunk is refused.\n\
                 Range: 1 to {MAX_MODIFIED_CHUNKS} (code ceiling)."
            );
        /// Unset, it follows a lowered `max_modified_chunks` (`ServerConfig::load`).
        max_modified_chunks_per_client: usize = DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
            ceiling(1, MAX_MODIFIED_CHUNKS) then check_quota_within_cap,
            "Modified chunks in memory one player may have edited first, so that one player\n\
             cannot use up max_modified_chunks for everyone; a chunk saved and unloaded\n\
             frees its place, reconnecting does not. Range: 1 to max_modified_chunks.";
        /// The default role (`player`) holds `mossholm.fly` (ADR 0026: flight is a
        /// capability of the roles, ADR 0031), so every role above it too. A cheat: it counts
        /// only in a world that allows cheats. The owner (single player's host) and `admin`
        /// fly there whatever this says.
        allow_flight: bool = false, none,
            "Let every player fly (double tap Space: no gravity, Space up, Ctrl down, Shift\n\
             faster; collisions stay on): the default role gets the mossholm.fly capability.\n\
             Flying is a cheat: only in a world that allows cheats. Off by default; the\n\
             owner (single player's host) and admins fly there anyway, and /grant gives\n\
             mossholm.fly to one player. Fly speeds are simulation rules (ADR 0026):\n\
             max_fly_speed only caps them.";
        /// The default role's fly speed quota (ADR 0026 amendment), inherited by
        /// the roles above it that set none; `FLY_SPEED_MIN..=FLY_SPEED_MAX`. Not the owner's
        /// nor `admin`'s, which may use every level.
        max_fly_speed: i8 = DEFAULT_MAX_FLY_SPEED, range(FLY_SPEED_MIN..=FLY_SPEED_MAX),
            format!(
                "Fastest fly speed level a player of the default role (and the roles above it\n\
                 but admin) may pick with the mouse wheel when it may fly: 0 is the base fly\n\
                 speed (about 11 m/s), each level about x1.41, 2 is x2, {FLY_SPEED_MAX} is x8. Slower\n\
                 levels, down to {FLY_SPEED_MIN} (x0.25), are always allowed. The owner (single\n\
                 player's host) and admins may use every level (ADR 0026).\n\
                 Range: {FLY_SPEED_MIN} to {FLY_SPEED_MAX}."
            );
        /// A server tick longer than this, in ms, is logged as slow (`metrics::slow_tick`).
        slow_tick_ms: u32 = DEFAULT_SLOW_TICK_MS, range(SLOW_TICK_MS_RANGE),
            format!(
                "A server tick (all its work, 30 per second, budget 33 ms) longer than this, in\n\
                 milliseconds, is logged as a warning with where the time went. Every slow tick\n\
                 is counted. Range: {} to {}.",
                SLOW_TICK_MS_RANGE.start(),
                SLOW_TICK_MS_RANGE.end()
            );
        /// At most one slow-tick warning per this many ms; 0 logs every slow tick.
        slow_tick_log_interval_ms: u32 = DEFAULT_SLOW_TICK_LOG_INTERVAL_MS,
            range(SLOW_TICK_LOG_INTERVAL_MS_RANGE),
            format!(
                "At most one slow-tick warning per this many milliseconds (the next one says\n\
                 how many were not logged). 0 logs every slow tick. Range: {} to {}.",
                SLOW_TICK_LOG_INTERVAL_MS_RANGE.start(),
                SLOW_TICK_LOG_INTERVAL_MS_RANGE.end()
            );
        /// Ticks in a row a system may fail in before the server stops (`failures.rs`).
        failed_system_stop_ticks: u32 = DEFAULT_FAILED_SYSTEM_STOP_TICKS,
            range(FAILED_SYSTEM_STOP_TICKS_RANGE),
            format!(
                "A part of the server that fails (a bug) in this many ticks (30 per second), never\n\
                 more than two good ones between two failures, stops the server: it saves the\n\
                 world, then ends with an error code. 0 never stops it. Range: {} to {}.",
                FAILED_SYSTEM_STOP_TICKS_RANGE.start(),
                FAILED_SYSTEM_STOP_TICKS_RANGE.end()
            );
        /// At most one line per failing system per this many ms; 0 logs every failure.
        failed_system_log_interval_ms: u32 = DEFAULT_FAILED_SYSTEM_LOG_INTERVAL_MS,
            range(FAILED_SYSTEM_LOG_INTERVAL_MS_RANGE),
            format!(
                "At most one error line per this many milliseconds for each part that fails (the\n\
                 next one says how many were not logged). 0 logs every failure. Range: {} to {}.",
                FAILED_SYSTEM_LOG_INTERVAL_MS_RANGE.start(),
                FAILED_SYSTEM_LOG_INTERVAL_MS_RANGE.end()
            );
        /// A JSON Lines file the dedicated server appends its metrics to; empty: none
        /// (`metrics/file.rs`, ADR 0030 step LT-2a).
        metrics_file: String = String::new(), none,
            String::from(
                "A JSON Lines file the dedicated server appends its metrics to (tick times by\n\
                 phase as histograms, counters), one row per metrics_interval_ms, for load tests\n\
                 and monitoring. Relative to the working directory. Empty: no file.",
            );
        /// Milliseconds between two rows of the metrics file.
        metrics_interval_ms: u32 = DEFAULT_METRICS_INTERVAL_MS,
            range(METRICS_INTERVAL_MS_RANGE),
            format!(
                "Milliseconds between two rows of the metrics file (rounded to whole server\n\
                 ticks). Range: {} to {}.",
                METRICS_INTERVAL_MS_RANGE.start(),
                METRICS_INTERVAL_MS_RANGE.end()
            );
        /// How long a connected client may take to answer `Ready`, in ms
        /// (`joining/pre_game.rs`).
        pre_game_timeout_ms: u32 = DEFAULT_PRE_GAME_TIMEOUT_MS,
            range(PRE_GAME_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds a connected client may take to check the server's content and\n\
                 answer that it is ready; past it the client is refused. Range: {} to {}.",
                PRE_GAME_TIMEOUT_MS_RANGE.start(),
                PRE_GAME_TIMEOUT_MS_RANGE.end()
            );
        /// A client is refused at this many violations (`pre_game.rs`).
        pre_game_violation_limit: u32 = DEFAULT_PRE_GAME_VIOLATION_LIMIT,
            range(PRE_GAME_VIOLATION_LIMIT_RANGE),
            format!(
                "A client is refused at its Nth violation: a handshake message out of turn, a\n\
                 message no client sends or that cannot be read, a second or a frame past its\n\
                 limits (an honest client has none; 4 tolerates 3). Range: {} to {}.",
                PRE_GAME_VIOLATION_LIMIT_RANGE.start(),
                PRE_GAME_VIOLATION_LIMIT_RANGE.end()
            );
        /// Guests an integrated server makes room for besides its host (the `game` binary,
        /// ADR 0018 amendment of 2026-12-12); the dedicated server ignores it.
        max_lan_guests: u32 = DEFAULT_MAX_LAN_GUESTS,
            range(MAX_LAN_GUESTS_RANGE),
            format!(
                "Single player only: how many guests the world can take besides its host once\n\
                 opened to the local network (fixed when the world starts). Range: {} to {}.",
                MAX_LAN_GUESTS_RANGE.start(),
                MAX_LAN_GUESTS_RANGE.end()
            );
        /// The UDP port LAN opens on (`lan.rs`); 0 lets the OS pick.
        lan_port: u32 = DEFAULT_LAN_PORT,
            range(LAN_PORT_RANGE),
            format!(
                "Single player only: the UDP port the world opens to the local network on; 0\n\
                 lets the system pick a free one. Range: {} to {}.",
                LAN_PORT_RANGE.start(),
                LAN_PORT_RANGE.end()
            );
        /// How long a new UDP link may stay unauthenticated, in ms (`lan.rs`).
        lan_link_timeout_ms: u32 = DEFAULT_LAN_LINK_TIMEOUT_MS,
            range(LAN_LINK_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds a new UDP connection may take to authenticate before it is\n\
                 dropped (scans, wrong games). Range: {} to {}.",
                LAN_LINK_TIMEOUT_MS_RANGE.start(),
                LAN_LINK_TIMEOUT_MS_RANGE.end()
            );
        /// UDP links waiting to authenticate, all peers together (`lan.rs`).
        max_pending_udp_links: u32 = DEFAULT_MAX_PENDING_UDP_LINKS,
            range(MAX_PENDING_UDP_LINKS_RANGE),
            format!(
                "UDP connections waiting to authenticate, all together; past it a new one is\n\
                 ignored until it times out. Range: {} to {}.",
                MAX_PENDING_UDP_LINKS_RANGE.start(),
                MAX_PENDING_UDP_LINKS_RANGE.end()
            );
        /// Of those, how many from one address (`lan.rs`).
        max_pending_udp_links_per_address: u32 = DEFAULT_MAX_PENDING_UDP_LINKS_PER_ADDRESS,
            range(MAX_PENDING_UDP_LINKS_PER_ADDRESS_RANGE),
            format!(
                "Of those, how many may come from one address, so that one machine leaves room\n\
                 to the others. Range: {} to {}.",
                MAX_PENDING_UDP_LINKS_PER_ADDRESS_RANGE.start(),
                MAX_PENDING_UDP_LINKS_PER_ADDRESS_RANGE.end()
            );
        /// Packets per second a waiting UDP link may send (`lan.rs`).
        pending_link_packets_per_second: u32 = DEFAULT_PENDING_LINK_PACKETS_PER_SECOND,
            range(PENDING_LINK_PACKETS_PER_SECOND_RANGE),
            format!(
                "Packets per second a UDP connection may send while it authenticates; the rest\n\
                 is dropped. Range: {} to {}.",
                PENDING_LINK_PACKETS_PER_SECOND_RANGE.start(),
                PENDING_LINK_PACKETS_PER_SECOND_RANGE.end()
            );
        /// Packets per second a connected UDP link may send (`lan.rs`).
        link_packets_per_second: u32 = DEFAULT_LINK_PACKETS_PER_SECOND,
            range(LINK_PACKETS_PER_SECOND_RANGE),
            format!(
                "Packets per second a connected client may send over UDP; the rest is dropped,\n\
                 and a client that goes past it again and again is refused. A client sends\n\
                 about one per frame it draws. Range: {} to {}.",
                LINK_PACKETS_PER_SECOND_RANGE.start(),
                LINK_PACKETS_PER_SECOND_RANGE.end()
            );
        /// Bytes per second a connected UDP link may send (`lan.rs`).
        link_bytes_per_second: u32 = DEFAULT_LINK_BYTES_PER_SECOND,
            range(LINK_BYTES_PER_SECOND_RANGE),
            format!(
                "Bytes per second a connected client may send over UDP, on the same terms.\n\
                 Range: {} to {}.",
                LINK_BYTES_PER_SECOND_RANGE.start(),
                LINK_BYTES_PER_SECOND_RANGE.end()
            );
        /// How long a LAN guest's connect token stays valid, in seconds (`lan/tokens.rs`).
        lan_token_lifetime_secs: u32 = DEFAULT_LAN_TOKEN_LIFETIME_SECS,
            range(LAN_TOKEN_LIFETIME_SECS_RANGE),
            format!(
                "Single player only: seconds a guest's invitation (connect token) stays valid\n\
                 once handed out (a token can be replayed meanwhile). Range: {} to {}.",
                LAN_TOKEN_LIFETIME_SECS_RANGE.start(),
                LAN_TOKEN_LIFETIME_SECS_RANGE.end()
            );
        /// Invitation connections per minute from one address (`lan/tokens.rs`).
        lan_connections_per_minute: u32 = DEFAULT_LAN_CONNECTIONS_PER_MINUTE,
            range(LAN_CONNECTIONS_PER_MINUTE_RANGE),
            format!(
                "Single player only: invitation connections per minute from one address,\n\
                 counted before anything is read. Range: {} to {}.",
                LAN_CONNECTIONS_PER_MINUTE_RANGE.start(),
                LAN_CONNECTIONS_PER_MINUTE_RANGE.end()
            );
        /// Invitation requests per minute from one address (`lan/tokens.rs`).
        lan_code_attempts_per_minute: u32 = DEFAULT_LAN_CODE_ATTEMPTS_PER_MINUTE,
            range(LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE),
            format!(
                "Single player only: access code requests per minute from one address.\n\
                 Range: {} to {}.",
                LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE.start(),
                LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE.end()
            );
        /// Wrong access codes per minute from everyone (`lan/tokens.rs`).
        lan_code_failures_per_minute: u32 = DEFAULT_LAN_CODE_FAILURES_PER_MINUTE,
            range(LAN_CODE_FAILURES_PER_MINUTE_RANGE),
            format!(
                "Single player only: wrong access codes per minute from all addresses\n\
                 together; past it every invitation waits for the minute to pass. The\n\
                 default makes guessing the code take weeks. Range: {} to {}.",
                LAN_CODE_FAILURES_PER_MINUTE_RANGE.start(),
                LAN_CODE_FAILURES_PER_MINUTE_RANGE.end()
            );
        /// How long a whole invitation request may take to arrive, in ms (`lan/tokens.rs`).
        lan_request_timeout_ms: u32 = DEFAULT_LAN_REQUEST_TIMEOUT_MS,
            range(LAN_REQUEST_TIMEOUT_MS_RANGE),
            format!(
                "Single player only: milliseconds a whole invitation request may take to\n\
                 arrive, however slowly it is sent. Range: {} to {}.",
                LAN_REQUEST_TIMEOUT_MS_RANGE.start(),
                LAN_REQUEST_TIMEOUT_MS_RANGE.end()
            );
        /// How often a world open to LAN is announced, in ms (`lan/discovery.rs`).
        lan_announce_interval_ms: u32 = DEFAULT_LAN_ANNOUNCE_INTERVAL_MS,
            range(LAN_ANNOUNCE_INTERVAL_MS_RANGE),
            format!(
                "Single player only: milliseconds between two announcements of a world open\n\
                 to LAN on the local network. Range: {} to {}.",
                LAN_ANNOUNCE_INTERVAL_MS_RANGE.start(),
                LAN_ANNOUNCE_INTERVAL_MS_RANGE.end()
            );
        /// How long a join may wait for its player's load, in ms (`joining/join.rs`).
        player_load_timeout_ms: u32 = DEFAULT_PLAYER_LOAD_TIMEOUT_MS,
            range(PLAYER_LOAD_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds a login may wait for its player to be read from the world\n\
                 database (and for its earlier saves to be confirmed). Past it the login is\n\
                 refused, never turned into a new player at the spawn point. Range: {} to {}.",
                PLAYER_LOAD_TIMEOUT_MS_RANGE.start(),
                PLAYER_LOAD_TIMEOUT_MS_RANGE.end()
            );
        /// Players created per hour for identities the world never saw (`joining/join.rs`).
        max_new_players_per_hour: u32 = DEFAULT_MAX_NEW_PLAYERS_PER_HOUR,
            range(MAX_NEW_PLAYERS_PER_HOUR_RANGE),
            format!(
                "New players the world takes per hour, all together: each is kept in its\n\
                 database for good. Past it a login that would create one is refused; the\n\
                 players the world knows always come back. Range: {} to {}.",
                MAX_NEW_PLAYERS_PER_HOUR_RANGE.start(),
                MAX_NEW_PLAYERS_PER_HOUR_RANGE.end()
            );
        /// Of those, how many from one address (`joining/join.rs`).
        max_new_players_per_hour_per_address: u32 = DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
            range(MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE),
            format!(
                "Of those, how many from one address, so that one machine alone does not\n\
                 keep every new player out; the programs of this machine are not counted.\n\
                 Range: {} to {}.",
                MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE.start(),
                MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE.end()
            );
        /// Blocks a returning player found inside blocks may be lifted (`session/placement.rs`).
        player_max_rise_blocks: u32 = DEFAULT_MAX_RISE_BLOCKS, range(MAX_RISE_BLOCKS_RANGE),
            format!(
                "Blocks a returning player may be lifted when blocks were placed where it was\n\
                 saved; past it (or saved outside the world) it goes to the spawn point.\n\
                 Range: {} to {}.",
                MAX_RISE_BLOCKS_RANGE.start(),
                MAX_RISE_BLOCKS_RANGE.end()
            );
        /// Server ticks between two saves of a player that moved (`joining/saves.rs`).
        player_save_interval_ticks: u32 = DEFAULT_SAVE_INTERVAL_TICKS,
            range(SAVE_INTERVAL_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) between two saves of a player that moved; a\n\
                 player is also saved when it leaves and when the server stops. A crash loses\n\
                 at most this much of each player's movement, never consistency.\n\
                 Range: {} to {}.",
                SAVE_INTERVAL_TICKS_RANGE.start(),
                SAVE_INTERVAL_TICKS_RANGE.end()
            );
        /// Slots of a player's inventory that new stacks go into (`inventory.rs`).
        inventory_slots: u32 = DEFAULT_INVENTORY_SLOTS, range(INVENTORY_SLOTS_RANGE),
            format!(
                "Slots of each player's inventory that new items go into. Lowering it keeps the\n\
                 items already past it. Range: {} to {}.",
                INVENTORY_SLOTS_RANGE.start(),
                INVENTORY_SLOTS_RANGE.end()
            );
        /// Data one stack carries for mods (`inventory/data.rs`).
        stack_data_bytes: u32 = DEFAULT_STACK_DATA_BYTES, range(STACK_DATA_BYTES_RANGE),
            format!(
                "Bytes of data one item stack carries for mods, all of them together. A write past\n\
                 it is refused; what is kept already stays. Range: {} to {}.",
                STACK_DATA_BYTES_RANGE.start(),
                STACK_DATA_BYTES_RANGE.end()
            );
        /// Stacks inside the stacks of one inventory or container (`inventory/inside.rs`).
        inner_stacks: u32 = DEFAULT_INNER_STACKS, range(INNER_STACKS_RANGE),
            format!(
                "Stacks that the stacks of one inventory or container may hold inside them, all\n\
                 together. Past it a put is refused; what is held already stays. Range: {} to {}.",
                INNER_STACKS_RANGE.start(),
                INNER_STACKS_RANGE.end()
            );
        /// Data one block keeps for mods (`block_data.rs`).
        block_data_bytes: u32 = DEFAULT_BLOCK_DATA_BYTES, range(BLOCK_DATA_BYTES_RANGE),
            format!(
                "Bytes of data one block keeps for mods, all of them together. A write past it is\n\
                 refused; what is kept already stays. Range: {} to {}.",
                BLOCK_DATA_BYTES_RANGE.start(),
                BLOCK_DATA_BYTES_RANGE.end()
            );
        /// Data the blocks of one chunk keep together (`block_data.rs`).
        chunk_data_bytes: u32 = DEFAULT_CHUNK_DATA_BYTES, range(CHUNK_DATA_BYTES_RANGE),
            format!(
                "Bytes of data the blocks of one chunk (32x32x32) keep for mods together. A write\n\
                 past it is refused; what is kept already stays. Range: {} to {}.",
                CHUNK_DATA_BYTES_RANGE.start(),
                CHUNK_DATA_BYTES_RANGE.end()
            );
        /// Slot actions of a player's bucket (`inventory/requests.rs`).
        slot_action_burst: u32 = DEFAULT_SLOT_ACTION_BURST, range(SLOT_ACTION_BURST_RANGE),
            format!(
                "Inventory actions (move, split, swap...) a player may ask in a burst.\n\
                 Range: {} to {}.",
                SLOT_ACTION_BURST_RANGE.start(),
                SLOT_ACTION_BURST_RANGE.end()
            );
        /// Ticks per slot action given back.
        slot_action_refill_ticks: u32 = DEFAULT_SLOT_ACTION_REFILL_TICKS,
            range(SLOT_ACTION_REFILL_TICKS_RANGE),
            format!(
                "Server ticks (30 per second) per inventory action given back.\n\
                 Range: {} to {}.",
                SLOT_ACTION_REFILL_TICKS_RANGE.start(),
                SLOT_ACTION_REFILL_TICKS_RANGE.end()
            );
        /// Bytes of the lists of a player's screen per tick (`screens/shown.rs`).
        screen_list_bytes_per_player: u32 = DEFAULT_LIST_BYTES_PER_PLAYER,
            range(LIST_BYTES_PER_PLAYER_RANGE),
            format!(
                "Bytes a tick sends one player for the lists its screen shows: past it, the rest\n\
                 comes in the next ticks. Range: {} to {}.",
                LIST_BYTES_PER_PLAYER_RANGE.start(),
                LIST_BYTES_PER_PLAYER_RANGE.end()
            );
        /// The same for all the players together.
        screen_list_bytes_per_tick: u32 = DEFAULT_LIST_BYTES_PER_TICK,
            range(LIST_BYTES_PER_TICK_RANGE),
            format!(
                "The same for all players together, each in turn. Range: {} to {}.",
                LIST_BYTES_PER_TICK_RANGE.start(),
                LIST_BYTES_PER_TICK_RANGE.end()
            );
        /// Changes of the blocks that work alone per tick (`inventory/works.rs`, ADR 0092).
        works_changes_per_tick: u32 = DEFAULT_WORKS_CHANGES_PER_TICK,
            range(WORKS_CHANGES_PER_TICK_RANGE),
            format!(
                "What the blocks that work alone finish or begin per tick, in all: past it, the\n\
                 others wait for the next tick and lose nothing. Range: {} to {}.",
                WORKS_CHANGES_PER_TICK_RANGE.start(),
                WORKS_CHANGES_PER_TICK_RANGE.end()
            );
        /// Stacks that blocks move by themselves per tick (`inventory/movers.rs`, ADR 0095).
        moves_per_tick: u32 = DEFAULT_MOVES_PER_TICK, range(MOVES_PER_TICK_RANGE),
            format!(
                "Moves the blocks that gather and throw items make per tick, in all, and looks\n\
                 that find nothing: past it, the others wait for the next tick. Range: {} to {}.",
                MOVES_PER_TICK_RANGE.start(),
                MOVES_PER_TICK_RANGE.end()
            );
        /// Stacks lying in one chunk at most (`lying.rs`, ADR 0091).
        lying_per_chunk: u32 = DEFAULT_LYING_PER_CHUNK, range(LYING_PER_CHUNK_RANGE),
            format!(
                "Stacks of items that may lie on the ground in one chunk: past it, none can be\n\
                 thrown there. Range: {} to {}.",
                LYING_PER_CHUNK_RANGE.start(),
                LYING_PER_CHUNK_RANGE.end()
            );
        /// Of those of the whole world, how many are moved per tick.
        lying_moved_per_tick: u32 = DEFAULT_LYING_MOVED_PER_TICK,
            range(LYING_MOVED_PER_TICK_RANGE),
            format!(
                "Stacks on the ground moved per tick, in all: past it they move in turn. One that\n\
                 lies still counts for none. Range: {} to {}.",
                LYING_MOVED_PER_TICK_RANGE.start(),
                LYING_MOVED_PER_TICK_RANGE.end()
            );
        /// How far from its player a client is told of them.
        lying_told_radius: u32 = DEFAULT_LYING_TOLD_RADIUS, range(LYING_TOLD_RADIUS_RANGE),
            format!(
                "How far from a player it is told of the stacks on the ground, in chunks of 32\n\
                 blocks. Range: {} to {}.",
                LYING_TOLD_RADIUS_RANGE.start(),
                LYING_TOLD_RADIUS_RANGE.end()
            );
        /// How long one lies before it goes, in seconds.
        lying_lifetime_s: u32 = DEFAULT_LYING_LIFETIME_S, range(LYING_LIFETIME_S_RANGE),
            format!(
                "Seconds a stack lies on the ground before it goes, while its chunk is loaded.\n\
                 0: it never goes by itself. Range: {} to {}.",
                LYING_LIFETIME_S_RANGE.start(),
                LYING_LIFETIME_S_RANGE.end()
            );
        /// How long what a dead player leaves lies before it goes, in seconds.
        death_drop_lifetime_s: u32 = DEFAULT_DEATH_DROP_LIFETIME_S,
            range(LYING_LIFETIME_S_RANGE),
            format!(
                "The same for what a player who dies leaves there, in the worlds where they do.\n\
                 Range: {} to {}.",
                LYING_LIFETIME_S_RANGE.start(),
                LYING_LIFETIME_S_RANGE.end()
            );
        /// How many creatures there are in the world at most (`creatures.rs`, ADR 0096).
        creatures_most: u32 = DEFAULT_CREATURES_MOST, range(CREATURES_MOST_RANGE),
            format!(
                "Creatures there may be in the world: past it, only saved ones still come back. Range: {} to {}.",
                CREATURES_MOST_RANGE.start(),
                CREATURES_MOST_RANGE.end()
            );
        /// How many groups of them a biome's files give its land at most.
        creature_groups_per_100_pieces: u32 = DEFAULT_CREATURE_GROUPS,
            range(CREATURE_GROUPS_RANGE),
            format!(
                "Groups of creatures that come with 100 pieces of land of 64 blocks by 64, at most:\n\
                 where the packs' files for a biome ask for more in all, each gets less, in\n\
                 proportion. Files that name no biome count apart. Land visited already keeps\n\
                 what it was given. Range: {} to {}.",
                CREATURE_GROUPS_RANGE.start(),
                CREATURE_GROUPS_RANGE.end()
            );
        /// Of those, how many are moved per tick.
        creatures_moved_per_tick: u32 = DEFAULT_CREATURES_MOVED_PER_TICK,
            range(CREATURES_MOVED_PER_TICK_RANGE),
            format!(
                "Creatures moved per tick, in all, and creatures that think: past it they do in\n\
                 turn. One that stands still counts for none. Range: {} to {}.",
                CREATURES_MOVED_PER_TICK_RANGE.start(),
                CREATURES_MOVED_PER_TICK_RANGE.end()
            );
        /// How far from its player a client is told of them.
        creatures_told_radius: u32 = DEFAULT_CREATURES_TOLD_RADIUS,
            range(CREATURES_TOLD_RADIUS_RANGE),
            format!(
                "How far from a player it is told of the creatures, in chunks of 32 blocks.\n\
                 Range: {} to {}.",
                CREATURES_TOLD_RADIUS_RANGE.start(),
                CREATURES_TOLD_RADIUS_RANGE.end()
            );
        /// How far from every player they stop.
        creatures_alive_radius: u32 = DEFAULT_CREATURES_ALIVE_RADIUS,
            range(CREATURES_ALIVE_RADIUS_RANGE),
            format!(
                "Farther than this from every player, in chunks, a creature neither thinks nor\n\
                 moves. At least one more than creatures_told_radius, whatever is written.\n\
                 Range: {} to {}.",
                CREATURES_ALIVE_RADIUS_RANGE.start(),
                CREATURES_ALIVE_RADIUS_RANGE.end()
            );
        /// How many searches of a way begin per tick.
        creature_ways_per_tick: u32 = DEFAULT_CREATURE_WAYS_PER_TICK,
            range(CREATURE_WAYS_PER_TICK_RANGE),
            format!(
                "Ways round an obstacle that begin to be looked for per tick, for the creatures\n\
                 that ask for one: past it they wait their turn. Range: {} to {}.",
                CREATURE_WAYS_PER_TICK_RANGE.start(),
                CREATURE_WAYS_PER_TICK_RANGE.end()
            );
        /// How many places one search looks at.
        creature_way_places: u32 = DEFAULT_CREATURE_WAY_PLACES,
            range(CREATURE_WAY_PLACES_RANGE),
            format!(
                "Places a creature may stand on that one search looks at, at most. Past it, it\n\
                 goes as near as it found, and looks again from there. Range: {} to {}.",
                CREATURE_WAY_PLACES_RANGE.start(),
                CREATURE_WAY_PLACES_RANGE.end()
            );
        /// The threads that look for ways.
        creature_way_threads: u32 = DEFAULT_CREATURE_WAY_THREADS,
            range(CREATURE_WAY_THREADS_RANGE),
            format!(
                "Threads that look for the creatures' ways, beside the tick. Range: {} to {}.",
                CREATURE_WAY_THREADS_RANGE.start(),
                CREATURE_WAY_THREADS_RANGE.end()
            );
        /// How often a creature that lives is saved.
        creature_save_interval_ticks: u32 = DEFAULT_CREATURE_SAVE_INTERVAL,
            range(CREATURE_SAVE_INTERVAL_RANGE),
            format!(
                "Ticks (30 a second) between two saves of a creature near a player: what a crash\n\
                 takes back of it. One that goes into another chunk, or that the players leave, is\n\
                 saved at once. Range: {} to {}.",
                CREATURE_SAVE_INTERVAL_RANGE.start(),
                CREATURE_SAVE_INTERVAL_RANGE.end()
            );
        /// Whether creatures strike players (`creatures/blows.rs`).
        creatures_strike_players: bool = true, none,
            "Creatures strike players: those that defend themselves or their young, and those\n\
             that hunt them. Off, they still threaten, and still hunt one another.";
        /// Whether creatures break and open blocks (`edit/frame/creatures.rs`).
        creatures_change_blocks: bool = true, none,
            "Creatures break and open blocks, those whose file says so, outside the protected\n\
             areas and the safe place around the spawn point. Off, no block is theirs to change.";
        /// How long before a death what harmed its player is said of it (`gauges/death.rs`).
        death_lines_s: u32 = DEFAULT_DEATH_LINES_S, range(DEATH_LINES_S_RANGE),
            format!(
                "Seconds before a death that its player is told of: what harmed it, how much and\n\
                 when, the last first, and the protections that ended. 0: what it died of alone.\n\
                 Range: {} to {}.",
                DEATH_LINES_S_RANGE.start(),
                DEATH_LINES_S_RANGE.end()
            );
        /// How far back a blow may put those it strikes (`striking.rs`, ADR 0101).
        strike_rewind_ms: u32 = DEFAULT_STRIKE_REWIND_MS, range(STRIKE_REWIND_MS_RANGE),
            format!(
                "Milliseconds a blow may put the others back, to where its player saw them: a\n\
                 client says how late it sees, no more than this counts. Higher is fairer to who\n\
                 strikes on a slow link, and strikes more often who just got behind a wall.\n\
                 Range: {} to {}.",
                STRIKE_REWIND_MS_RANGE.start(),
                STRIKE_REWIND_MS_RANGE.end()
            );
        /// How many of one player fly at once (`flights.rs`, ADR 0106).
        projectiles_per_player: u32 = DEFAULT_PROJECTILES_PER_PLAYER, range(PROJECTILES_PER_PLAYER_RANGE),
            format!(
                "The most projectiles of one player in the air: one more is not thrown, and nothing is\n\
                 taken from them. 0: nobody throws any. Range: {} to {}.",
                PROJECTILES_PER_PLAYER_RANGE.start(),
                PROJECTILES_PER_PLAYER_RANGE.end()
            );
        /// How many fly at once, all of them moved at each tick (`flights.rs`).
        projectiles_moved_per_tick: u32 = DEFAULT_PROJECTILES_MOVED_PER_TICK,
            range(PROJECTILES_MOVED_PER_TICK_RANGE),
            format!(
                "The most projectiles in the air of the whole world, moved at each tick: one more is\n\
                 not thrown. Range: {} to {}.",
                PROJECTILES_MOVED_PER_TICK_RANGE.start(),
                PROJECTILES_MOVED_PER_TICK_RANGE.end()
            );
        /// How many realms beside the main one are open at once (`realms.rs`, ADR 0109).
        realms_open_most: u32 = DEFAULT_REALMS_OPEN_MOST, range(REALMS_OPEN_MOST_RANGE),
            format!(
                "Realms, the lands beside the main one, open at once at most, those on their way\n\
                 counted. 0: none opens. Range: {} to {}.",
                REALMS_OPEN_MOST_RANGE.start(),
                REALMS_OPEN_MOST_RANGE.end()
            );
        /// How many are on their way at once.
        realms_opening_at_once: u32 = DEFAULT_REALMS_OPENING_AT_ONCE,
            range(REALMS_OPENING_AT_ONCE_RANGE),
            format!(
                "Realms on their way at once: the others wait. Never more than a quarter of\n\
                 generation_threads, one at least: the land players walk in is made there too.\n\
                 Range: {} to {}.",
                REALMS_OPENING_AT_ONCE_RANGE.start(),
                REALMS_OPENING_AT_ONCE_RANGE.end()
            );
        /// The land loaded in them past which no other opens.
        realm_memory_mib: u32 = DEFAULT_REALM_MEMORY_MIB, range(REALM_MEMORY_MIB_RANGE),
            format!(
                "MiB of loaded land in all the realms beside the main one (68 chunks each) past\n\
                 which no other opens. Who is in one is never refused its land.\n\
                 Range: {} to {}.",
                REALM_MEMORY_MIB_RANGE.start(),
                REALM_MEMORY_MIB_RANGE.end()
            );
        /// How long one stays open for nobody.
        realm_idle_secs: u32 = DEFAULT_REALM_IDLE_SECS, range(REALM_IDLE_SECS_RANGE),
            format!(
                "Seconds a realm stays open once nobody is in it nor on their way to it.\n\
                 Range: {} to {}.",
                REALM_IDLE_SECS_RANGE.start(),
                REALM_IDLE_SECS_RANGE.end()
            );
        /// How long scripts and blocks wait before they send a player to another realm again.
        realm_passage_cooldown_ms: u32 = DEFAULT_REALM_PASSAGE_COOLDOWN_MS,
            range(REALM_PASSAGE_COOLDOWN_MS_RANGE),
            format!(
                "Milliseconds before the mods' scripts and blocks may send a player they sent to\n\
                 another realm once more: each passage has the land shown again. Commands and the\n\
                 dead who come back do not wait.\n\
                 Range: {} to {}.",
                REALM_PASSAGE_COOLDOWN_MS_RANGE.start(),
                REALM_PASSAGE_COOLDOWN_MS_RANGE.end()
            );
        /// How many realms are made on demand in an hour (`realms/ending.rs`).
        realms_made_per_hour: u32 = DEFAULT_REALMS_MADE_PER_HOUR, range(REALMS_MADE_PER_HOUR_RANGE),
            format!(
                "Realms the mods' scripts and blocks may have made in an hour, all mods together:\n\
                 each is a land to make, then to take out of the world. One that is there already\n\
                 opens all the same. 0: none is made. Range: {} to {}.",
                REALMS_MADE_PER_HOUR_RANGE.start(),
                REALMS_MADE_PER_HOUR_RANGE.end()
            );
        /// Likewise, by one pack.
        pack_realms_made_per_hour: u32 = DEFAULT_PACK_REALMS_MADE_PER_HOUR,
            range(REALMS_MADE_PER_HOUR_RANGE),
            format!(
                "Likewise, by the realms of one mod. Range: {} to {}.",
                REALMS_MADE_PER_HOUR_RANGE.start(),
                REALMS_MADE_PER_HOUR_RANGE.end()
            );
        /// Likewise, by one player.
        player_realms_made_per_hour: u32 = DEFAULT_PLAYER_REALMS_MADE_PER_HOUR,
            range(REALMS_MADE_PER_HOUR_RANGE),
            format!(
                "Likewise, by one player who goes into blocks that lead there: nobody uses up alone\n\
                 what the others may have made. Range: {} to {}.",
                REALMS_MADE_PER_HOUR_RANGE.start(),
                REALMS_MADE_PER_HOUR_RANGE.end()
            );
        /// Whether what players left in a realm may be destroyed as it ends.
        realm_may_destroy_items: bool = true, none,
            "Whether a realm made on demand may destroy, as it ends, the items players left in it.\n\
             false: one whose file says so (on_end: destroy) never opens.";
        /// What no realm may change of what a player may do (`realms.rs`).
        realm_modes_never: NeverLent = NeverLent::default(), none then check_modes_never,
            "What no realm may change of what a player may do, by the mode or the statuses its file\n\
             gives whoever is there: one that does never opens. [] lets them all. Any of free_blocks,\n\
             free_items, breaks_at_once, drops, harmed, drained, sensed, noclip, builds, interacts,\n\
             picks_up, throws, strikes, catalogue, fly, max_fly_speed, more_reach and glide. Of a\n\
             status: what it allows, hands that reach further (more_reach), and a harm it takes\n\
             away whole (harmed); not what it does by degrees, to gauges or to a body.";
        /// The packs without which no realm opens (`realms.rs`).
        realm_guards: RealmGuards = RealmGuards::default(), none then check_realm_guards,
            "The ids of the packs that guard every realm beside the main one, with those its file\n\
             names: nobody goes to one while a script of such a pack is stopped, or while the pack is\n\
             not in the world or does not say `realms: true`. For the locks and the protections of a\n\
             server. Who is in one stays. [] for none.";
        /// From a stop request to the world closed, in ms (`shutdown::run`'s final save).
        shutdown_save_timeout_ms: u32 = DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS,
            range(SHUTDOWN_SAVE_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds a stop request (Ctrl+C, closing the window) gives the final save:\n\
                 it waits for the world database at most this long minus\n\
                 shutdown_close_reserve_ms (what is not saved by then is replayed from the\n\
                 journal next start). Closing the database afterwards is not bounded (a write\n\
                 locked by another program may wait db_busy_timeout_ms, then\n\
                 db_commit_retry_ms). Windows ends a\n\
                 console process 5 seconds after its console is closed. Range: {} to {}.",
                SHUTDOWN_SAVE_TIMEOUT_MS_RANGE.start(),
                SHUTDOWN_SAVE_TIMEOUT_MS_RANGE.end()
            );
        /// The part of `shutdown_save_timeout_ms` kept for closing the database, in ms.
        shutdown_close_reserve_ms: u32 = DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS,
            range(SHUTDOWN_CLOSE_RESERVE_MS_RANGE) then check_close_reserve_fits,
            format!(
                "Milliseconds of shutdown_save_timeout_ms kept for closing the world database\n\
                 (its last checkpoint) after the final save; shutdown_save_timeout_ms minus\n\
                 this is at least 100. Range: {} to {}.",
                SHUTDOWN_CLOSE_RESERVE_MS_RANGE.start(),
                SHUTDOWN_CLOSE_RESERVE_MS_RANGE.end()
            );
        /// The world database's `synchronous`: `FULL` (every commit flushed to the disk) instead
        /// of `NORMAL` (a power cut may lose the last seconds, never leaving a partial commit).
        db_full_sync: bool = false, none,
            "World database (worlds_dir/world_name/world.sqlite): flush every commit to the\n\
             disk (SQLite synchronous=FULL). Off (NORMAL): a crash of the server loses nothing\n\
             committed, a power cut may lose the last db_checkpoint_interval_secs, never\n\
             leaving the world half saved. On costs one disk flush per commit.";
        db_checkpoint_interval_secs: u32 = DEFAULT_CHECKPOINT_INTERVAL_SECS,
            range(DB_CHECKPOINT_INTERVAL_SECS_RANGE),
            format!(
                "Seconds between two passive checkpoints of the world database's WAL into its\n\
                 file: the most a power cut can lose with db_full_sync off.\n\
                 Range: {} to {}.",
                DB_CHECKPOINT_INTERVAL_SECS_RANGE.start(),
                DB_CHECKPOINT_INTERVAL_SECS_RANGE.end()
            );
        db_busy_timeout_ms: u32 = DEFAULT_BUSY_TIMEOUT_MS, range(DB_BUSY_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds the world database waits for a lock held by another program (a\n\
                 database browser) before a request fails. Range: {} to {}.",
                DB_BUSY_TIMEOUT_MS_RANGE.start(),
                DB_BUSY_TIMEOUT_MS_RANGE.end()
            );
        db_commit_retry_ms: u32 = DEFAULT_COMMIT_RETRY_MS, range(DB_COMMIT_RETRY_MS_RANGE),
            format!(
                "Milliseconds a save the disk or another program refused (a full disk, a lock\n\
                 held past db_busy_timeout_ms) is tried again before the world stops saving for\n\
                 the rest of the run. What players do meanwhile is lost if it never goes through.\n\
                 Range: {} to {}.",
                DB_COMMIT_RETRY_MS_RANGE.start(),
                DB_COMMIT_RETRY_MS_RANGE.end()
            );
        db_journal_size_limit_mib: u32 = DEFAULT_JOURNAL_SIZE_LIMIT_MIB,
            range(DB_JOURNAL_SIZE_LIMIT_MIB_RANGE),
            format!(
                "Size, in MiB, the world database's WAL file is cut back to after a checkpoint.\n\
                 Range: {} to {}.",
                DB_JOURNAL_SIZE_LIMIT_MIB_RANGE.start(),
                DB_JOURNAL_SIZE_LIMIT_MIB_RANGE.end()
            );
        db_read_connections: u32 = DEFAULT_READ_CONNECTIONS, range(DB_READ_CONNECTIONS_RANGE),
            format!(
                "Chunk readers of the world database, each with its own read-only connection\n\
                 (one thread each): 2 suits an SSD, 1 a hard disk. Range: {} to {}.",
                DB_READ_CONNECTIONS_RANGE.start(),
                DB_READ_CONNECTIONS_RANGE.end()
            );
        db_queue_capacity: usize = DEFAULT_QUEUE_CAPACITY,
            range(DB_QUEUE_CAPACITY_RANGE) then check_queue_holds_acquires,
            format!(
                "World database requests waiting for the writer at most; past it a new one is\n\
                 refused (the server never waits for the disk). Chunk and player loads, and the\n\
                 far view's tile builds and row reads, queue in a queue of this size too, so it\n\
                 is at least generation_max_tasks + max_players + 2 x far_max_build_tasks.\n\
                 Range: {} to {}, and at least that sum.",
                DB_QUEUE_CAPACITY_RANGE.start(),
                DB_QUEUE_CAPACITY_RANGE.end()
            );
        db_quick_check: bool = true, none,
            "Check the world database's integrity (PRAGMA quick_check, reads the whole file)\n\
             when the server starts; a damaged file stops the start.";
        removal_batch_kib: u32 = DEFAULT_REMOVAL_BATCH_KIB, range(REMOVAL_BATCH_KIB_RANGE),
            format!(
                "When missing content is removed from a world (after its backup), the KiB of\n\
                 rewritten chunks per transaction: a batch bounds the WAL file and the work a\n\
                 crash loses. Range: {} to {}.",
                REMOVAL_BATCH_KIB_RANGE.start(),
                REMOVAL_BATCH_KIB_RANGE.end()
            );
        log_filter: String = DEFAULT_LOG_FILTER.to_owned(), none then check_log_filter,
            "Log filter, tracing EnvFilter syntax (\"info\", \"info,game_server=debug\").\n\
             What the network library logs about who connects or each late input stays quiet\n\
             unless it is named here (\"info,lightyear_debug::input=error\"); a line it repeats\n\
             for each packet is written a few times a minute.\n\
             RUST_LOG, when set, adds its directives on top (dedicated server only).";
    }
}
