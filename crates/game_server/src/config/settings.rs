//! [`ServerConfig`]: every server setting with its default, range and source, merged from
//! `server.ron` ([`ServerConfigLayer`]) and the allowlisted variables, validated once.

use std::fmt::{self, Display};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use bevy::log::tracing_subscriber::EnvFilter;
use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, EnvLookup, Sourced, Template, check_ceiling,
    check_range, env_override, parse_layer,
};
use game_net::{DEFAULT_SERVER_PORT, InputLimits, MAX_INPUT_MESSAGES_PER_FRAME};
use game_persistence::{
    DEFAULT_BUSY_TIMEOUT_MS, DEFAULT_CHECKPOINT_INTERVAL_SECS, DEFAULT_JOURNAL_SIZE_LIMIT_MIB,
    DEFAULT_QUEUE_CAPACITY, DEFAULT_READ_CONNECTIONS, DbSettings, Durability,
};
use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};
use game_worldgen::DEFAULT_COLUMN_CACHE;
use secrecy::ExposeSecret as _;
use serde::Deserialize;

use super::key::{NetcodeKey, ReadFile, load_key};
use super::{Exposure, check_exposure, env};
use crate::edit::{EDIT_BURST, EDIT_REFILL_TICKS, EditLimits, MAX_EDIT_REQUESTS_PER_FRAME};
use crate::metrics::{
    DEFAULT_SLOW_TICK_LOG_INTERVAL_MS, DEFAULT_SLOW_TICK_MS, SLOW_TICK_LOG_INTERVAL_MS_RANGE,
    SLOW_TICK_MS_RANGE, SlowTickSettings,
};
use crate::session::{DEFAULT_MAX_FLY_SPEED, FlightPolicy};
use crate::shutdown::{
    DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS, DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS, MIN_SHUTDOWN_DRAIN_MS,
    SHUTDOWN_CLOSE_RESERVE_MS_RANGE, SHUTDOWN_SAVE_TIMEOUT_MS_RANGE, ShutdownSettings,
};
use crate::streaming::{
    DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES, DEFAULT_BYTES_PER_TICK, DEFAULT_VIEW_BONUS,
    DEFAULT_VIEW_COOLDOWN_TICKS, DEFAULT_WINDOW, Interest, MAX_BURST_BYTES, MAX_BYTES_PER_TICK,
    MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS, MAX_VIEW_BONUS, MAX_VIEW_COOLDOWN_TICKS, MAX_WINDOW,
    StreamingLimits,
};
use crate::world::{
    AUTO_GENERATION_THREADS, DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINT_EDITS,
    DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_GENERATION_MAX_TASKS,
    DEFAULT_GENERATION_RESULTS_PER_TICK, DEFAULT_GENERATION_TASKS_PER_TICK,
    DEFAULT_LOAD_RETRY_TICKS, DEFAULT_MAX_JOURNAL_ROWS, DEFAULT_MAX_MODIFIED_CHUNKS,
    DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT, DEFAULT_MAX_UNLOAD_WAITS, DEFAULT_SPAWN_PREGEN_RADIUS,
    DEFAULT_UNLOAD_DELAY_TICKS, DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR, MAX_CHECKPOINT_AGE_TICKS,
    MAX_CHECKPOINT_EDITS, MAX_CHECKPOINTS_PER_TICK, MAX_GENERATION_MAX_TASKS,
    MAX_GENERATION_RESULTS_PER_TICK, MAX_GENERATION_TASKS_PER_TICK, MAX_GENERATION_THREADS,
    MAX_JOURNAL_ROWS_TOTAL, MAX_LOAD_RETRY_TICKS, MAX_MODIFIED_CHUNKS, MAX_SPAWN_PREGEN_RADIUS,
    MAX_UNLOAD_DELAY_TICKS, MAX_UNLOAD_WAITS, MAX_WORLD_NAME_LEN, MIN_JOURNAL_ROWS, WorldLimits,
    validate_world_name,
};

/// Version of the `server.ron` format. A file with another version is refused (migrations
/// come with the first change of format, ADR 0020).
pub const CONFIG_VERSION: u32 = 1;
/// Default bind address: this machine only.
pub const DEFAULT_BIND_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_SERVER_PORT);
/// Default seed of new worlds: any constant works, this one is just recognisable.
pub const DEFAULT_SEED: u64 = 0x564F_584D_0000_0001;
/// Code ceiling (and default) of simultaneous connections, to measure with bots: each one
/// holds a chunk stream (bounded by the interest cylinder and the in-flight window).
pub const MAX_PLAYERS: usize = 16;
/// Default log filter (`tracing` `EnvFilter` syntax).
const DEFAULT_LOG_FILTER: &str = "info";
/// Proposed bounds, to measure with bots (ADR 0020 open points).
const EDIT_BURST_RANGE: std::ops::RangeInclusive<u32> = 1..=1_000;
const EDIT_REFILL_TICKS_RANGE: std::ops::RangeInclusive<u32> = 1..=3_000;
/// About 512 KiB to 2 GiB of cached chunk columns (32 KiB each).
const COLUMN_CACHE_RANGE: std::ops::RangeInclusive<usize> = 16..=65_536;
/// An honest client has no excess ack: any threshold works, a huge one disables throttling.
const ACK_ABUSE_THRESHOLD_RANGE: std::ops::RangeInclusive<u32> = 1..=65_536;
/// World database (ADR 0006 amendment of 2026-12-10). Up to an hour between checkpoints (the
/// power-cut window under `NORMAL`), a minute of busy wait, 4 GiB of WAL kept.
const DB_CHECKPOINT_INTERVAL_SECS_RANGE: std::ops::RangeInclusive<u32> = 1..=3_600;
const DB_BUSY_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 0..=60_000;
const DB_JOURNAL_SIZE_LIMIT_MIB_RANGE: std::ops::RangeInclusive<u32> = 1..=4_096;
/// Each read connection is a SQLite worker thread.
const DB_READ_CONNECTIONS_RANGE: std::ops::RangeInclusive<u32> = 1..=8;
/// Requests queued for the writer: below 16 a busy tick would refuse writes for nothing.
const DB_QUEUE_CAPACITY_RANGE: std::ops::RangeInclusive<usize> = 16..=65_536;

