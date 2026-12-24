//! [`ServerConfig`]: every server setting with its default, range and source, merged from
//! `server.ron` ([`ServerConfigLayer`]) and the allowlisted variables, validated once.
//!
//! The settings only the file sets are one table (`server_settings!` below): one row gives a
//! setting's type, default, bounds, field doc and template text, and the macro writes the
//! rest (its fields in both structs, its value from the file, its bound check, its template
//! entry, its start-up log line and its test helpers). The settings an environment variable
//! may set, and the checks across settings (each run right after its row's bound), are
//! written out by hand.

use std::fmt::{self, Display};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use bevy::log::tracing_subscriber::EnvFilter;
use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, EnvLookup, Sourced, Template, check_ceiling,
    check_range, env_override, parse_layer,
};
use game_net::{DEFAULT_SERVER_PORT, InputLimits, MAX_INPUT_MESSAGES_PER_FRAME};
use game_persistence::{
    DEFAULT_BUSY_TIMEOUT_MS, DEFAULT_CHECKPOINT_INTERVAL_SECS, DEFAULT_COMMIT_RETRY_MS,
    DEFAULT_JOURNAL_SIZE_LIMIT_MIB, DEFAULT_QUEUE_CAPACITY, DEFAULT_READ_CONNECTIONS, DbSettings,
    Durability,
};
use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};
use game_worldgen::DEFAULT_COLUMN_CACHE;
use secrecy::ExposeSecret as _;
use serde::Deserialize;

use super::disk::default_content_dir;
use super::key::{NetcodeKey, ReadFile, load_key, read_key_file};
use super::{Exposure, check_exposure, env};
use crate::appearance::{
    AppearanceLimits, DEFAULT_APPEARANCE_COOLDOWN_TICKS, MAX_APPEARANCE_COOLDOWN_TICKS,
};
use crate::commands::{
    AdminList, COMMAND_BURST_RANGE, COMMAND_MAX_BYTES_RANGE, COMMAND_REFILL_TICKS_RANGE,
    COMMAND_SILENCE_AFTER_RANGE, CommandLimits, DEFAULT_COMMAND_BURST, DEFAULT_COMMAND_MAX_BYTES,
    DEFAULT_COMMAND_REFILL_TICKS, DEFAULT_COMMAND_SILENCE_AFTER, MAX_INITIAL_ADMINS,
};
use crate::edit::{
    EDIT_BURST, EDIT_BURST_RANGE, EDIT_REFILL_TICKS, EDIT_REFILL_TICKS_RANGE, EditLimits,
    INTERACT_BURST, INTERACT_REFILL_TICKS, MAX_EDIT_REQUESTS_PER_FRAME,
};
use crate::far::{
    DEFAULT_FAR_BUILD_THREADS, DEFAULT_FAR_BUILDS_PER_TICK, DEFAULT_FAR_EDIT_DELAY_MS,
    DEFAULT_FAR_MAX_BUILD_TASKS, DEFAULT_FAR_TILE_CACHE, DEFAULT_FAR_VIEW_RADIUS,
    DEFAULT_FAR_WINDOW, FAR_BUILD_THREADS_RANGE, FAR_BUILDS_PER_TICK_RANGE,
    FAR_EDIT_DELAY_MS_RANGE, FAR_MAX_BUILD_TASKS_RANGE, FAR_TILE_CACHE_RANGE,
    FAR_VIEW_RADIUS_RANGE, FAR_WINDOW_RANGE, FarLimits, edit_delay_ticks,
};
use crate::lan::{
    DEFAULT_LAN_ANNOUNCE_INTERVAL_MS, DEFAULT_LAN_CODE_ATTEMPTS_PER_MINUTE,
    DEFAULT_LAN_CODE_FAILURES_PER_MINUTE, DEFAULT_LAN_CONNECTIONS_PER_MINUTE,
    DEFAULT_LAN_LINK_TIMEOUT_MS, DEFAULT_LAN_PORT, DEFAULT_LAN_REQUEST_TIMEOUT_MS,
    DEFAULT_LAN_TOKEN_LIFETIME_SECS, DEFAULT_MAX_PENDING_UDP_LINKS,
    DEFAULT_MAX_PENDING_UDP_LINKS_PER_ADDRESS, DEFAULT_PENDING_LINK_PACKETS_PER_SECOND,
    LAN_ANNOUNCE_INTERVAL_MS_RANGE, LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE,
    LAN_CODE_FAILURES_PER_MINUTE_RANGE, LAN_CONNECTIONS_PER_MINUTE_RANGE,
    LAN_LINK_TIMEOUT_MS_RANGE, LAN_PORT_RANGE, LAN_REQUEST_TIMEOUT_MS_RANGE,
    LAN_TOKEN_LIFETIME_SECS_RANGE, LanLimits, MAX_PENDING_UDP_LINKS_PER_ADDRESS_RANGE,
    MAX_PENDING_UDP_LINKS_RANGE, PENDING_LINK_PACKETS_PER_SECOND_RANGE, TokenLimits,
};
use crate::metrics::{
    DEFAULT_METRICS_INTERVAL_MS, DEFAULT_SLOW_TICK_LOG_INTERVAL_MS, DEFAULT_SLOW_TICK_MS,
    METRICS_INTERVAL_MS_RANGE, SLOW_TICK_LOG_INTERVAL_MS_RANGE, SLOW_TICK_MS_RANGE,
    SlowTickSettings,
};
use crate::player_interest::{
    CAP_RECOMPUTES_PER_TICK_RANGE, CROSSINGS_PER_TICK_RANGE, DEFAULT_CAP_RECOMPUTES_PER_TICK,
    DEFAULT_CROSSINGS_PER_TICK, DEFAULT_HYSTERESIS, DEFAULT_MAX_VISIBLE, DEFAULT_RADIUS,
    DEFAULT_SWAP_MARGIN, HYSTERESIS_RANGE, MAX_VISIBLE_RANGE, PlayerInterestLimits, RADIUS_RANGE,
    SWAP_MARGIN_RANGE,
};
use crate::roles::{DEFAULT_MAX_FLY_SPEED, DefaultRoleFlight};
use crate::session::{
    DEFAULT_MAX_RISE_BLOCKS, DEFAULT_PLAYER_LOAD_TIMEOUT_MS, DEFAULT_PRE_GAME_TIMEOUT_MS,
    DEFAULT_PRE_GAME_VIOLATION_LIMIT, DEFAULT_SAVE_INTERVAL_TICKS, JoinLimits,
    MAX_RISE_BLOCKS_RANGE, PLAYER_LOAD_TIMEOUT_MS_RANGE, PRE_GAME_TIMEOUT_MS_RANGE,
    PRE_GAME_VIOLATION_LIMIT_RANGE, SAVE_INTERVAL_TICKS_RANGE, ticks_of_ms,
};
use crate::shutdown::{
    DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS, DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS, MIN_SHUTDOWN_DRAIN_MS,
    SHUTDOWN_CLOSE_RESERVE_MS_RANGE, SHUTDOWN_SAVE_TIMEOUT_MS_RANGE, ShutdownSettings,
};
use crate::streaming::{
    ACK_ABUSE_THRESHOLD_RANGE, DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES,
    DEFAULT_BYTES_PER_TICK, DEFAULT_GROUND_LAYERS, DEFAULT_VIEW_BONUS, DEFAULT_VIEW_COOLDOWN_TICKS,
    DEFAULT_WINDOW, Interest, MAX_BELOW, MAX_BURST_BYTES, MAX_BYTES_PER_TICK, MAX_HALF_HEIGHT,
    MAX_STREAMING_RADIUS, MAX_VIEW_BONUS, MAX_VIEW_COOLDOWN_TICKS, MAX_WINDOW, StreamingLimits,
};
use crate::world::{
    AUTO_GENERATION_THREADS, DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINT_EDITS,
    DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_GENERATION_MAX_TASKS,
    DEFAULT_GENERATION_RESULTS_PER_TICK, DEFAULT_GENERATION_TASKS_PER_TICK,
    DEFAULT_LOAD_RETRY_TICKS, DEFAULT_MAX_JOURNAL_ROWS, DEFAULT_MAX_MODIFIED_CHUNKS,
    DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT, DEFAULT_MAX_UNLOAD_WAITS, DEFAULT_SPAWN_PREGEN_RADIUS,
    DEFAULT_UNLOAD_DELAY_TICKS, DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS, DEFAULT_WORLD_NAME,
    DEFAULT_WORLDS_DIR, MAX_CHECKPOINT_AGE_TICKS, MAX_CHECKPOINT_EDITS, MAX_CHECKPOINTS_PER_TICK,
    MAX_GENERATION_MAX_TASKS, MAX_GENERATION_RESULTS_PER_TICK, MAX_GENERATION_TASKS_PER_TICK,
    MAX_GENERATION_THREADS, MAX_JOURNAL_ROWS_TOTAL, MAX_LOAD_RETRY_TICKS, MAX_MODIFIED_CHUNKS,
    MAX_SPAWN_PREGEN_RADIUS, MAX_UNLOAD_DELAY_TICKS, MAX_UNLOAD_WAITS,
    MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS, MAX_WORLD_NAME_LEN, MIN_JOURNAL_ROWS,
    MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS, WorldLimits, integrated_generation_threads,
    validate_world_name,
};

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