/// One `server.ron` file: every field optional (missing = lower source or default), unknown
/// keys refused with their position. No key for the netcode key: a secret never goes in it.
#[derive(Default, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfigLayer {
    pub version: Option<u32>,
    pub bind_addr: Option<SocketAddr>,
    pub allow_lan: Option<bool>,
    pub max_players: Option<usize>,
    pub world_name: Option<String>,
    pub worlds_dir: Option<PathBuf>,
    pub seed: Option<u64>,
    /// Deprecated name of `spawn_pregen_radius` (the world was a finite island of this
    /// radius before step S3): read with a warning, `spawn_pregen_radius` wins.
    pub world_radius: Option<i32>,
    pub spawn_pregen_radius: Option<i32>,
    pub content_dir: Option<PathBuf>,
    pub streaming_radius: Option<i32>,
    pub streaming_half_height: Option<i32>,
    pub streaming_window: Option<usize>,
    pub streaming_bytes_per_tick: Option<usize>,
    pub streaming_burst_bytes: Option<usize>,
    pub streaming_ack_abuse_threshold: Option<u32>,
    pub view_distance_cooldown_ticks: Option<u32>,
    pub streaming_view_bonus: Option<u8>,
    pub max_input_messages_per_frame: Option<usize>,
    pub edit_burst: Option<u32>,
    pub edit_refill_ticks: Option<u32>,
    pub max_edit_requests_per_frame: Option<usize>,
    pub worldgen_column_cache: Option<usize>,
    pub generation_tasks_per_tick: Option<usize>,
    pub generation_max_tasks: Option<usize>,
    pub generation_results_per_tick: Option<usize>,
    pub generation_threads: Option<usize>,
    pub chunk_unload_delay_ticks: Option<u32>,
    pub chunk_load_retry_ticks: Option<u32>,
    pub chunk_checkpoint_edits: Option<usize>,
    pub chunk_checkpoints_per_tick: Option<usize>,
    pub chunk_checkpoint_age_ticks: Option<u32>,
    pub max_journal_rows: Option<usize>,
    pub max_unload_waits: Option<usize>,
    pub max_modified_chunks: Option<usize>,
    pub max_modified_chunks_per_client: Option<usize>,
    pub allow_flight: Option<bool>,
    pub max_fly_speed: Option<i8>,
    pub slow_tick_ms: Option<u32>,
    pub slow_tick_log_interval_ms: Option<u32>,
    pub shutdown_save_timeout_ms: Option<u32>,
    pub shutdown_close_reserve_ms: Option<u32>,
    pub db_full_sync: Option<bool>,
    pub db_checkpoint_interval_secs: Option<u32>,
    pub db_busy_timeout_ms: Option<u32>,
    pub db_journal_size_limit_mib: Option<u32>,
    pub db_read_connections: Option<u32>,
    pub db_queue_capacity: Option<usize>,
    pub db_quick_check: Option<bool>,
    pub log_filter: Option<String>,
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
    /// Radius, in chunks, of the spawn area loaded or generated at startup
    /// (`world::spawn_area`).
    pub spawn_pregen_radius: Sourced<i32>,
    /// Whether the file's value of `spawn_pregen_radius` came from its deprecated key
    /// `world_radius` (for error messages).
    pregen_from_world_radius: bool,
    pub content_dir: Sourced<PathBuf>,
    pub streaming_radius: Sourced<i32>,
    pub streaming_half_height: Sourced<i32>,
    pub streaming_window: Sourced<usize>,
    pub streaming_bytes_per_tick: Sourced<usize>,
    pub streaming_burst_bytes: Sourced<usize>,
    pub streaming_ack_abuse_threshold: Sourced<u32>,
    /// Server ticks between two view distance changes applied to one client (ADR 0014,
    /// amendment of 2026-12-09).
    pub view_distance_cooldown_ticks: Sourced<u32>,
    /// How strongly the send order favours the chunks ahead of each player, in percent
    /// (stage 6 of `research_notes/Rendering performance/view_distance_scaling.md`).
    pub streaming_view_bonus: Sourced<u8>,
    pub max_input_messages_per_frame: Sourced<usize>,
    pub edit_burst: Sourced<u32>,
    pub edit_refill_ticks: Sourced<u32>,
    pub max_edit_requests_per_frame: Sourced<usize>,
    pub worldgen_column_cache: Sourced<usize>,
    pub generation_tasks_per_tick: Sourced<usize>,
    pub generation_max_tasks: Sourced<usize>,
    pub generation_results_per_tick: Sourced<usize>,
    /// Threads of the generation pool; 0 (the default) sizes it from the machine
    /// (`world::auto_generation_threads`).
    pub generation_threads: Sourced<usize>,
    pub chunk_unload_delay_ticks: Sourced<u32>,
    /// Ticks before a chunk whose load failed for a passing reason is tried again.
    pub chunk_load_retry_ticks: Sourced<u32>,
    /// Journal rows after which a chunk's next edit carries a checkpoint.
    pub chunk_checkpoint_edits: Sourced<usize>,
    /// Checkpoints the scheduler adds to a tick, beyond the ones edits make due.
    pub chunk_checkpoints_per_tick: Sourced<usize>,
    /// Ticks a chunk's journal may grow (from its first row) before it gets a checkpoint.
    pub chunk_checkpoint_age_ticks: Sourced<u32>,
    /// Journal rows of all the loaded chunks past which the longest journals get checkpoints.
    pub max_journal_rows: Sourced<usize>,
    /// Explored chunks held past their unload delay for their first save, at most.
    pub max_unload_waits: Sourced<usize>,
    pub max_modified_chunks: Sourced<usize>,
    pub max_modified_chunks_per_client: Sourced<usize>,
    /// Every player may fly (ADR 0026). The integrated server also grants it to its host,
    /// whatever this says ([`FlightPolicy::host`]).
    pub allow_flight: Sourced<bool>,
    /// Fastest fly speed level the players `allow_flight` lets fly may use (ADR 0026
    /// amendment), `FLY_SPEED_MIN..=FLY_SPEED_MAX`. Not the integrated server's host, which
    /// may use every level.
    pub max_fly_speed: Sourced<i8>,
    /// A server tick longer than this, in ms, is logged as slow (`metrics::slow_tick`).
    pub slow_tick_ms: Sourced<u32>,
    /// At most one slow-tick warning per this many ms; 0 logs every slow tick.
    pub slow_tick_log_interval_ms: Sourced<u32>,
    /// From a stop request to the world closed, in ms (`shutdown::run`'s final save).
    pub shutdown_save_timeout_ms: Sourced<u32>,
    /// The part of `shutdown_save_timeout_ms` kept for closing the database, in ms.
    pub shutdown_close_reserve_ms: Sourced<u32>,
    /// The world database's `synchronous`: `FULL` (every commit flushed to the disk) instead
    /// of `NORMAL` (a power cut may lose the last seconds, never leaving a partial commit).
    pub db_full_sync: Sourced<bool>,
    pub db_checkpoint_interval_secs: Sourced<u32>,
    pub db_busy_timeout_ms: Sourced<u32>,
    pub db_journal_size_limit_mib: Sourced<u32>,
    pub db_read_connections: Sourced<u32>,
    pub db_queue_capacity: Sourced<usize>,
    pub db_quick_check: Sourced<bool>,
    pub log_filter: Sourced<String>,
    pub netcode_key: Sourced<NetcodeKey>,
}

/// Where [`ServerConfig::load`] reads from.
pub struct Sources<'a> {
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

/// The repository's `content/` of this build: the default content folder.
fn default_content_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"))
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
    /// every error at once. Pure apart from `read_secret_file`.
    pub fn load(sources: &Sources<'_>) -> Result<LoadedConfig, ConfigErrors> {
        let mut errors = ConfigErrors::default();
        let mut warnings = Vec::new();
        let lookup = sources.env;
        let (layer, file) = match sources.file {
            None => (ServerConfigLayer::default(), ConfigOrigin::Default),
            Some((path, text)) => {
                let layer = parse_layer(text, path).unwrap_or_else(|e| {
                    errors.push(e);
                    ServerConfigLayer::default()
                });
                (layer, ConfigOrigin::file(path))
            }
        };
        let errors = &mut errors;

        let version = from_file(&file, CONFIG_VERSION, layer.version);
        check_range("version", &version, CONFIG_VERSION..=CONFIG_VERSION, errors);

        // The deprecated name first: the new one wins when both are set.
        let old_addr = env_override(lookup, "bind_addr", env::SERVER_ADDR, errors);
        let new_addr = env_override(lookup, "bind_addr", env::BIND_ADDR, errors);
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
                env_override::<Flag>(lookup, "allow_lan", env::ALLOW_LAN, errors)
                    .map(|flag| Sourced::new(flag.value.0, flag.origin)),
            ],
        );
        let world_name = Sourced::resolve(
            DEFAULT_WORLD_NAME.to_owned(),
            [
                file.attach(layer.world_name),
                env_override(lookup, "world_name", env::WORLD, errors),
            ],
        );
        let worlds_dir = Sourced::resolve(
            PathBuf::from(DEFAULT_WORLDS_DIR),
            [
                file.attach(layer.worlds_dir),
                env_override(lookup, "worlds_dir", env::WORLDS_DIR, errors),
            ],
        );
        let seed = Sourced::resolve(
            DEFAULT_SEED,
            [
                file.attach(layer.seed),
                env_override(lookup, "seed", env::SEED, errors),
            ],
        );
        // Deprecated names first, each source's new name wins over its old one.
        let old_radius_env = env_override(lookup, "spawn_pregen_radius", env::WORLD_RADIUS, errors);
        let new_radius_env = env_override(
            lookup,
            "spawn_pregen_radius",
            env::SPAWN_PREGEN_RADIUS,
            errors,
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
                file.attach(layer.content_dir),
                env_override(lookup, "content_dir", env::CONTENT_DIR, errors),
            ],
        );
        let config = Self {
            exposure: Exposure::Loopback,
            max_players: from_file(&file, MAX_PLAYERS, layer.max_players),
            streaming_radius: from_file(&file, Interest::DEFAULT.radius(), layer.streaming_radius),
            streaming_half_height: from_file(
                &file,
                Interest::DEFAULT.half_height(),
                layer.streaming_half_height,
            ),
            streaming_window: from_file(&file, DEFAULT_WINDOW, layer.streaming_window),
            streaming_bytes_per_tick: from_file(
                &file,
                DEFAULT_BYTES_PER_TICK,
                layer.streaming_bytes_per_tick,
            ),
            streaming_burst_bytes: from_file(
                &file,
                DEFAULT_BURST_BYTES,
                layer.streaming_burst_bytes,
            ),
            streaming_ack_abuse_threshold: from_file(
                &file,
                DEFAULT_ACK_ABUSE_THRESHOLD,
                layer.streaming_ack_abuse_threshold,
            ),
            view_distance_cooldown_ticks: from_file(
                &file,
                DEFAULT_VIEW_COOLDOWN_TICKS,
                layer.view_distance_cooldown_ticks,
            ),
            streaming_view_bonus: from_file(&file, DEFAULT_VIEW_BONUS, layer.streaming_view_bonus),
            max_input_messages_per_frame: from_file(
                &file,
                MAX_INPUT_MESSAGES_PER_FRAME,
                layer.max_input_messages_per_frame,
            ),
            edit_burst: from_file(&file, EDIT_BURST, layer.edit_burst),
            edit_refill_ticks: from_file(&file, EDIT_REFILL_TICKS, layer.edit_refill_ticks),
            max_edit_requests_per_frame: from_file(
                &file,
                MAX_EDIT_REQUESTS_PER_FRAME,
                layer.max_edit_requests_per_frame,
            ),
            worldgen_column_cache: from_file(
                &file,
                DEFAULT_COLUMN_CACHE,
                layer.worldgen_column_cache,
            ),
            generation_tasks_per_tick: from_file(
                &file,
                DEFAULT_GENERATION_TASKS_PER_TICK,
                layer.generation_tasks_per_tick,
            ),
            generation_max_tasks: from_file(
                &file,
                DEFAULT_GENERATION_MAX_TASKS,
                layer.generation_max_tasks,
            ),
            generation_results_per_tick: from_file(
                &file,
                DEFAULT_GENERATION_RESULTS_PER_TICK,
                layer.generation_results_per_tick,
            ),
            generation_threads: from_file(&file, AUTO_GENERATION_THREADS, layer.generation_threads),
            chunk_unload_delay_ticks: from_file(
                &file,
                DEFAULT_UNLOAD_DELAY_TICKS,
                layer.chunk_unload_delay_ticks,
            ),
            chunk_load_retry_ticks: from_file(
                &file,
                DEFAULT_LOAD_RETRY_TICKS,
                layer.chunk_load_retry_ticks,
            ),
            chunk_checkpoint_edits: from_file(
                &file,
                DEFAULT_CHECKPOINT_EDITS,
                layer.chunk_checkpoint_edits,
            ),
            chunk_checkpoints_per_tick: from_file(
                &file,
                DEFAULT_CHECKPOINTS_PER_TICK,
                layer.chunk_checkpoints_per_tick,
            ),
            chunk_checkpoint_age_ticks: from_file(
                &file,
                DEFAULT_CHECKPOINT_AGE_TICKS,
                layer.chunk_checkpoint_age_ticks,
            ),
            max_journal_rows: from_file(&file, DEFAULT_MAX_JOURNAL_ROWS, layer.max_journal_rows),
            max_unload_waits: from_file(&file, DEFAULT_MAX_UNLOAD_WAITS, layer.max_unload_waits),
            max_modified_chunks: from_file(
                &file,
                DEFAULT_MAX_MODIFIED_CHUNKS,
                layer.max_modified_chunks,
            ),
            // Unset, the quota follows a lowered global cap: lowering one cap is enough.
            max_modified_chunks_per_client: from_file(
                &file,
                DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT.min(
                    layer
                        .max_modified_chunks
                        .unwrap_or(DEFAULT_MAX_MODIFIED_CHUNKS),
                ),
                layer.max_modified_chunks_per_client,
            ),
            allow_flight: from_file(&file, false, layer.allow_flight),
            max_fly_speed: from_file(&file, DEFAULT_MAX_FLY_SPEED, layer.max_fly_speed),
            slow_tick_ms: from_file(&file, DEFAULT_SLOW_TICK_MS, layer.slow_tick_ms),
            slow_tick_log_interval_ms: from_file(
                &file,
                DEFAULT_SLOW_TICK_LOG_INTERVAL_MS,
                layer.slow_tick_log_interval_ms,
            ),
            shutdown_save_timeout_ms: from_file(
                &file,
                DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS,
                layer.shutdown_save_timeout_ms,
            ),
            shutdown_close_reserve_ms: from_file(
                &file,
                DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS,
                layer.shutdown_close_reserve_ms,
            ),
            db_full_sync: from_file(&file, false, layer.db_full_sync),
            db_checkpoint_interval_secs: from_file(
                &file,
                DEFAULT_CHECKPOINT_INTERVAL_SECS,
                layer.db_checkpoint_interval_secs,
            ),
            db_busy_timeout_ms: from_file(&file, DEFAULT_BUSY_TIMEOUT_MS, layer.db_busy_timeout_ms),
            db_journal_size_limit_mib: from_file(
                &file,
                DEFAULT_JOURNAL_SIZE_LIMIT_MIB,
                layer.db_journal_size_limit_mib,
            ),
            db_read_connections: from_file(
                &file,
                DEFAULT_READ_CONNECTIONS,
                layer.db_read_connections,
            ),
            db_queue_capacity: from_file(&file, DEFAULT_QUEUE_CAPACITY, layer.db_queue_capacity),
            db_quick_check: from_file(&file, true, layer.db_quick_check),
            log_filter: from_file(&file, DEFAULT_LOG_FILTER.to_owned(), layer.log_filter),
            netcode_key: load_key(lookup, sources.read_secret_file, errors),
            bind_addr,
            allow_lan,
            world_name,
            worlds_dir,
            seed,
            spawn_pregen_radius,
            pregen_from_world_radius: layer.world_radius.is_some()
                && layer.spawn_pregen_radius.is_none(),
            content_dir,
        };
        config.validate(errors).map(|exposure| LoadedConfig {
            config: Self { exposure, ..config },
            warnings,
        })
    }

    /// Every check on the merged values; `Some` exposure if nothing failed.
    fn validate(&self, errors: &mut ConfigErrors) -> Result<Exposure, ConfigErrors> {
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
            errors,
        );
        floor_and_ceiling("max_players", &self.max_players, 1, MAX_PLAYERS, errors);
        if let Err(message) = validate_world_name(&self.world_name.value) {
            errors.push(ConfigError {
                field: "world_name".to_owned(),
                origin: self.world_name.origin.clone(),
                message,
            });
        }
        if self.worlds_dir.value.as_os_str().is_empty() {
            errors.push(ConfigError {
                field: "worlds_dir".to_owned(),
                origin: self.worlds_dir.origin.clone(),
                message: "must not be empty (\".\" is the working directory)".to_owned(),
            });
        }
        floor_and_ceiling(
            "streaming_radius",
            &self.streaming_radius,
            2,
            MAX_STREAMING_RADIUS,
            errors,
        );
        floor_and_ceiling(
            "streaming_half_height",
            &self.streaming_half_height,
            1,
            MAX_HALF_HEIGHT,
            errors,
        );
        floor_and_ceiling(
            "streaming_window",
            &self.streaming_window,
            1,
            MAX_WINDOW,
            errors,
        );
        floor_and_ceiling(
            "streaming_bytes_per_tick",
            &self.streaming_bytes_per_tick,
            1,
            MAX_BYTES_PER_TICK,
            errors,
        );
        floor_and_ceiling(
            "streaming_burst_bytes",
            &self.streaming_burst_bytes,
            1,
            MAX_BURST_BYTES,
            errors,
        );
        // The burst caps the budget: below the per-tick refill, it would silently lower it.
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
        check_range(
            "streaming_ack_abuse_threshold",
            &self.streaming_ack_abuse_threshold,
            ACK_ABUSE_THRESHOLD_RANGE,
            errors,
        );
        floor_and_ceiling(
            "view_distance_cooldown_ticks",
            &self.view_distance_cooldown_ticks,
            1,
            MAX_VIEW_COOLDOWN_TICKS,
            errors,
        );
        check_range(
            "streaming_view_bonus",
            &self.streaming_view_bonus,
            0..=MAX_VIEW_BONUS,
            errors,
        );
        floor_and_ceiling(
            "max_input_messages_per_frame",
            &self.max_input_messages_per_frame,
            1,
            MAX_INPUT_MESSAGES_PER_FRAME,
            errors,
        );
        floor_and_ceiling(
            "max_edit_requests_per_frame",
            &self.max_edit_requests_per_frame,
            1,
            MAX_EDIT_REQUESTS_PER_FRAME,
            errors,
        );
        check_range("edit_burst", &self.edit_burst, EDIT_BURST_RANGE, errors);
        check_range(
            "edit_refill_ticks",
            &self.edit_refill_ticks,
            EDIT_REFILL_TICKS_RANGE,
            errors,
        );
        check_range(
            "worldgen_column_cache",
            &self.worldgen_column_cache,
            COLUMN_CACHE_RANGE,
            errors,
        );
        floor_and_ceiling(
            "generation_tasks_per_tick",
            &self.generation_tasks_per_tick,
            1,
            MAX_GENERATION_TASKS_PER_TICK,
            errors,
        );
        floor_and_ceiling(
            "generation_max_tasks",
            &self.generation_max_tasks,
            1,
            MAX_GENERATION_MAX_TASKS,
            errors,
        );
        floor_and_ceiling(
            "generation_results_per_tick",
            &self.generation_results_per_tick,
            1,
            MAX_GENERATION_RESULTS_PER_TICK,
            errors,
        );
        // 0 is automatic, so no floor: only the ceiling.
        check_ceiling(
            "generation_threads",
            &self.generation_threads,
            MAX_GENERATION_THREADS,
            errors,
        );
        floor_and_ceiling(
            "chunk_unload_delay_ticks",
            &self.chunk_unload_delay_ticks,
            1,
            MAX_UNLOAD_DELAY_TICKS,
            errors,
        );
        floor_and_ceiling(
            "chunk_load_retry_ticks",
            &self.chunk_load_retry_ticks,
            1,
            MAX_LOAD_RETRY_TICKS,
            errors,
        );
        floor_and_ceiling(
            "chunk_checkpoint_edits",
            &self.chunk_checkpoint_edits,
            1,
            MAX_CHECKPOINT_EDITS,
            errors,
        );
        floor_and_ceiling(
            "chunk_checkpoints_per_tick",
            &self.chunk_checkpoints_per_tick,
            1,
            MAX_CHECKPOINTS_PER_TICK,
            errors,
        );
        floor_and_ceiling(
            "chunk_checkpoint_age_ticks",
            &self.chunk_checkpoint_age_ticks,
            1,
            MAX_CHECKPOINT_AGE_TICKS,
            errors,
        );
        floor_and_ceiling(
            "max_journal_rows",
            &self.max_journal_rows,
            MIN_JOURNAL_ROWS,
            MAX_JOURNAL_ROWS_TOTAL,
            errors,
        );
        floor_and_ceiling(
            "max_unload_waits",
            &self.max_unload_waits,
            1,
            MAX_UNLOAD_WAITS,
            errors,
        );
        floor_and_ceiling(
            "max_modified_chunks",
            &self.max_modified_chunks,
            1,
            MAX_MODIFIED_CHUNKS,
            errors,
        );
        floor_and_ceiling(
            "max_modified_chunks_per_client",
            &self.max_modified_chunks_per_client,
            1,
            MAX_MODIFIED_CHUNKS,
            errors,
        );
        // A quota above the global cap would never apply: say so rather than clamp.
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
        check_range(
            "max_fly_speed",
            &self.max_fly_speed,
            FLY_SPEED_MIN..=FLY_SPEED_MAX,
            errors,
        );
        check_range(
            "slow_tick_ms",
            &self.slow_tick_ms,
            SLOW_TICK_MS_RANGE,
            errors,
        );
        check_range(
            "slow_tick_log_interval_ms",
            &self.slow_tick_log_interval_ms,
            SLOW_TICK_LOG_INTERVAL_MS_RANGE,
            errors,
        );
        check_range(
            "shutdown_save_timeout_ms",
            &self.shutdown_save_timeout_ms,
            SHUTDOWN_SAVE_TIMEOUT_MS_RANGE,
            errors,
        );
        check_range(
            "shutdown_close_reserve_ms",
            &self.shutdown_close_reserve_ms,
            SHUTDOWN_CLOSE_RESERVE_MS_RANGE,
            errors,
        );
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
        check_range(
            "db_checkpoint_interval_secs",
            &self.db_checkpoint_interval_secs,
            DB_CHECKPOINT_INTERVAL_SECS_RANGE,
            errors,
        );
        check_range(
            "db_busy_timeout_ms",
            &self.db_busy_timeout_ms,
            DB_BUSY_TIMEOUT_MS_RANGE,
            errors,
        );
        check_range(
            "db_journal_size_limit_mib",
            &self.db_journal_size_limit_mib,
            DB_JOURNAL_SIZE_LIMIT_MIB_RANGE,
            errors,
        );
        check_range(
            "db_read_connections",
            &self.db_read_connections,
            DB_READ_CONNECTIONS_RANGE,
            errors,
        );
        check_range(
            "db_queue_capacity",
            &self.db_queue_capacity,
            DB_QUEUE_CAPACITY_RANGE,
            errors,
        );
        // The load queue has this capacity too: every acquire in flight must find room in it,
        // or its load waits for one (`reports/Chunk existence index.md`, settings table).
        if self.db_queue_capacity.value < self.generation_max_tasks.value {
            errors.push(ConfigError {
                field: "db_queue_capacity".to_owned(),
                origin: self.db_queue_capacity.origin.clone(),
                message: format!(
                    "must be at least generation_max_tasks ({}): each chunk acquire in flight \
                     may queue a load",
                    self.generation_max_tasks.value
                ),
            });
        }
        if let Err(e) = EnvFilter::builder().parse(&self.log_filter.value) {
            errors.push(ConfigError {
                field: "log_filter".to_owned(),
                origin: self.log_filter.origin.clone(),
                message: format!("invalid tracing filter: {e}"),
            });
        }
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
        std::mem::take(errors).into_result(exposure)
    }

    /// The defaults with the environment only (no file): tests and the integrated server
    /// without `VOXEL_SERVER_CONFIG`.
    pub fn from_env(lookup: EnvLookup<'_>) -> Result<LoadedConfig, ConfigErrors> {
        Self::load(&Sources {
            file: None,
            env: lookup,
            read_secret_file: &|path: &Path| std::fs::read_to_string(path),
        })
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
            max_modified_chunks: self.max_modified_chunks.value,
            max_modified_chunks_per_client: self.max_modified_chunks_per_client.value,
        }
    }

    pub fn edit_limits(&self) -> EditLimits {
        EditLimits {
            burst: self.edit_burst.value,
            refill_ticks: self.edit_refill_ticks.value,
            max_requests_per_frame: self.max_edit_requests_per_frame.value,
        }
    }

    pub fn input_limits(&self) -> InputLimits {
        InputLimits {
            max_messages_per_frame: self.max_input_messages_per_frame.value,
        }
    }

    /// Who may fly: everyone if `allow_flight` (up to `max_fly_speed`), else nobody. No
    /// host: the integrated server sets [`FlightPolicy::host`] itself.
    pub fn flight_policy(&self) -> FlightPolicy {
        FlightPolicy {
            everyone: self.allow_flight.value,
            host: None,
            max_fly_speed: self.max_fly_speed.value,
        }
    }

    /// The slow-tick log's threshold and rate limit (validated by `load`).
    pub fn slow_tick_settings(&self) -> SlowTickSettings {
        SlowTickSettings {
            threshold: Duration::from_millis(u64::from(self.slow_tick_ms.value)),
            log_interval: Duration::from_millis(u64::from(self.slow_tick_log_interval_ms.value)),
        }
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
            checkpoint_interval: std::time::Duration::from_secs(u64::from(
                self.db_checkpoint_interval_secs.value,
            )),
            busy_timeout: std::time::Duration::from_millis(u64::from(
                self.db_busy_timeout_ms.value,
            )),
            journal_size_limit: u64::from(self.db_journal_size_limit_mib.value) * 1024 * 1024,
            read_connections: self.db_read_connections.value,
            queue_capacity: self.db_queue_capacity.value,
            quick_check: self.db_quick_check.value,
        }
    }

    /// What `bind_addr` reaches (INV-20), as checked by the validated load.
    pub fn exposure(&self) -> Exposure {
        self.exposure
    }

    /// The key bytes, for netcode only.
    pub fn netcode_key(&self) -> [u8; 32] {
        *self.netcode_key.value.expose_secret()
    }

    /// The commented default `server.ron`, which parses back to the defaults.
    /// `seed` is described in the header but not written: a written seed is a request every
    /// existing world must match, so a world created with `VOXEL_SEED` would no longer open
    /// once the variable is gone.
    pub fn template() -> Result<String, ConfigErrors> {
        Template::new(&format!(
            "Server configuration (ADR 0020). Every value below is the code default.\n\
             Precedence: code default < this file < environment variable. Restart to apply.\n\
             Overrides: VOXEL_BIND_ADDR, VOXEL_ALLOW_LAN (1 or 0), VOXEL_WORLD, VOXEL_WORLDS_DIR,\n\
             VOXEL_SEED, VOXEL_SPAWN_PREGEN_RADIUS, VOXEL_CONTENT_DIR; this file's path:\n\
             VOXEL_SERVER_CONFIG.\n\
             Optional: content_dir: \"path/to/content\" (default: the content/ folder of the\n\
             repository this server was built from).\n\
             Optional: seed: 123 (default: {DEFAULT_SEED}), the seed of a NEW world only,\n\
             used when world_name does not exist yet. An existing world keeps its own: a seed\n\
             set here or by VOXEL_SEED that differs refuses the start (never a silent new\n\
             world); the default never does. Choose a new world_name to use another seed.\n\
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
            &MAX_PLAYERS,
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
        )
        .field(
            "streaming_radius",
            &format!(
                "Horizontal radius of the chunks sent around a player, in chunks.\n\
                 Range: 2 to {MAX_STREAMING_RADIUS} (code ceiling)."
            ),
            &Interest::DEFAULT.radius(),
        )
        .field(
            "streaming_half_height",
            &format!(
                "Vertical half-height of the chunks sent around a player, in chunks.\n\
                 Range: 1 to {MAX_HALF_HEIGHT} (code ceiling)."
            ),
            &Interest::DEFAULT.half_height(),
        )
        .field(
            "streaming_window",
            &format!(
                "Chunks sent and not yet acknowledged per client.\n\
                 Range: 1 to {MAX_WINDOW} (code ceiling)."
            ),
            &DEFAULT_WINDOW,
        )
        .field(
            "streaming_bytes_per_tick",
            &format!(
                "Bytes of chunk data a client may be sent per server tick, whatever it\n\
                 acknowledges: the real bound on what the server queues for it.\n\
                 Range: 1 to {MAX_BYTES_PER_TICK} (code ceiling)."
            ),
            &DEFAULT_BYTES_PER_TICK,
        )
        .field(
            "streaming_burst_bytes",
            &format!(
                "Unused per-tick budget a client may save up, in bytes.\n\
                 Range: streaming_bytes_per_tick to {MAX_BURST_BYTES} (code ceiling)."
            ),
            &DEFAULT_BURST_BYTES,
        )
        .field(
            "streaming_ack_abuse_threshold",
            &format!(
                "Excess plus dropped chunk acks after which a client's stream is throttled.\n\
                 Range: {} to {}.",
                ACK_ABUSE_THRESHOLD_RANGE.start(),
                ACK_ABUSE_THRESHOLD_RANGE.end()
            ),
            &DEFAULT_ACK_ABUSE_THRESHOLD,
        )
        .field(
            "view_distance_cooldown_ticks",
            &format!(
                "Server ticks (30 per second) between two view distance changes applied to a\n\
                 client (its requests in between replace the pending one). A client's view\n\
                 distance is capped by streaming_radius.\n\
                 Range: 1 to {MAX_VIEW_COOLDOWN_TICKS} (code ceiling)."
            ),
            &DEFAULT_VIEW_COOLDOWN_TICKS,
        )
        .field(
            "streaming_view_bonus",
            &format!(
                "How strongly chunks ahead of a player are sent and generated first, in\n\
                 percent: at 50 a chunk straight ahead goes as if half as far, 0 is nearest\n\
                 first. The same chunks are sent either way, only the order changes.\n\
                 Range: 0 to {MAX_VIEW_BONUS}."
            ),
            &DEFAULT_VIEW_BONUS,
        )
        .field(
            "max_input_messages_per_frame",
            &format!(
                "Movement input messages read per client and server frame (excess dropped).\n\
                 Range: 1 to {MAX_INPUT_MESSAGES_PER_FRAME} (code ceiling)."
            ),
            &MAX_INPUT_MESSAGES_PER_FRAME,
        )
        .field(
            "edit_burst",
            &format!(
                "Block edits a client may send in a burst (token bucket size).\n\
                 Range: {} to {}.",
                EDIT_BURST_RANGE.start(),
                EDIT_BURST_RANGE.end()
            ),
            &EDIT_BURST,
        )
        .field(
            "edit_refill_ticks",
            &format!(
                "Server ticks (30 per second) per edit token given back.\n\
                 Range: {} to {}.",
                EDIT_REFILL_TICKS_RANGE.start(),
                EDIT_REFILL_TICKS_RANGE.end()
            ),
            &EDIT_REFILL_TICKS,
        )
        .field(
            "max_edit_requests_per_frame",
            &format!(
                "Edit requests read per client and server frame (excess dropped).\n\
                 Range: 1 to {MAX_EDIT_REQUESTS_PER_FRAME} (code ceiling)."
            ),
            &MAX_EDIT_REQUESTS_PER_FRAME,
        )
        .field(
            "worldgen_column_cache",
            &format!(
                "Chunk columns the world generator keeps in memory (about 32 KiB each).\n\
                 Range: {} to {}.",
                COLUMN_CACHE_RANGE.start(),
                COLUMN_CACHE_RANGE.end()
            ),
            &DEFAULT_COLUMN_CACHE,
        )
        .field(
            "generation_tasks_per_tick",
            &format!(
                "Chunk generation tasks started per server tick.\n\
                 Range: 1 to {MAX_GENERATION_TASKS_PER_TICK} (code ceiling)."
            ),
            &DEFAULT_GENERATION_TASKS_PER_TICK,
        )
        .field(
            "generation_max_tasks",
            &format!(
                "Chunk generation tasks in flight at most (run off the tick, on the generation\n\
                 threads). Range: 1 to {MAX_GENERATION_MAX_TASKS} (code ceiling)."
            ),
            &DEFAULT_GENERATION_MAX_TASKS,
        )
        .field(
            "generation_results_per_tick",
            &format!(
                "Generated chunks loaded into the world per server tick.\n\
                 Range: 1 to {MAX_GENERATION_RESULTS_PER_TICK} (code ceiling)."
            ),
            &DEFAULT_GENERATION_RESULTS_PER_TICK,
        )
        .field(
            "generation_threads",
            &format!(
                "Threads that generate chunks: the server's own pool (in single player, never\n\
                 the threads the client meshes on). 0: a quarter of this machine's logical\n\
                 cores, at least 1. Range: 0 to {MAX_GENERATION_THREADS} (code ceiling)."
            ),
            &AUTO_GENERATION_THREADS,
        )
        .field(
            "chunk_unload_delay_ticks",
            &format!(
                "Server ticks (30 per second) an unmodified chunk no player wants stays in\n\
                 memory (modified chunks stay until worlds are saved).\n\
                 Range: 1 to {MAX_UNLOAD_DELAY_TICKS} (code ceiling)."
            ),
            &DEFAULT_UNLOAD_DELAY_TICKS,
        )
        .field(
            "chunk_load_retry_ticks",
            &format!(
                "Server ticks before a chunk whose load from the world database failed for a\n\
                 passing reason (a lock held by another program, an I/O error) is tried again;\n\
                 it is never generated meanwhile. Range: 1 to {MAX_LOAD_RETRY_TICKS} (code\n\
                 ceiling)."
            ),
            &DEFAULT_LOAD_RETRY_TICKS,
        )
        .field(
            "chunk_checkpoint_edits",
            &format!(
                "Edits of a chunk journaled after its last full save (checkpoint) before its\n\
                 next edit saves it whole again: bounds the journal replayed when the chunk\n\
                 is loaded. Range: 1 to {MAX_CHECKPOINT_EDITS} (code ceiling)."
            ),
            &DEFAULT_CHECKPOINT_EDITS,
        )
        .field(
            "chunk_checkpoints_per_tick",
            &format!(
                "Full chunk saves (checkpoints) the scheduler adds to a server tick, beyond the\n\
                 ones edits make due (a chunk's first edit, chunk_checkpoint_edits): chunks\n\
                 waiting to be unloaded, then the longest journals past max_journal_rows, then\n\
                 journals older than chunk_checkpoint_age_ticks, then the first save of each\n\
                 explored chunk. Range: 1 to {MAX_CHECKPOINTS_PER_TICK} (code ceiling)."
            ),
            &DEFAULT_CHECKPOINTS_PER_TICK,
        )
        .field(
            "chunk_checkpoint_age_ticks",
            &format!(
                "Server ticks (30 per second) a chunk's journal may grow, from its first edit\n\
                 after its last checkpoint, before the scheduler saves the chunk whole.\n\
                 Range: 1 to {MAX_CHECKPOINT_AGE_TICKS} (code ceiling)."
            ),
            &DEFAULT_CHECKPOINT_AGE_TICKS,
        )
        .field(
            "max_journal_rows",
            &format!(
                "Journaled edits of all the loaded chunks together past which the scheduler\n\
                 saves whole the chunks with the longest journals first.\n\
                 Range: {MIN_JOURNAL_ROWS} to {MAX_JOURNAL_ROWS_TOTAL} (code ceiling)."
            ),
            &DEFAULT_MAX_JOURNAL_ROWS,
        )
        .field(
            "max_unload_waits",
            &format!(
                "Explored chunks (generated, never saved) kept in memory past their unload\n\
                 delay until their first save, at most: past it, an explored chunk unloads\n\
                 unsaved (generated again identical when needed; logged once, a sign that\n\
                 chunk_checkpoints_per_tick is too low for the players' moves).\n\
                 Range: 1 to {MAX_UNLOAD_WAITS} (code ceiling)."
            ),
            &DEFAULT_MAX_UNLOAD_WAITS,
        )
        .field(
            "max_modified_chunks",
            &format!(
                "Edited chunks in memory at most (an idle one unloads once its edits are\n\
                 on disk): past it, an edit that would modify one more chunk is refused.\n\
                 Range: 1 to {MAX_MODIFIED_CHUNKS} (code ceiling)."
            ),
            &DEFAULT_MAX_MODIFIED_CHUNKS,
        )
        .field(
            "max_modified_chunks_per_client",
            "New chunks one connection may modify (its first edit of a chunk), so that\n\
             one client cannot use up max_modified_chunks for everyone; a reconnection\n\
             starts afresh. Range: 1 to max_modified_chunks.",
            &DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
        )
        .field(
            "allow_flight",
            "Let every player fly (double tap Space: no gravity, Space up, Ctrl down, Shift\n\
             faster; collisions stay on). Off by default; single player always lets its host\n\
             fly. Fly speeds are simulation rules (ADR 0026): max_fly_speed only caps them.",
            &false,
        )
        .field(
            "max_fly_speed",
            &format!(
                "Fastest fly speed level the players allowed to fly may pick with the mouse\n\
                 wheel: 0 is the base fly speed (about 11 m/s), each level about x1.41, 2 is x2,\n\
                 {FLY_SPEED_MAX} is x8. Slower levels, down to {FLY_SPEED_MIN} (x0.25), are always allowed.\n\
                 Single player lets its host use every level (ADR 0026).\n\
                 Range: {FLY_SPEED_MIN} to {FLY_SPEED_MAX}."
            ),
            &DEFAULT_MAX_FLY_SPEED,
        )
        .field(
            "slow_tick_ms",
            &format!(
                "A server tick (all its work, 30 per second, budget 33 ms) longer than this, in\n\
                 milliseconds, is logged as a warning with where the time went. Every slow tick\n\
                 is counted. Range: {} to {}.",
                SLOW_TICK_MS_RANGE.start(),
                SLOW_TICK_MS_RANGE.end()
            ),
            &DEFAULT_SLOW_TICK_MS,
        )
        .field(
            "slow_tick_log_interval_ms",
            &format!(
                "At most one slow-tick warning per this many milliseconds (the next one says\n\
                 how many were not logged). 0 logs every slow tick. Range: {} to {}.",
                SLOW_TICK_LOG_INTERVAL_MS_RANGE.start(),
                SLOW_TICK_LOG_INTERVAL_MS_RANGE.end()
            ),
            &DEFAULT_SLOW_TICK_LOG_INTERVAL_MS,
        )
        .field(
            "shutdown_save_timeout_ms",
            &format!(
                "Milliseconds a stop request (Ctrl+C, closing the window) gives the final save:\n\
                 it waits for the world database at most this long minus\n\
                 shutdown_close_reserve_ms (what is not saved by then is replayed from the\n\
                 journal next start). Closing the database afterwards is not bounded (a write\n\
                 locked by another program may wait db_busy_timeout_ms). Windows ends a\n\
                 console process 5 seconds after its console is closed. Range: {} to {}.",
                SHUTDOWN_SAVE_TIMEOUT_MS_RANGE.start(),
                SHUTDOWN_SAVE_TIMEOUT_MS_RANGE.end()
            ),
            &DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS,
        )
        .field(
            "shutdown_close_reserve_ms",
            &format!(
                "Milliseconds of shutdown_save_timeout_ms kept for closing the world database\n\
                 (its last checkpoint) after the final save; shutdown_save_timeout_ms minus\n\
                 this is at least 100. Range: {} to {}.",
                SHUTDOWN_CLOSE_RESERVE_MS_RANGE.start(),
                SHUTDOWN_CLOSE_RESERVE_MS_RANGE.end()
            ),
            &DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS,
        )
        .field(
            "db_full_sync",
            "World database (worlds_dir/world_name/world.sqlite): flush every commit to the\n\
             disk (SQLite synchronous=FULL). Off (NORMAL): a crash of the server loses nothing\n\
             committed, a power cut may lose the last db_checkpoint_interval_secs, never\n\
             leaving the world half saved. On costs one disk flush per commit.",
            &false,
        )
        .field(
            "db_checkpoint_interval_secs",
            &format!(
                "Seconds between two passive checkpoints of the world database's WAL into its\n\
                 file: the most a power cut can lose with db_full_sync off.\n\
                 Range: {} to {}.",
                DB_CHECKPOINT_INTERVAL_SECS_RANGE.start(),
                DB_CHECKPOINT_INTERVAL_SECS_RANGE.end()
            ),
            &DEFAULT_CHECKPOINT_INTERVAL_SECS,
        )
        .field(
            "db_busy_timeout_ms",
            &format!(
                "Milliseconds the world database waits for a lock held by another program (a\n\
                 database browser) before a request fails. Range: {} to {}.",
                DB_BUSY_TIMEOUT_MS_RANGE.start(),
                DB_BUSY_TIMEOUT_MS_RANGE.end()
            ),
            &DEFAULT_BUSY_TIMEOUT_MS,
        )
        .field(
            "db_journal_size_limit_mib",
            &format!(
                "Size, in MiB, the world database's WAL file is cut back to after a checkpoint.\n\
                 Range: {} to {}.",
                DB_JOURNAL_SIZE_LIMIT_MIB_RANGE.start(),
                DB_JOURNAL_SIZE_LIMIT_MIB_RANGE.end()
            ),
            &DEFAULT_JOURNAL_SIZE_LIMIT_MIB,
        )
        .field(
            "db_read_connections",
            &format!(
                "Chunk readers of the world database, each with its own read-only connection\n\
                 (one thread each): 2 suits an SSD, 1 a hard disk. Range: {} to {}.",
                DB_READ_CONNECTIONS_RANGE.start(),
                DB_READ_CONNECTIONS_RANGE.end()
            ),
            &DEFAULT_READ_CONNECTIONS,
        )
        .field(
            "db_queue_capacity",
            &format!(
                "World database requests waiting for the writer at most; past it a new one is\n\
                 refused (the server never waits for the disk). Chunk loads queue in a queue of\n\
                 this size too, so it is at least generation_max_tasks.\n\
                 Range: {} to {}, and at least generation_max_tasks.",
                DB_QUEUE_CAPACITY_RANGE.start(),
                DB_QUEUE_CAPACITY_RANGE.end()
            ),
            &DEFAULT_QUEUE_CAPACITY,
        )
        .field(
            "db_quick_check",
            "Check the world database's integrity (PRAGMA quick_check, reads the whole file)\n\
             when the server starts; a damaged file stops the start.",
            &true,
        )
        .field(
            "log_filter",
            "Log filter, tracing EnvFilter syntax (\"info\", \"info,game_server=debug\").\n\
             RUST_LOG, when set, adds its directives on top (dedicated server only).",
            &DEFAULT_LOG_FILTER,
        )
        .finish()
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
        let lines: [(&str, &dyn Display); 48] = [
            ("bind_addr", &self.bind_addr),
            ("allow_lan", &self.allow_lan),
            ("max_players", &self.max_players),
            ("world_name", &self.world_name),
            (
                "worlds_dir",
                &format_args!(
                    "{} ({})",
                    self.worlds_dir.value.display(),
                    self.worlds_dir.origin
                ),
            ),
            ("spawn_pregen_radius", &self.spawn_pregen_radius),
            ("streaming_radius", &self.streaming_radius),
            ("streaming_half_height", &self.streaming_half_height),
            ("streaming_window", &self.streaming_window),
            ("streaming_bytes_per_tick", &self.streaming_bytes_per_tick),
            ("streaming_burst_bytes", &self.streaming_burst_bytes),
            (
                "streaming_ack_abuse_threshold",
                &self.streaming_ack_abuse_threshold,
            ),
            (
                "view_distance_cooldown_ticks",
                &self.view_distance_cooldown_ticks,
            ),
            ("streaming_view_bonus", &self.streaming_view_bonus),
            (
                "max_input_messages_per_frame",
                &self.max_input_messages_per_frame,
            ),
            ("edit_burst", &self.edit_burst),
            ("edit_refill_ticks", &self.edit_refill_ticks),
            (
                "max_edit_requests_per_frame",
                &self.max_edit_requests_per_frame,
            ),
            ("worldgen_column_cache", &self.worldgen_column_cache),
            ("generation_tasks_per_tick", &self.generation_tasks_per_tick),
            ("generation_max_tasks", &self.generation_max_tasks),
            (
                "generation_results_per_tick",
                &self.generation_results_per_tick,
            ),
            ("generation_threads", &self.generation_threads),
            ("chunk_unload_delay_ticks", &self.chunk_unload_delay_ticks),
            ("chunk_load_retry_ticks", &self.chunk_load_retry_ticks),
            ("chunk_checkpoint_edits", &self.chunk_checkpoint_edits),
            (
                "chunk_checkpoints_per_tick",
                &self.chunk_checkpoints_per_tick,
            ),
            (
                "chunk_checkpoint_age_ticks",
                &self.chunk_checkpoint_age_ticks,
            ),
            ("max_journal_rows", &self.max_journal_rows),
            ("max_unload_waits", &self.max_unload_waits),
            ("max_modified_chunks", &self.max_modified_chunks),
            (
                "max_modified_chunks_per_client",
                &self.max_modified_chunks_per_client,
            ),
            ("allow_flight", &self.allow_flight),
            ("max_fly_speed", &self.max_fly_speed),
            ("slow_tick_ms", &self.slow_tick_ms),
            ("slow_tick_log_interval_ms", &self.slow_tick_log_interval_ms),
            ("shutdown_save_timeout_ms", &self.shutdown_save_timeout_ms),
            ("shutdown_close_reserve_ms", &self.shutdown_close_reserve_ms),
            ("db_full_sync", &self.db_full_sync),
            (
                "db_checkpoint_interval_secs",
                &self.db_checkpoint_interval_secs,
            ),
            ("db_busy_timeout_ms", &self.db_busy_timeout_ms),
            ("db_journal_size_limit_mib", &self.db_journal_size_limit_mib),
            ("db_read_connections", &self.db_read_connections),
            ("db_queue_capacity", &self.db_queue_capacity),
            ("db_quick_check", &self.db_quick_check),
            ("log_filter", &self.log_filter),
            (
                "content_dir",
                &format_args!(
                    "{} ({})",
                    self.content_dir.value.display(),
                    self.content_dir.origin
                ),
            ),
            (
                "netcode_key",
                &format_args!("[REDACTED] ({})", self.netcode_key.origin),
            ),
        ];
        for (i, (name, value)) in lines.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "  {name} = {value}")?;
        }
        Ok(())
    }
}