/// One bound of a file-only setting, as written in the table: `floor_and_ceiling` for
/// `ceiling(min, max)` (a code ceiling a setting may lower, never raise), `check_range` for
/// `range(r)`, nothing for `none`.
macro_rules! check_bound {
    ($field:expr, $value:expr, $errors:expr; ceiling($min:expr, $max:expr)) => {
        floor_and_ceiling($field, $value, $min, $max, $errors)
    };
    ($field:expr, $value:expr, $errors:expr; range($range:expr)) => {
        check_range($field, $value, $range, $errors)
    };
    ($field:expr, $value:expr, $errors:expr; none) => {};
}

/// The bounds of a table row for the tests: `Some((min, max, is_ceiling))`, through text
/// because the settings have several integer types.
#[cfg(test)]
macro_rules! bound_of {
    (ceiling($min:expr, $max:expr)) => {
        Some(($min.to_string(), $max.to_string(), true))
    };
    (range($range:expr)) => {{
        let range = $range;
        Some((range.start().to_string(), range.end().to_string(), false))
    }};
    (none) => {
        None
    };
}

/// Writes [`ServerConfigLayer`] and [`ServerConfig`] with the hand-written fields given, the
/// file-only settings of the table appended to the layer and inserted at `@file_settings` in
/// the configuration, and for those settings: `ServerConfig::assemble` (the file's value,
/// else the default), `check_file_settings` (each bound, then the row's `then` check, in
/// table order), `file_settings_template` (in table order) and `file_setting_lines` (the
/// start-up log, in table order).
///
/// A row: `name: Type = default, bound [then check],` then the template's text for it, an
/// expression giving a `&str` or a `String`. `bound` is `ceiling(min, max)`, `range(r)` or
/// `none`; `check` is a method of `ServerConfig` run right after the bound (the checks across
/// settings), so errors come in table order.
macro_rules! server_settings {
    (
        $(#[$layer_attr:meta])*
        $layer_vis:vis struct ServerConfigLayer { $($layer_fields:tt)* }

        $(#[$config_attr:meta])*
        $config_vis:vis struct ServerConfig {
            $( $(#[$before_attr:meta])* $before_vis:vis $before:ident: $before_ty:ty, )*
            @file_settings;
            $( $(#[$after_attr:meta])* $after_vis:vis $after:ident: $after_ty:ty, )*
        }

        file_settings {
            $(
                $(#[doc = $doc:literal])*
                $name:ident: $ty:ty = $default:expr,
                $bound:ident $(($($bound_arg:expr),+))? $(then $check:ident)?,
                $template:expr;
            )*
        }
    ) => {
        $(#[$layer_attr])*
        $layer_vis struct ServerConfigLayer {
            $($layer_fields)*
            $(pub $name: Option<$ty>,)*
        }

        $(#[$config_attr])*
        $config_vis struct ServerConfig {
            $( $(#[$before_attr])* $before_vis $before: $before_ty, )*
            $( $(#[doc = $doc])* pub $name: Sourced<$ty>, )*
            $( $(#[$after_attr])* $after_vis $after: $after_ty, )*
        }

        /// The fields of [`ServerConfig`] outside the file-only table, resolved by `load`.
        struct Resolved {
            $( $before: $before_ty, )*
            $( $after: $after_ty, )*
        }

        impl ServerConfig {
            /// The configuration of `resolved` and, for each file-only setting, the value of
            /// `layer` (read from `file`), else its default.
            fn assemble(file: &ConfigOrigin, layer: ServerConfigLayer, resolved: Resolved) -> Self {
                let Resolved { $($before,)* $($after,)* } = resolved;
                Self {
                    $( $before, )*
                    $( $name: from_file(file, $default, layer.$name), )*
                    $( $after, )*
                }
            }

            /// The bound of each file-only setting, each followed by its checks across
            /// settings, in table order.
            fn check_file_settings(&self, errors: &mut ConfigErrors) {
                $(
                    check_bound!(
                        stringify!($name),
                        &self.$name,
                        errors;
                        $bound $(($($bound_arg),+))?
                    );
                    $( self.$check(errors); )?
                )*
            }

            /// The template entries of the file-only settings, in table order.
            fn file_settings_template(template: Template) -> Template {
                template $( .field(stringify!($name), &$template, &$default) )*
            }

            /// The start-up log lines of the file-only settings, in table order.
            fn file_setting_lines(
                &self,
                line: &mut impl FnMut(&str, &dyn Display) -> fmt::Result,
            ) -> fmt::Result {
                $( line(stringify!($name), &self.$name)?; )*
                Ok(())
            }
        }

        #[cfg(test)]
        impl ServerConfigLayer {
            /// Every file-only setting at its default (what the template writes).
            pub(super) fn file_defaults() -> Self {
                Self {
                    $( $name: Some($default), )*
                    ..Self::default()
                }
            }
        }

        /// The bounds of a bounded file-only setting, from the table (tests).
        #[cfg(test)]
        pub(super) struct SettingBounds {
            pub field: &'static str,
            pub min: i64,
            pub max: i64,
            /// `ceiling(min, max)`: above `max` is "never raise it"; else a plain range.
            pub ceiling: bool,
        }

        /// Every bounded file-only setting, in table order (tests).
        #[cfg(test)]
        pub(super) fn file_setting_bounds() -> Vec<SettingBounds> {
            let mut bounds = Vec::new();
            $(
                let row: Option<(String, String, bool)> =
                    bound_of!($bound $(($($bound_arg),+))?);
                if let Some((min, max, ceiling)) = row {
                    bounds.push(SettingBounds {
                        field: stringify!($name),
                        min: min.parse().expect("an integer bound"),
                        max: max.parse().expect("an integer bound"),
                        ceiling,
                    });
                }
            )*
            bounds
        }
    };
}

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
        pub game_pack: Option<String>,
        /// Deprecated name of `spawn_pregen_radius` (the world was a finite island of this
        /// radius before step S3): read with a warning, `spawn_pregen_radius` wins.
        pub world_radius: Option<i32>,
        pub spawn_pregen_radius: Option<i32>,
        pub content_dir: Option<PathBuf>,
    }

    /// The effective server configuration, each value with its source. `Debug` never shows the
    /// netcode key; `Display` (the start-up log) shows neither the key nor the seed.
    ///
    /// Not a resource: the systems read the narrow resources derived from it ([`EditLimits`],
    /// [`InputLimits`], inserted by `add_server_plugins`), so the key never sits in the ECS world.
    #[derive(Debug)]
    pub struct ServerConfig {
        pub bind_addr: Sourced<SocketAddr>,
        pub allow_lan: Sourced<bool>,
        /// What `bind_addr` reaches, checked against INV-20 on the merged values. Private: set
        /// once by the validated load, never by a caller after it ([`ServerConfig::exposure`]).
        exposure: Exposure,
        pub max_players: Sourced<usize>,
        /// The world to open or create: the folder `worlds_dir/world_name/` (`world::open_world`).
        /// Validated by [`validate_world_name`].
        pub world_name: Sourced<String>,
        /// Folder holding the worlds, relative to the working directory unless absolute. The
        /// `game` binary passes the player's data folder ([`Self::default_worlds_dir`]).
        pub worlds_dir: Sourced<PathBuf>,
        /// Seed of a **new** world. An existing world keeps the seed of its `world.ron`; a seed
        /// set here (file or environment) that differs from it refuses the start
        /// (`world::open_world`), the default does not.
        pub seed: Sourced<u64>,
        /// Whether a **new** world allows cheats (ADR 0031, step D5-5a; file only, default
        /// `false`). An existing world keeps its own (`world.ron`); a value set in the file that
        /// differs refuses the start (`world::open_world`), the default does not.
        pub allow_cheats: Sourced<bool>,
        /// The game pack a **new** world is made with (ADR 0039 amendment; file only, default
        /// empty: the only game pack of the content folder). An existing world keeps its own
        /// (`world.ron`); a value set in the file that differs refuses the start.
        pub game_pack: Sourced<String>,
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
        /// Players at least `admin` whatever their stored role (step D5-5c2, ADR 0031).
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
        /// Queued block updates checked per tick (blocks losing their support, step B1-10b).
        block_updates_per_tick: usize = crate::edit::DEFAULT_BLOCK_UPDATES_PER_TICK,
            ceiling(
                crate::edit::MIN_BLOCK_UPDATES_PER_TICK,
                crate::edit::MAX_BLOCK_UPDATES_PER_TICK
            ),
            format!(
                "Block updates the server checks per tick: after a change, the block above it\n\
                 breaks if it needed the changed one as its support (a block standing on a block\n\
                 that is broken), and its own change queues the next one up. A block that comes\n\
                 down counts as one. The rest waits for the next tick. Range: {} to {} (code\n\
                 ceiling).",
                crate::edit::MIN_BLOCK_UPDATES_PER_TICK,
                crate::edit::MAX_BLOCK_UPDATES_PER_TICK
            );
        /// Owed support checks judged per tick (ADR 0038: the checks a chunk owes when it
        /// loads, after the queued block updates).
        support_catch_up_per_tick: usize = crate::edit::DEFAULT_SUPPORT_CATCH_UP_PER_TICK,
            ceiling(1, crate::edit::MAX_SUPPORT_CATCH_UP_PER_TICK),
            format!(
                "Support checks a chunk owes when it loads (a block whose support went while it\n\
                 was unloaded, or after a stop), judged per tick after the block updates: the\n\
                 rest waits for the next tick. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SUPPORT_CATCH_UP_PER_TICK
            );
        /// The most cells one collapse removes (ADR 0045): a structure losing the ground falls
        /// at once, within the smaller of its own cap and this.
        collapse_max_cells: usize = crate::edit::MAX_COLLAPSE_CELLS,
            ceiling(1, crate::edit::MAX_COLLAPSE_CELLS),
            format!(
                "Cells one collapse may bring down at most: breaking a member of a structure\n\
                 (blocks a pack makes fall together when they lose the ground) removes every\n\
                 part no longer held, in one event, if it is no larger than this and the\n\
                 structure's own cap; a larger one only loses the broken block. Range: 1 to {}\n\
                 (code ceiling).",
                crate::edit::MAX_COLLAPSE_CELLS
            );
        /// Fluid cells having their turn per tick (ADR 0047).
        fluid_updates_per_tick: usize = crate::edit::DEFAULT_FLUID_UPDATES_PER_TICK,
            ceiling(1, crate::edit::MAX_FLUID_UPDATES_PER_TICK),
            format!(
                "Fluid cells that may flow per tick, in all: a flood past it goes on in the next\n\
                 ticks, slower. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_FLUID_UPDATES_PER_TICK
            );
        /// Of those, in one chunk.
        fluid_updates_per_chunk_per_tick: usize =
            crate::edit::DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::edit::MAX_FLUID_UPDATES_PER_TICK),
            format!(
                "Fluid cells that may flow per tick in one chunk, so that a flood leaves turns\n\
                 to the rest of the world. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_FLUID_UPDATES_PER_TICK
            );
        /// Chunk borders whose fluids meet per tick, after a chunk loads.
        fluid_borders_per_tick: usize = crate::edit::DEFAULT_FLUID_BORDERS_PER_TICK,
            ceiling(1, crate::edit::MAX_FLUID_BORDERS_PER_TICK),
            format!(
                "Borders between loaded chunks looked at per tick, once each after a chunk\n\
                 loads, for fluid that goes on flowing across them. A border full of fluid\n\
                 counts for several and takes several ticks. Range: 1 to {} (code\n\
                 ceiling).",
                crate::edit::MAX_FLUID_BORDERS_PER_TICK
            );
        /// Scheduled block changes made or judged per tick (ADR 0052).
        scheduled_changes_per_tick: usize = crate::edit::DEFAULT_SCHEDULED_CHANGES_PER_TICK,
            ceiling(1, crate::edit::MAX_SCHEDULED_CHANGES_PER_TICK),
            format!(
                "Changes blocks owe by themselves (a press that goes back after a while) made per\n\
                 tick, in all: past it they come in the next ticks. Range: 1 to {} (code\n\
                 ceiling).",
                crate::edit::MAX_SCHEDULED_CHANGES_PER_TICK
            );
        /// Of those, in one chunk.
        scheduled_changes_per_chunk_per_tick: usize =
            crate::edit::DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::edit::MAX_SCHEDULED_CHANGES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SCHEDULED_CHANGES_PER_TICK
            );
        /// Scheduled changes one chunk may hold.
        max_scheduled_per_chunk: usize = crate::edit::DEFAULT_MAX_SCHEDULED_PER_CHUNK,
            ceiling(1, crate::edit::MAX_SCHEDULED_PER_CHUNK),
            format!(
                "Such changes one chunk may have pending: past it an edit that would add one is\n\
                 refused, so no block stays pressed for good. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SCHEDULED_PER_CHUNK
            );
        /// Ticks before such a change that could not be made is tried again.
        revert_retry_ticks: u32 = crate::edit::DEFAULT_REVERT_RETRY_TICKS,
            ceiling(1, crate::edit::MAX_REVERT_RETRY_TICKS),
            format!(
                "Server ticks (30 per second) before a block a player keeps from going back (they\n\
                 stand where it would close) tries again. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_REVERT_RETRY_TICKS
            );
        /// Blocks one fall brings down (ADR 0045, `falls`).
        fall_max_column_cells: usize = crate::edit::DEFAULT_FALL_MAX_COLUMN_CELLS,
            ceiling(1, crate::edit::MAX_FALL_COLUMN_CELLS),
            format!(
                "Blocks of a column that come down together when nothing is left under it, from\n\
                 the lowest: those above follow in a fall of their own. Range: 1 to {} (code\n\
                 ceiling).",
                crate::edit::MAX_FALL_COLUMN_CELLS
            );
        /// Cells one fall goes down.
        fall_max_distance: u16 = crate::edit::DEFAULT_FALL_MAX_DISTANCE,
            ceiling(1, crate::edit::MAX_FALL_DISTANCE),
            format!(
                "Cells such a fall goes down at once: a deeper one goes on at the next tick. A\n\
                 block whose pack says how far it may fall follows its pack. Range: 1 to {}\n\
                 (code ceiling).",
                crate::edit::MAX_FALL_DISTANCE
            );
        /// Ticks before a fall a player is in the way of is tried again.
        fall_retry_ticks: u32 = crate::edit::DEFAULT_FALL_RETRY_TICKS,
            ceiling(1, crate::edit::MAX_FALL_RETRY_TICKS),
            format!(
                "Server ticks (30 per second) before a block that would come down on a player\n\
                 tries again. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_FALL_RETRY_TICKS
            );
        /// Ticks before a push (ADR 0057, `pushes`) a player is in the way of is tried again.
        push_retry_ticks: u32 = crate::edit::DEFAULT_PUSH_RETRY_TICKS,
            ceiling(1, crate::edit::MAX_PUSH_RETRY_TICKS),
            format!(
                "Server ticks (30 per second) before a block that would push others onto a player\n\
                 tries again. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_PUSH_RETRY_TICKS
            );
        /// Events judged per tick for the blocks that answer them (ADR 0058, `responds`).
        responses_per_tick: usize = crate::edit::DEFAULT_RESPONSES_PER_TICK,
            ceiling(1, crate::edit::MAX_RESPONSES_PER_TICK),
            format!(
                "Things that happen to blocks (a press, a change beside them, a step) judged per\n\
                 tick, in all, for those whose pack says what they answer: past it they come in\n\
                 the next ticks. One that changes several cells counts as so many.\n\
                 Range: 1 to {} (code ceiling).",
                crate::edit::MAX_RESPONSES_PER_TICK
            );
        /// Of those, in one chunk.
        responses_per_chunk_per_tick: usize = crate::edit::DEFAULT_RESPONSES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::edit::MAX_RESPONSES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::edit::MAX_RESPONSES_PER_TICK
            );
        /// How many answers may follow from one another.
        max_response_chain: u16 = crate::edit::DEFAULT_MAX_RESPONSE_CHAIN,
            ceiling(1, crate::edit::MAX_RESPONSE_CHAIN),
            format!(
                "How many answers of blocks may follow from one another, a tick apart, before they\n\
                 stop: blocks that would answer each other without end. Range: 1 to {} (code\n\
                 ceiling).",
                crate::edit::MAX_RESPONSE_CHAIN
            );
        /// Changes made per tick by the blocks that change as time passes (ADR 0053, `timed`).
        timed_changes_per_tick: usize = crate::edit::DEFAULT_TIMED_CHANGES_PER_TICK,
            ceiling(1, crate::edit::MAX_TIMED_CHANGES_PER_TICK),
            format!(
                "Changes made per tick, in all, by the blocks that change by themselves as time\n\
                 passes, in the chunks some player holds: past it they come in the next ticks,\n\
                 and each is then where its time says all the same. Range: 1 to {} (code\n\
                 ceiling).",
                crate::edit::MAX_TIMED_CHANGES_PER_TICK
            );
        /// Of those, in one chunk.
        timed_changes_per_chunk_per_tick: usize =
            crate::edit::DEFAULT_TIMED_CHANGES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::edit::MAX_TIMED_CHANGES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::edit::MAX_TIMED_CHANGES_PER_TICK
            );
        /// How many of them have their speed judged again per tick.
        timed_checks_per_tick: usize = crate::edit::DEFAULT_TIMED_CHECKS_PER_TICK,
            ceiling(1, crate::edit::MAX_TIMED_CHECKS_PER_TICK),
            format!(
                "How many of those blocks are looked at per tick for what stops them or changes\n\
                 their speed, once something changed around them or their chunk came. One that\n\
                 looks far counts for more. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_TIMED_CHECKS_PER_TICK
            );
        /// How many such blocks one chunk may hold.
        timed_records_per_chunk: usize = crate::edit::DEFAULT_TIMED_RECORDS_PER_CHUNK,
            ceiling(1, crate::edit::MAX_TIMED_RECORDS_PER_CHUNK),
            format!(
                "How many of those blocks one chunk may hold: each is a row of the world\n\
                 database. A player cannot place one past it; one that comes otherwise stays as\n\
                 it is. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_TIMED_RECORDS_PER_CHUNK
            );
        /// The most the time a chunk spends unloaded counts for them.
        timed_max_unloaded_ticks: u32 = crate::edit::DEFAULT_TIMED_MAX_UNLOADED_TICKS,
            ceiling(0, crate::edit::MAX_TIMED_MAX_UNLOADED_TICKS),
            format!(
                "Server ticks (30 per second) the time a chunk spends unloaded counts for, at\n\
                 most, for those blocks when it comes back: the time of the running server, not\n\
                 the time it is stopped. 0: they wait for a player. Range: 0 to {} (code\n\
                 ceiling, a year).",
                crate::edit::MAX_TIMED_MAX_UNLOADED_TICKS
            );
        /// Cells taken per tick by the blocks that spread (ADR 0060, `spreads`).
        spread_changes_per_tick: usize = crate::edit::DEFAULT_SPREAD_CHANGES_PER_TICK,
            ceiling(1, crate::edit::MAX_SPREAD_CHANGES_PER_TICK),
            format!(
                "Cells taken per tick, in all, by the blocks that spread onto those around them, in\n\
                 the chunks some player holds: past it they come in the next ticks. One whose\n\
                 tests look far counts for more. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SPREAD_CHANGES_PER_TICK
            );
        /// Of those, in one chunk.
        spread_changes_per_chunk_per_tick: usize =
            crate::edit::DEFAULT_SPREAD_CHANGES_PER_CHUNK_PER_TICK,
            ceiling(1, crate::edit::MAX_SPREAD_CHANGES_PER_TICK),
            format!(
                "Of those, in one chunk, so that one place leaves turns to the others.\n\
                 Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SPREAD_CHANGES_PER_TICK
            );
        /// How many cells are looked at per tick for a block that would take them.
        spread_checks_per_tick: usize = crate::edit::DEFAULT_SPREAD_CHECKS_PER_TICK,
            ceiling(1, crate::edit::MAX_SPREAD_CHECKS_PER_TICK),
            format!(
                "How many cells are looked at per tick for a block beside them that would take\n\
                 them, once something changed around them or their chunk came. One that looks far\n\
                 counts for more. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SPREAD_CHECKS_PER_TICK
            );
        /// How many cells of one chunk may wait to be taken.
        max_spreads_per_chunk: usize = crate::edit::DEFAULT_MAX_SPREADS_PER_CHUNK,
            ceiling(1, crate::edit::MAX_SPREADS_PER_CHUNK),
            format!(
                "How many cells of one chunk may wait to be taken by the blocks around them, in\n\
                 memory. One past it stays as it is until something changes near it or its chunk\n\
                 loads again. Range: 1 to {} (code ceiling).",
                crate::edit::MAX_SPREADS_PER_CHUNK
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
        /// The default role (`player`) holds `mossholm.fly` (ADR 0026, step D5-5d: flight is a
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
        /// The default role's fly speed quota (ADR 0026 amendment, step D5-5d), inherited by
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
        /// (`session/pre_game.rs`, step N8-4).
        pre_game_timeout_ms: u32 = DEFAULT_PRE_GAME_TIMEOUT_MS,
            range(PRE_GAME_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds a connected client may take to check the server's content and\n\
                 answer that it is ready; past it the client is refused. Range: {} to {}.",
                PRE_GAME_TIMEOUT_MS_RANGE.start(),
                PRE_GAME_TIMEOUT_MS_RANGE.end()
            );
        /// A client is refused at this many out-of-turn pre-game messages (`pre_game.rs`).
        pre_game_violation_limit: u32 = DEFAULT_PRE_GAME_VIOLATION_LIMIT,
            range(PRE_GAME_VIOLATION_LIMIT_RANGE),
            format!(
                "A client is refused at its Nth out-of-turn handshake message (an honest\n\
                 client sends none; 4 tolerates 3). Range: {} to {}.",
                PRE_GAME_VIOLATION_LIMIT_RANGE.start(),
                PRE_GAME_VIOLATION_LIMIT_RANGE.end()
            );
        /// Guests an integrated server makes room for besides its host (the `game` binary,
        /// ADR 0018 amendment of 2026-12-12); the dedicated server ignores it.
        max_lan_guests: u32 = DEFAULT_MAX_LAN_GUESTS,
            range(MAX_LAN_GUESTS_RANGE),
            format!(
                "Single player only: how many guests the world can take besides its host once
                 opened to the local network (fixed when the world starts). Range: {} to {}.",
                MAX_LAN_GUESTS_RANGE.start(),
                MAX_LAN_GUESTS_RANGE.end()
            );
        /// The UDP port LAN opens on (`lan.rs`, step LAN-1); 0 lets the OS pick.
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
        /// How long a join may wait for its player's load, in ms (`session/join.rs`).
        player_load_timeout_ms: u32 = DEFAULT_PLAYER_LOAD_TIMEOUT_MS,
            range(PLAYER_LOAD_TIMEOUT_MS_RANGE),
            format!(
                "Milliseconds a login may wait for its player to be read from the world\n\
                 database (and for its earlier saves to be confirmed). Past it the login is\n\
                 refused, never turned into a new player at the spawn point. Range: {} to {}.",
                PLAYER_LOAD_TIMEOUT_MS_RANGE.start(),
                PLAYER_LOAD_TIMEOUT_MS_RANGE.end()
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
        /// Server ticks between two saves of a player that moved (`session/saves.rs`).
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

/// Where [`ServerConfig::load`] reads from.
pub(crate) struct Sources<'a> {
    /// `(path, contents)` of the configuration file, if any.
    pub file: Option<(&'a str, &'a str)>,
    pub env: EnvLookup<'a>,
    /// Reads the file named by `VOXEL_NETCODE_KEY_FILE`.
    pub read_secret_file: ReadFile<'a>,
}

/// A loaded configuration and the warnings to log once logging is up (deprecated names,
/// template written).
#[derive(Debug)]
pub struct LoadedConfig {
    pub config: ServerConfig,
    pub warnings: Vec<String>,
}

/// `VOXEL_ALLOW_LAN`: `1` or `0`, anything else is an error (never a silent "no").
struct Flag(bool);

impl FromStr for Flag {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "1" => Ok(Self(true)),
            "0" => Ok(Self(false)),
            _ => Err("expected 1 or 0"),
        }
    }
}

/// The single player's streaming window, byte budget per tick and burst (see
/// [`ServerConfig::integrated_streaming_limits`]): code defaults of the integrated server,
/// overridden by an explicit `server.ron` value like every setting (INV-22).
pub const INTEGRATED_WINDOW: usize = 128;
pub const INTEGRATED_BYTES_PER_TICK: usize = 1024 * 1024;
pub const INTEGRATED_BURST_BYTES: usize = 8 * 1024 * 1024;
// The integrated defaults stay within the ceilings every streaming value is clamped to.
const _: () = assert!(INTEGRATED_WINDOW <= MAX_WINDOW);
const _: () = assert!(INTEGRATED_BYTES_PER_TICK <= MAX_BYTES_PER_TICK);
const _: () = assert!(INTEGRATED_BURST_BYTES <= MAX_BURST_BYTES);

impl ServerConfig {
    /// Merges `sources` (default < file < environment) and validates the result, reporting
    /// every error at once. Pure apart from `read_secret_file` and the search of the default
    /// content folder.
    pub(crate) fn load(sources: &Sources<'_>) -> Result<LoadedConfig, ConfigErrors> {
        let mut errors = ConfigErrors::default();
        let mut warnings = Vec::new();
        let lookup = sources.env;
        let (mut layer, file) = match sources.file {
            None => (ServerConfigLayer::default(), ConfigOrigin::Default),
            Some((path, text)) => {
                let layer = parse_layer(text, path).unwrap_or_else(|e| {
                    errors.push(e);
                    ServerConfigLayer::default()
                });
                (layer, ConfigOrigin::file(path))
            }
        };

        let version = from_file(&file, CONFIG_VERSION, layer.version);
        check_range(
            "version",
            &version,
            CONFIG_VERSION..=CONFIG_VERSION,
            &mut errors,
        );

        // The deprecated name first: the new one wins when both are set.
        let old_addr = env_override(lookup, "bind_addr", env::SERVER_ADDR, &mut errors);
        let new_addr = env_override(lookup, "bind_addr", env::BIND_ADDR, &mut errors);
        if lookup(env::SERVER_ADDR).is_some() {
            warnings.push(format!(
                "{} is deprecated: use {}{}",
                env::SERVER_ADDR,
                env::BIND_ADDR,
                if new_addr.is_some() {
                    " (both are set: the old one is ignored)"
                } else {
                    ""
                }
            ));
        }
        let bind_addr = Sourced::resolve(
            DEFAULT_BIND_ADDR,
            [file.attach(layer.bind_addr), old_addr, new_addr],
        );
        let allow_lan = Sourced::resolve(
            false,
            [
                file.attach(layer.allow_lan),
                env_override::<Flag>(lookup, "allow_lan", env::ALLOW_LAN, &mut errors)
                    .map(|flag| Sourced::new(flag.value.0, flag.origin)),
            ],
        );
        // `take`: the layer goes whole to `assemble` below, with its file-only settings.
        let world_name = Sourced::resolve(
            DEFAULT_WORLD_NAME.to_owned(),
            [
                file.attach(layer.world_name.take()),
                env_override(lookup, "world_name", env::WORLD, &mut errors),
            ],
        );
        let worlds_dir = Sourced::resolve(
            PathBuf::from(DEFAULT_WORLDS_DIR),
            [
                file.attach(layer.worlds_dir.take()),
                env_override(lookup, "worlds_dir", env::WORLDS_DIR, &mut errors),
            ],
        );
        let seed = Sourced::resolve(
            DEFAULT_SEED,
            [
                file.attach(layer.seed),
                env_override(lookup, "seed", env::SEED, &mut errors),
            ],
        );
        // Deprecated names first, each source's new name wins over its old one.
        let old_radius_env = env_override(
            lookup,
            "spawn_pregen_radius",
            env::WORLD_RADIUS,
            &mut errors,
        );
        let new_radius_env = env_override(
            lookup,
            "spawn_pregen_radius",
            env::SPAWN_PREGEN_RADIUS,
            &mut errors,
        );
        let renamed = "the world is generated on demand: it now only sizes the spawn area \
                       generated at startup";
        if layer.world_radius.is_some() {
            warnings.push(format!(
                "{file}: world_radius is deprecated, use spawn_pregen_radius ({renamed}){}",
                if layer.spawn_pregen_radius.is_some() {
                    "; both are set: world_radius is ignored"
                } else {
                    ""
                }
            ));
        }
        if lookup(env::WORLD_RADIUS).is_some() {
            warnings.push(format!(
                "{} is deprecated, use {} ({renamed}){}",
                env::WORLD_RADIUS,
                env::SPAWN_PREGEN_RADIUS,
                if new_radius_env.is_some() {
                    "; both are set: the old one is ignored"
                } else {
                    ""
                }
            ));
        }
        let spawn_pregen_radius = Sourced::resolve(
            DEFAULT_SPAWN_PREGEN_RADIUS,
            [
                file.attach(layer.world_radius),
                file.attach(layer.spawn_pregen_radius),
                old_radius_env,
                new_radius_env,
            ],
        );
        let content_dir = Sourced::resolve(
            default_content_dir(),
            [
                file.attach(layer.content_dir.take()),
                env_override(lookup, "content_dir", env::CONTENT_DIR, &mut errors),
            ],
        );
        let resolved = Resolved {
            exposure: Exposure::Loopback,
            max_players: from_file(&file, DEFAULT_MAX_PLAYERS, layer.max_players),
            netcode_key: load_key(lookup, sources.read_secret_file, &mut errors),
            bind_addr,
            allow_lan,
            world_name,
            worlds_dir,
            seed,
            allow_cheats: Sourced::resolve(false, [file.attach(layer.allow_cheats)]),
            game_pack: Sourced::resolve(String::new(), [file.attach(layer.game_pack.take())]),
            spawn_pregen_radius,
            pregen_from_world_radius: layer.world_radius.is_some()
                && layer.spawn_pregen_radius.is_none(),
            content_dir,
        };
        let mut config = Self::assemble(&file, layer, resolved);
        // Unset, the quota follows a lowered global cap: lowering one cap is enough.
        if config.max_modified_chunks_per_client.origin == ConfigOrigin::Default {
            config.max_modified_chunks_per_client.value = config
                .max_modified_chunks_per_client
                .value
                .min(config.max_modified_chunks.value);
        }
        config.validate(errors).map(|exposure| LoadedConfig {
            config: Self { exposure, ..config },
            warnings,
        })
    }

    /// Every check on the merged values, adding to the errors of the sources; the exposure
    /// if nothing failed.
    fn validate(&self, mut errors: ConfigErrors) -> Result<Exposure, ConfigErrors> {
        // Named after the source's key: an old file's `world_radius: 12` must be findable.
        let deprecated = match &self.spawn_pregen_radius.origin {
            ConfigOrigin::Env { name } => *name == env::WORLD_RADIUS,
            ConfigOrigin::File { .. } => self.pregen_from_world_radius,
            _ => false,
        };
        floor_and_ceiling(
            if deprecated {
                "world_radius (deprecated name of spawn_pregen_radius)"
            } else {
                "spawn_pregen_radius"
            },
            &self.spawn_pregen_radius,
            0,
            MAX_SPAWN_PREGEN_RADIUS,
            &mut errors,
        );
        floor_and_ceiling(
            "max_players",
            &self.max_players,
            1,
            MAX_PLAYERS,
            &mut errors,
        );
        if let Err(message) = validate_world_name(&self.world_name.value) {
            errors.push(ConfigError {
                field: "world_name".to_owned(),
                origin: self.world_name.origin.clone(),
                message,
            });
        }
        if !self.game_pack.value.is_empty()
            && !game_content::is_valid_pack_id(&self.game_pack.value)
        {
            errors.push(ConfigError {
                field: "game_pack".to_owned(),
                origin: self.game_pack.origin.clone(),
                message: "a pack id: `[a-z0-9_]+`, or empty for the only game pack".to_owned(),
            });
        }
        if self.worlds_dir.value.as_os_str().is_empty() {
            errors.push(ConfigError {
                field: "worlds_dir".to_owned(),
                origin: self.worlds_dir.origin.clone(),
                message: "must not be empty (\".\" is the working directory)".to_owned(),
            });
        }
        self.check_file_settings(&mut errors);
        // INV-20 on the merged values: whichever source set them.
        let exposure = check_exposure(self.bind_addr.value.ip(), self.allow_lan.value)
            .unwrap_or_else(|e| {
                errors.push(ConfigError {
                    field: "bind_addr".to_owned(),
                    origin: self.bind_addr.origin.clone(),
                    message: e.to_string(),
                });
                Exposure::Loopback
            });
        errors.into_result(exposure)
    }

    /// `then` check of `streaming_burst_bytes`. The burst caps the budget: below the per-tick
    /// refill, it would silently lower it.
    fn check_burst_covers_refill(&self, errors: &mut ConfigErrors) {
        if self.streaming_burst_bytes.value < self.streaming_bytes_per_tick.value {
            errors.push(ConfigError {
                field: "streaming_burst_bytes".to_owned(),
                origin: self.streaming_burst_bytes.origin.clone(),
                message: format!(
                    "{} is below streaming_bytes_per_tick ({}): it must be at least that",
                    self.streaming_burst_bytes.value, self.streaming_bytes_per_tick.value
                ),
            });
        }
    }

    /// The drawn radius of `streaming_radius` (`R - 2`, at least 1): what bounds the player
    /// interest radius (ADR 0032).
    fn drawn_radius(&self) -> u32 {
        u32::try_from(self.streaming_radius.value.saturating_sub(2))
            .unwrap_or(0)
            .max(1)
    }

    /// `then` check of `entity_interest_radius` (ADR 0032): the radius stays within the terrain
    /// its observers draw along the axes. A radius set past it is refused; the default one is
    /// lowered to it (`interest_limits`), so lowering `streaming_radius` alone still works.
    /// The bound is approximate on purpose: interest is a square of columns and the drawn
    /// terrain a disc, so in the corners and in the hysteresis band a player may stay
    /// visible up to about `(R + h + 1) * sqrt(2)` chunks, past the drawn edge (the fog,
    /// opaque at `(streaming_radius - 2) * 32` blocks, hides it there).
    fn check_interest_within_drawn(&self, errors: &mut ConfigErrors) {
        let drawn = self.drawn_radius();
        if self.entity_interest_radius.origin != ConfigOrigin::Default
            && self.entity_interest_radius.value > drawn
        {
            errors.push(ConfigError {
                field: "entity_interest_radius".to_owned(),
                origin: self.entity_interest_radius.origin.clone(),
                message: format!(
                    "{} is above the drawn radius ({drawn}, streaming_radius - 2): players \
                     would be shown standing beyond the terrain their observers draw",
                    self.entity_interest_radius.value
                ),
            });
        }
    }

    /// `then` check of `max_modified_chunks_per_client`. A quota above the global cap would
    /// never apply: say so rather than clamp.
    fn check_quota_within_cap(&self, errors: &mut ConfigErrors) {
        if self.max_modified_chunks_per_client.value > self.max_modified_chunks.value {
            errors.push(ConfigError {
                field: "max_modified_chunks_per_client".to_owned(),
                origin: self.max_modified_chunks_per_client.origin.clone(),
                message: format!(
                    "{} is above max_modified_chunks ({}): it must be at most that",
                    self.max_modified_chunks_per_client.value, self.max_modified_chunks.value
                ),
            });
        }
    }

    /// `then` check of `shutdown_close_reserve_ms`: the reserve leaves the stopping frames and
    /// the drain at least `MIN_SHUTDOWN_DRAIN_MS` of the timeout.
    fn check_close_reserve_fits(&self, errors: &mut ConfigErrors) {
        if self.shutdown_save_timeout_ms.value
            < self
                .shutdown_close_reserve_ms
                .value
                .saturating_add(MIN_SHUTDOWN_DRAIN_MS)
        {
            errors.push(ConfigError {
                field: "shutdown_close_reserve_ms".to_owned(),
                origin: self.shutdown_close_reserve_ms.origin.clone(),
                message: format!(
                    "must leave at least {MIN_SHUTDOWN_DRAIN_MS} ms of shutdown_save_timeout_ms \
                     ({}) for stopping and saving",
                    self.shutdown_save_timeout_ms.value
                ),
            });
        }
    }

    /// `then` check of `db_queue_capacity`. The load queue has this capacity too: every
    /// acquire in flight must find room in it, or its load waits for one
    /// (`reports/Chunk existence index.md`, settings table), and so must every join's player
    /// load (step S4c-5c, review of S4c-3): with the chunk acquires alone filling it, a join
    /// would find it full tick after tick until its timeout.
    fn check_queue_holds_acquires(&self, errors: &mut ConfigErrors) {
        // The far view's builds and stored row reads queue loads too (ADR 0046), each at most
        // `far_max_build_tasks` in flight.
        let far = self.far_max_build_tasks.value.saturating_mul(2);
        let needed = self
            .generation_max_tasks
            .value
            .saturating_add(self.max_players.value)
            .saturating_add(far);
        if self.db_queue_capacity.value < needed {
            errors.push(ConfigError {
                field: "db_queue_capacity".to_owned(),
                origin: self.db_queue_capacity.origin.clone(),
                message: format!(
                    "must be at least generation_max_tasks + max_players + 2 x \
                     far_max_build_tasks ({} + {} + {far}): each chunk acquire in flight, \
                     each joining player, each far view build and stored row read may queue a \
                     load",
                    self.generation_max_tasks.value, self.max_players.value
                ),
            });
        }
    }

    /// `admins`: at most [`MAX_INITIAL_ADMINS`], each a player number (not 0), once.
    fn check_admins(&self, errors: &mut ConfigErrors) {
        let admins = &self.admins.value.0;
        let mut message = None;
        if admins.len() > MAX_INITIAL_ADMINS {
            message = Some(format!("at most {MAX_INITIAL_ADMINS} players"));
        } else if admins.contains(&0) {
            message = Some("0 is no player number".to_owned());
        } else {
            let mut seen = std::collections::BTreeSet::new();
            if let Some(twice) = admins.iter().find(|player| !seen.insert(**player)) {
                message = Some(format!("player {twice} is listed twice"));
            }
        }
        if let Some(message) = message {
            errors.push(ConfigError {
                field: "admins".to_owned(),
                origin: self.admins.origin.clone(),
                message,
            });
        }
    }

    /// The players `admins` lists (step D5-5c2), for [`ServerRights::initial_admins`]
    /// (`add_server_plugins` sets it).
    ///
    /// [`ServerRights::initial_admins`]: crate::commands::ServerRights::initial_admins
    pub fn initial_admins(&self) -> std::collections::BTreeSet<game_protocol::PlayerId> {
        self.admins
            .value
            .0
            .iter()
            .filter_map(|&player| game_protocol::PlayerId::new(player))
            .collect()
    }

    /// `then` check of `log_filter`: a filter `tracing` can read.
    fn check_log_filter(&self, errors: &mut ConfigErrors) {
        if let Err(e) = EnvFilter::builder().parse(&self.log_filter.value) {
            errors.push(ConfigError {
                field: "log_filter".to_owned(),
                origin: self.log_filter.origin.clone(),
                message: format!("invalid tracing filter: {e}"),
            });
        }
    }

    /// The defaults with the environment only (no file): tests and the integrated server
    /// without `VOXEL_SERVER_CONFIG`.
    pub fn from_env(lookup: EnvLookup<'_>) -> Result<LoadedConfig, ConfigErrors> {
        Self::load(&Sources {
            file: None,
            env: lookup,
            read_secret_file: &read_key_file,
        })
    }

    /// The game pack this configuration asks for, if any (`game_pack`, ADR 0039 amendment).
    #[must_use]
    pub fn requested_game_pack(&self) -> Option<&str> {
        Some(self.game_pack.value.as_str()).filter(|id| !id.is_empty())
    }

    /// The world the game's menu chose (step M0-6): replaces `world_name` whatever set it;
    /// the name is checked when the world opens (`validate_world_name`). Its seed is the
    /// world's own: a seed set by `VOXEL_SEED` or a file is dropped, or it would refuse every
    /// world made with another seed (a chosen world is opened, never created).
    pub fn choose_world(&mut self, name: String) {
        self.world_name = Sourced::new(name, ConfigOrigin::Default);
        self.seed = Sourced::new(DEFAULT_SEED, ConfigOrigin::Default);
        // Its cheats and its game are its own too (chosen when it was created).
        self.allow_cheats = Sourced::new(false, ConfigOrigin::Default);
        self.game_pack = Sourced::new(String::new(), ConfigOrigin::Default);
    }

    /// The integrated server's worlds folder, from its caller (the `game` binary: the
    /// player's data folder). It only replaces the **code default**: a `worlds_dir` set by
    /// `server.ron` or `VOXEL_WORLDS_DIR` still wins (ADR 0020 precedence).
    pub fn default_worlds_dir(&mut self, dir: PathBuf) {
        if self.worlds_dir.origin == ConfigOrigin::Default {
            self.worlds_dir.value = dir;
        }
    }

    /// The streaming cylinder (validated by `load`, so never the fallback).
    pub fn interest(&self) -> Interest {
        Interest::new(
            self.streaming_radius.value,
            self.streaming_half_height.value,
        )
        .unwrap_or_default()
    }

    /// Player interest (ADR 0032), validated by `load`; the radius at most the drawn radius.
    pub fn interest_limits(&self) -> PlayerInterestLimits {
        PlayerInterestLimits {
            radius: self.entity_interest_radius.value.min(self.drawn_radius()),
            hysteresis: self.entity_interest_hysteresis.value,
            crossings_per_tick: self.interest_crossings_per_tick.value,
            max_visible: self.interest_max_visible.value,
            swap_margin: self.interest_swap_margin.value,
            cap_recomputes_per_tick: self.interest_cap_recomputes_per_tick.value,
        }
    }

    /// The streaming cylinder and window (validated by `load`). A client's view distance
    /// request is capped by `streaming_radius`, which is also the radius of a client that
    /// never asked (ADR 0014, amendment of 2026-12-10).
    pub fn streaming_limits(&self) -> StreamingLimits {
        StreamingLimits {
            interest: self.interest(),
            window: self.streaming_window.value,
            bytes_per_tick: self.streaming_bytes_per_tick.value,
            burst_bytes: self.streaming_burst_bytes.value,
            ack_abuse_threshold: self.streaming_ack_abuse_threshold.value,
            max_view_radius: None,
            view_cooldown_ticks: self.view_distance_cooldown_ticks.value,
            view_bonus: self.streaming_view_bonus.value,
            ground_layers: self.streaming_ground_layers.value,
        }
    }

    /// The integrated server's streaming limits (ADR 0018; ADR 0014, amendment of
    /// 2026-12-10): [`Self::streaming_limits`], except the cap of the view distance request.
    /// Like Minecraft's single player, the player's own setting is not held back by the
    /// default `streaming_radius`: the cap is the code ceiling [`MAX_STREAMING_RADIUS`],
    /// unless `streaming_radius` was set explicitly (any origin but the code default: the
    /// file named by `VOXEL_SERVER_CONFIG`), which then caps it as on a dedicated server.
    /// `streaming_radius` stays the radius before the client's first request.
    ///
    /// The flow-control limits that protect a real network (`streaming_window`,
    /// `streaming_bytes_per_tick`, `streaming_burst_bytes`) likewise get the single player's
    /// own defaults ([`INTEGRATED_WINDOW`], [`INTEGRATED_BYTES_PER_TICK`],
    /// [`INTEGRATED_BURST_BYTES`]) unless set explicitly: the link is an in-memory channel,
    /// and the network default (about 480 chunks a second) could not keep up with a radius of
    /// 32 (measured 2026-12-10: 60 s to fill 28,900 chunks). Not the code ceilings: at
    /// 2 MiB a tick the server thread saturated (in-process round trip from 20 to over 100 ms)
    /// and the client's frames suffered while filling.
    pub fn integrated_streaming_limits(&self) -> StreamingLimits {
        fn ceiling<T: Copy>(value: &Sourced<T>, max: T) -> T {
            match value.origin {
                ConfigOrigin::Default => max,
                _ => value.value,
            }
        }
        StreamingLimits {
            max_view_radius: Some(ceiling(&self.streaming_radius, MAX_STREAMING_RADIUS)),
            window: ceiling(&self.streaming_window, INTEGRATED_WINDOW),
            bytes_per_tick: ceiling(&self.streaming_bytes_per_tick, INTEGRATED_BYTES_PER_TICK),
            burst_bytes: ceiling(&self.streaming_burst_bytes, INTEGRATED_BURST_BYTES),
            ..self.streaming_limits()
        }
    }

    /// The far view's settings (ADR 0046, validated by `load`): `far_view_radius` is the cap
    /// of a client's `SetFarView` on a dedicated server.
    pub fn far_limits(&self) -> FarLimits {
        FarLimits {
            max_radius: self.far_view_radius.value,
            window: self.far_window.value,
            cache_tiles: self.far_tile_cache.value,
            builds_per_tick: self.far_builds_per_tick.value,
            max_build_tasks: self.far_max_build_tasks.value,
            build_threads: self.far_build_threads.value,
            edit_delay_ticks: edit_delay_ticks(self.far_edit_delay_ms.value),
        }
    }

    /// The integrated server's far view settings: [`Self::far_limits`], except the cap of a
    /// far view request, the protocol's largest (`FAR_VIEW_MAX`, 4 km) unless
    /// `far_view_radius` was set explicitly, as [`Self::integrated_streaming_limits`] does for
    /// the view distance (the owner's defaults, ADR 0046).
    pub fn integrated_far_limits(&self) -> FarLimits {
        let max_radius = match self.far_view_radius.origin {
            ConfigOrigin::Default => *FAR_VIEW_RADIUS_RANGE.end(),
            _ => self.far_view_radius.value,
        };
        FarLimits {
            max_radius,
            ..self.far_limits()
        }
    }

    /// The integrated server's bounds: [`Self::world_limits`], with fewer automatic generation
    /// threads (the client shares the machine).
    pub fn integrated_world_limits(&self) -> WorldLimits {
        let mut limits = self.world_limits();
        if limits.generation_threads == AUTO_GENERATION_THREADS {
            limits.generation_threads =
                integrated_generation_threads(bevy::tasks::available_parallelism());
        }
        limits
    }

    /// The bounds of on-demand generation and unloading (validated by `load`).
    pub fn world_limits(&self) -> WorldLimits {
        WorldLimits {
            generation_tasks_per_tick: self.generation_tasks_per_tick.value,
            generation_max_tasks: self.generation_max_tasks.value,
            generation_results_per_tick: self.generation_results_per_tick.value,
            generation_threads: self.generation_threads.value,
            unload_delay_ticks: self.chunk_unload_delay_ticks.value,
            load_retry_ticks: self.chunk_load_retry_ticks.value,
            checkpoint_edits: self.chunk_checkpoint_edits.value,
            checkpoints_per_tick: self.chunk_checkpoints_per_tick.value,
            checkpoint_age_ticks: self.chunk_checkpoint_age_ticks.value,
            max_journal_rows: self.max_journal_rows.value,
            max_unload_waits: self.max_unload_waits.value,
            world_clock_save_interval_ticks: self.world_clock_save_interval_ticks.value,
            block_updates_per_tick: self.block_updates_per_tick.value,
            support_catch_up_per_tick: self.support_catch_up_per_tick.value,
            collapse_max_cells: self.collapse_max_cells.value,
            flow: crate::edit::FlowBudget {
                updates: self.fluid_updates_per_tick.value,
                per_chunk: self.fluid_updates_per_chunk_per_tick.value,
                borders: self.fluid_borders_per_tick.value,
            },
            schedule: crate::edit::ScheduleLimits {
                per_tick: self.scheduled_changes_per_tick.value,
                per_chunk: self.scheduled_changes_per_chunk_per_tick.value,
                max_per_chunk: self.max_scheduled_per_chunk.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            falls: crate::edit::FallLimits {
                column: self.fall_max_column_cells.value,
                distance: self.fall_max_distance.value,
                retry_ticks: self.fall_retry_ticks.value,
            },
            push_retry_ticks: self.push_retry_ticks.value,
            responses: crate::edit::ResponseLimits {
                per_tick: self.responses_per_tick.value,
                per_chunk: self.responses_per_chunk_per_tick.value,
                max_chain: self.max_response_chain.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            timed: crate::edit::TimedLimits {
                per_tick: self.timed_changes_per_tick.value,
                per_chunk: self.timed_changes_per_chunk_per_tick.value,
                checks: self.timed_checks_per_tick.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            spreads: crate::edit::SpreadLimits {
                per_tick: self.spread_changes_per_tick.value,
                per_chunk: self.spread_changes_per_chunk_per_tick.value,
                checks: self.spread_checks_per_tick.value,
                max_per_chunk: self.max_spreads_per_chunk.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            max_modified_chunks: self.max_modified_chunks.value,
            max_modified_chunks_per_client: self.max_modified_chunks_per_client.value,
        }
    }

    /// The command limits (`commands`, ADR 0031).
    pub fn command_limits(&self) -> CommandLimits {
        CommandLimits {
            max_bytes: self.command_max_bytes.value as usize,
            burst: self.command_burst.value,
            refill_ticks: self.command_refill_ticks.value,
            silence_after: self.command_silence_after.value,
        }
    }

    pub fn appearance_limits(&self) -> AppearanceLimits {
        AppearanceLimits {
            cooldown_ticks: self.appearance_cooldown_ticks.value,
        }
    }

    pub fn edit_limits(&self) -> EditLimits {
        EditLimits {
            burst: self.edit_burst.value,
            refill_ticks: self.edit_refill_ticks.value,
            interact_burst: self.interact_burst.value,
            interact_refill_ticks: self.interact_refill_ticks.value,
            max_requests_per_frame: self.max_edit_requests_per_frame.value,
        }
    }

    pub fn input_limits(&self) -> InputLimits {
        InputLimits {
            max_messages_per_frame: self.max_input_messages_per_frame.value,
        }
    }

    /// The integrated server's netcode capacity: its host and `max_lan_guests` guests, never
    /// more than `max_players` (which sizes the load queue, `check_queue_holds_acquires`).
    pub fn integrated_max_clients(&self) -> usize {
        usize::try_from(self.max_lan_guests.value)
            .unwrap_or(usize::MAX)
            .saturating_add(1)
            .min(self.max_players.value)
    }

    /// The default role's flight (step D5-5d): `mossholm.fly` if `allow_flight`, and the
    /// `max_fly_speed` quota (`startup::insert_default_role_flight`).
    pub fn default_role_flight(&self) -> DefaultRoleFlight {
        DefaultRoleFlight {
            fly: self.allow_flight.value,
            max_fly_speed: self.max_fly_speed.value,
        }
    }

    /// The UDP guards' limits (`lan.rs`).
    pub fn lan_limits(&self) -> LanLimits {
        LanLimits {
            link_timeout: Duration::from_millis(u64::from(self.lan_link_timeout_ms.value)),
            max_pending_links: self.max_pending_udp_links.value,
            max_pending_links_per_address: self.max_pending_udp_links_per_address.value,
            pending_packets_per_second: self.pending_link_packets_per_second.value,
        }
    }

    /// How often a world open to LAN is announced (`lan/discovery.rs`).
    pub fn lan_announce_interval(&self) -> Duration {
        Duration::from_millis(u64::from(self.lan_announce_interval_ms.value))
    }

    /// The LAN token service's limits (`lan/tokens.rs`).
    pub fn token_limits(&self) -> TokenLimits {
        TokenLimits {
            token_lifetime: Duration::from_secs(u64::from(self.lan_token_lifetime_secs.value)),
            connections_per_source: self.lan_connections_per_minute.value,
            attempts_per_source: self.lan_code_attempts_per_minute.value,
            failures_overall: self.lan_code_failures_per_minute.value,
            request_timeout: Duration::from_millis(u64::from(self.lan_request_timeout_ms.value)),
        }
    }

    /// The port LAN opens on (validated by `load`: at most 65,535).
    pub fn lan_port(&self) -> u16 {
        u16::try_from(self.lan_port.value).unwrap_or(0)
    }

    /// How long a join may wait for its player's load (validated by `load`).
    pub fn join_limits(&self) -> JoinLimits {
        JoinLimits {
            max_rise_blocks: self.player_max_rise_blocks.value,
            save_interval_ticks: self.player_save_interval_ticks.value,
            pre_game_timeout_ticks: ticks_of_ms(self.pre_game_timeout_ms.value),
            pre_game_violation_limit: self.pre_game_violation_limit.value,
            ..JoinLimits::from_timeout_ms(self.player_load_timeout_ms.value)
        }
    }

    /// The slow-tick log's threshold and rate limit (validated by `load`).
    pub fn slow_tick_settings(&self) -> SlowTickSettings {
        SlowTickSettings {
            threshold: Duration::from_millis(u64::from(self.slow_tick_ms.value)),
            log_interval: Duration::from_millis(u64::from(self.slow_tick_log_interval_ms.value)),
        }
    }

    /// The metrics file to write, if `metrics_file` is set (relative to the working
    /// directory, like `worlds_dir`).
    pub fn metrics_file_path(&self) -> Option<PathBuf> {
        let path = self.metrics_file.value.trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Server ticks between two rows of the metrics file, at least one.
    pub fn metrics_interval_ticks(&self) -> u32 {
        ticks_of_ms(self.metrics_interval_ms.value).max(1)
    }

    /// How long the final save may take (validated by `load`: reserve < timeout).
    pub fn shutdown_settings(&self) -> ShutdownSettings {
        ShutdownSettings {
            save_timeout: Duration::from_millis(u64::from(self.shutdown_save_timeout_ms.value)),
            close_reserve: Duration::from_millis(u64::from(self.shutdown_close_reserve_ms.value)),
        }
    }

    /// How the world database is opened and served (validated by `load`).
    pub fn database_settings(&self) -> DbSettings {
        DbSettings {
            durability: if self.db_full_sync.value {
                Durability::Full
            } else {
                Durability::Normal
            },
            checkpoint_interval: Duration::from_secs(u64::from(
                self.db_checkpoint_interval_secs.value,
            )),
            busy_timeout: Duration::from_millis(u64::from(self.db_busy_timeout_ms.value)),
            commit_retry: Duration::from_millis(u64::from(self.db_commit_retry_ms.value)),
            journal_size_limit: u64::from(self.db_journal_size_limit_mib.value) * 1024 * 1024,
            read_connections: self.db_read_connections.value,
            queue_capacity: self.db_queue_capacity.value,
            quick_check: self.db_quick_check.value,
        }
    }

    /// Bytes of rewritten chunks per transaction of a content removal (ADR 0037).
    pub fn removal_batch_bytes(&self) -> usize {
        usize::try_from(self.removal_batch_kib.value)
            .unwrap_or(usize::MAX)
            .saturating_mul(1024)
    }

    /// What `bind_addr` reaches (INV-20), as checked by the validated load.
    pub fn exposure(&self) -> Exposure {
        self.exposure
    }

    /// The key bytes, for netcode only.
    pub fn netcode_key(&self) -> [u8; 32] {
        *self.netcode_key.value.expose_secret()
    }

    /// Whether the key is the public development key (`game_net::DEV_PRIVATE_KEY`), compared
    /// in place: no copy of the key leaves the secret.
    pub fn is_dev_key(&self) -> bool {
        self.netcode_key.value.expose_secret() == &game_net::DEV_PRIVATE_KEY
    }

    /// Whether anybody who reaches this server may join as any of its players: it listens
    /// beyond this machine with the public development key, and a development identity is a
    /// number in a token signed with that key (`session::identity`). Such an identity then gives
    /// no right: `admins` is refused ([`load_dedicated`](super::load_dedicated)), and what the
    /// world stored counts for nothing
    /// ([`ServerRights::forgeable_identities`](crate::commands::ServerRights)).
    pub fn identities_are_forgeable(&self) -> bool {
        self.exposure != Exposure::Loopback && self.is_dev_key()
    }

    /// The commented default `server.ron`, which parses back to the defaults.
    /// `seed` and `allow_cheats` are described in the header but not written: a written one is
    /// a request every existing world must match, so a world created with `VOXEL_SEED` would no longer open
    /// once the variable is gone.
    pub fn template() -> Result<String, ConfigErrors> {
        let template = Template::new(&format!(
            "Server configuration (ADR 0020). Every value below is the code default.\n\
             Precedence: code default < this file < environment variable. Restart to apply.\n\
             Overrides: VOXEL_BIND_ADDR, VOXEL_ALLOW_LAN (1 or 0), VOXEL_WORLD, VOXEL_WORLDS_DIR,\n\
             VOXEL_SEED, VOXEL_SPAWN_PREGEN_RADIUS, VOXEL_CONTENT_DIR; this file's path:\n\
             VOXEL_SERVER_CONFIG.\n\
             Optional: content_dir: \"path/to/content\" (default: the content/ folder beside the\n\
             executable, else the one of the repository this server was built from).\n\
             Optional: seed: 123 (default: {DEFAULT_SEED}), the seed of a NEW world only,\n\
             used when world_name does not exist yet. An existing world keeps its own: a seed\n\
             set here or by VOXEL_SEED that differs refuses the start (never a silent new\n\
             world); the default never does. Choose a new world_name to use another seed.\n\
             Optional: allow_cheats: true (default: false), whether a NEW world allows cheats\n\
             (flying, teleporting, noclip...) for everyone; chosen once, like the seed, and\n\
             a value set here that differs from an existing world's refuses the start.\n\
             Optional: game_pack: \"id\" (default: the only game pack of content_dir), the\n\
             game a NEW world is made with; an existing world keeps its own, and a value set\n\
             here that differs from it refuses the start.\n\
             The netcode key is never written here: VOXEL_NETCODE_KEY (64 hex digits) or\n\
             VOXEL_NETCODE_KEY_FILE (a file holding them).",
        ))
        .field("version", "Format version of this file.", &CONFIG_VERSION)
        .field(
            "bind_addr",
            "UDP address to listen on. Loopback, or a private LAN address with allow_lan.\n\
             0.0.0.0, :: and public addresses are always refused before the X1 gate (INV-20).",
            &DEFAULT_BIND_ADDR,
        )
        .field(
            "allow_lan",
            "Allow a private LAN bind address (development only: lightyear 0.31.0 lets a\n\
             connected client exhaust memory, never forward the port).",
            &false,
        )
        .field(
            "max_players",
            &format!("Simultaneous connections. Range: 1 to {MAX_PLAYERS} (code ceiling)."),
            &DEFAULT_MAX_PLAYERS,
        )
        .field(
            "world_name",
            &format!(
                "The world to open, created on first start: the folder worlds_dir/world_name/\n\
                 (its world.ron, written once, holds the seed and the world generator settings\n\
                 it was created with). 1 to {MAX_WORLD_NAME_LEN} of a-z, 0-9, _ and -, starting with a\n\
                 letter or a digit, not a Windows device name (con, nul, com1...)."
            ),
            &DEFAULT_WORLD_NAME,
        )
        .field(
            "worlds_dir",
            "Folder holding the worlds, relative to the working directory unless absolute.",
            &PathBuf::from(DEFAULT_WORLDS_DIR),
        )
        .field(
            "spawn_pregen_radius",
            &format!(
                "Radius, in chunks, of the area around the spawn generated at startup and\n\
                 kept loaded (the rest of the world is generated on demand around the players).\n\
                 Range: 0 to {MAX_SPAWN_PREGEN_RADIUS} (code ceiling)."
            ),
            &DEFAULT_SPAWN_PREGEN_RADIUS,
        );
        Self::file_settings_template(template).finish()
    }
}

/// A field only the file can set (no environment variable): the file's value, else `default`.
fn from_file<T>(file: &ConfigOrigin, default: T, value: Option<T>) -> Sourced<T> {
    Sourced::resolve(default, [file.attach(value)])
}

/// `min <= value <= ceiling`; above the ceiling, the "never raise it" error.
fn floor_and_ceiling<T: PartialOrd + Display + Copy>(
    field: &str,
    value: &Sourced<T>,
    min: T,
    ceiling: T,
    errors: &mut ConfigErrors,
) {
    if value.value < min {
        check_range(field, value, min..=ceiling, errors);
    } else {
        check_ceiling(field, value, ceiling, errors);
    }
}

/// The start-up log: one `name = value (origin)` line per setting. The seed is left out (it
/// reveals the whole world: `debug` level only) and the key shows only its origin.
impl Display for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        let mut line = |name: &str, value: &dyn Display| -> fmt::Result {
            if !first {
                f.write_str("\n")?;
            }
            first = false;
            write!(f, "  {name} = {value}")
        };
        line("bind_addr", &self.bind_addr)?;
        line("allow_lan", &self.allow_lan)?;
        line("max_players", &self.max_players)?;
        line("world_name", &self.world_name)?;
        line("allow_cheats", &self.allow_cheats)?;
        line("game_pack", &self.game_pack)?;
        line(
            "worlds_dir",
            &format_args!(
                "{} ({})",
                self.worlds_dir.value.display(),
                self.worlds_dir.origin
            ),
        )?;
        line("spawn_pregen_radius", &self.spawn_pregen_radius)?;
        self.file_setting_lines(&mut line)?;
        line(
            "content_dir",
            &format_args!(
                "{} ({})",
                self.content_dir.value.display(),
                self.content_dir.origin
            ),
        )?;
        line(
            "netcode_key",
            &format_args!("[REDACTED] ({})", self.netcode_key.origin),
        )
    }
}
