//! What the systems read: the narrow limits resources made from the configuration, for a dedicated
//! server and for the integrated one.

use std::path::PathBuf;
use std::time::Duration;

use game_content::config::{ConfigOrigin, Sourced};
use game_net::InputLimits;
use game_persistence::{DbSettings, Durability};
use secrecy::ExposeSecret as _;

use super::ServerConfig;
use crate::appearance::AppearanceLimits;
use crate::commands::CommandLimits;
use crate::creatures::CreatureLimits;
use crate::edit::EditLimits;
use crate::emotes::EmoteLimits;
use crate::exposure::Exposure;
use crate::failures::FailureSettings;
use crate::far::{FAR_VIEW_RADIUS_RANGE, FarLimits, edit_delay_ticks};
use crate::flights::FlightLimits;
use crate::gauges::DeathRecap;
use crate::gaze::GazeLimits;
use crate::intents::IntentLimits;
use crate::inventory::{InventoryLimits, MoversLimits, SlotActionLimits, WorksLimits};
use crate::lan::{LanLimits, TokenLimits};
use crate::lying::LyingLimits;
use crate::mechanisms::{
    FallLimits, FlowBudget, MatchLimits, MechanismLimits, ReservoirLimits, ResponseLimits,
    ScheduleLimits, SignalLimits, SpreadLimits, TimedLimits,
};
use crate::metrics::{MetricsFileSettings, SlowTickSettings};
use crate::player_interest::PlayerInterestLimits;
use crate::protected::SafeSpawn;
use crate::realms::{RealmGuards, RealmLimits};
use crate::roles::DefaultRoleFlight;
use crate::screens::ListLimits;
use crate::scripts::ScriptSettings;
use crate::session::JoinLimits;
use crate::shutdown::ShutdownSettings;
use crate::streaming::{
    Interest, MAX_BURST_BYTES, MAX_BYTES_PER_TICK, MAX_STREAMING_RADIUS, MAX_WINDOW,
    StreamingLimits,
};
use crate::striking::StrikeLimits;
use crate::ticks::ticks_of_ms;
use crate::world::{AUTO_GENERATION_THREADS, WorldLimits, integrated_generation_threads};
use crate::world::{BlockDataLimits, WorldStoreSettings, WorldToOpen};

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
    /// The players `admins` lists, for [`ServerRights::initial_admins`]
    /// (`add_server_plugins` sets it).
    ///
    /// [`ServerRights::initial_admins`]: crate::rights::ServerRights::initial_admins
    pub fn initial_admins(&self) -> std::collections::BTreeSet<game_protocol::PlayerId> {
        self.admins
            .value
            .0
            .iter()
            .filter_map(|&player| game_protocol::PlayerId::new(player))
            .collect()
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

    /// How often the others are told where a player looks (ADR 0074).
    pub fn gaze_limits(&self) -> GazeLimits {
        GazeLimits {
            every: self.gaze_update_ticks.value,
        }
    }

    /// What the mods' scripts may use and ask (ADR 0050).
    pub fn script_settings(&self) -> ScriptSettings {
        // Both fit: their ranges are far below what a `usize` holds.
        let size = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
        ScriptSettings {
            limits: game_script::Limits {
                memory_bytes: size(self.script_memory_mib.value).saturating_mul(1024 * 1024),
                load_steps: self.script_load_steps.value,
                event_steps: self.script_event_steps.value,
                tick_steps: self.script_tick_steps.value,
                call_ms: self.script_call_ms.value,
                pack_tick_commands: size(self.script_pack_commands_per_tick.value),
                tick_commands: size(self.script_commands_per_tick.value),
                reads: self.script_reads.value,
                answer_bytes: size(self.script_answer_kib.value).saturating_mul(1024),
                waiting: size(self.script_waiting.value),
                storage_bytes: size(self.script_storage_kib.value).saturating_mul(1024),
                storage_keys: size(self.script_storage_keys.value),
                storage_tick_bytes: size(self.script_storage_tick_kib.value).saturating_mul(1024),
                timers: size(self.script_timers.value),
                failures: self.script_failures.value,
                failure_seconds: self.script_failure_seconds.value,
            },
            areas: size(self.script_areas.value),
            experimental: self.script_experimental.value,
            log_lines_per_tick: size(self.script_log_lines_per_tick.value),
            warn_interval_ticks: self.script_warn_interval_ticks.value,
        }
    }

    /// How far from the spawn point nothing harms a player (ADR 0086).
    pub(crate) fn safe_spawn(&self) -> SafeSpawn {
        SafeSpawn(self.safe_spawn_blocks.value)
    }

    /// How often a player may start an emote (ADR 0074).
    pub fn emote_limits(&self) -> EmoteLimits {
        EmoteLimits {
            cooldown: self.emote_cooldown_ticks.value,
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
            world_clock_runs_when_empty: self.world_clock_runs_when_empty.value,
            max_modified_chunks: self.max_modified_chunks.value,
            max_modified_chunks_per_client: self.max_modified_chunks_per_client.value,
        }
    }

    /// The bounds of the block mechanisms (validated by `load`).
    pub fn mechanism_limits(&self) -> MechanismLimits {
        MechanismLimits {
            block_updates_per_tick: self.block_updates_per_tick.value,
            support_catch_up_per_tick: self.support_catch_up_per_tick.value,
            collapse_max_cells: self.collapse_max_cells.value,
            flow: FlowBudget {
                updates: self.fluid_updates_per_tick.value,
                per_chunk: self.fluid_updates_per_chunk_per_tick.value,
                borders: self.fluid_borders_per_tick.value,
                waiting: self.max_waiting_fluid_borders.value,
            },
            schedule: ScheduleLimits {
                per_tick: self.scheduled_changes_per_tick.value,
                per_chunk: self.scheduled_changes_per_chunk_per_tick.value,
                max_per_chunk: self.max_scheduled_per_chunk.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            falls: FallLimits {
                column: self.fall_max_column_cells.value,
                distance: self.fall_max_distance.value,
                retry_ticks: self.fall_retry_ticks.value,
            },
            push_retry_ticks: self.push_retry_ticks.value,
            responses: ResponseLimits {
                per_tick: self.responses_per_tick.value,
                per_chunk: self.responses_per_chunk_per_tick.value,
                max_chain: self.max_response_chain.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            timed: TimedLimits {
                per_tick: self.timed_changes_per_tick.value,
                per_chunk: self.timed_changes_per_chunk_per_tick.value,
                checks: self.timed_checks_per_tick.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            spreads: SpreadLimits {
                per_tick: self.spread_changes_per_tick.value,
                per_chunk: self.spread_changes_per_chunk_per_tick.value,
                checks: self.spread_checks_per_tick.value,
                max_per_chunk: self.max_spreads_per_chunk.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            signals: SignalLimits {
                per_tick: self.signal_cells_per_tick.value,
                network: self.signal_network_max_cells.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            matches: MatchLimits {
                cells: self.structure_cells_per_tick.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
            reservoirs: ReservoirLimits {
                moves: self.fluid_moves_per_tick.value,
                retry_ticks: self.revert_retry_ticks.value,
            },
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
            mining_tolerance_ticks: self.mining_tolerance_ticks.value,
        }
    }

    pub fn intent_limits(&self) -> IntentLimits {
        IntentLimits {
            max_per_frame: self.max_intents_per_frame.value,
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

    /// The default role's flight: `mossholm.fly` if `allow_flight`, and the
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
            packets_per_second: self.link_packets_per_second.value,
            bytes_per_second: self.link_bytes_per_second.value,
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
            max_new_players_per_hour: self.max_new_players_per_hour.value,
            max_new_players_per_hour_per_address: self.max_new_players_per_hour_per_address.value,
            ..JoinLimits::from_timeout_ms(self.player_load_timeout_ms.value)
        }
    }

    /// The inventories' limits (validated by `load`).
    pub fn inventory_limits(&self) -> InventoryLimits {
        InventoryLimits {
            data_bytes: self.stack_data_bytes.value as usize,
            inner_stacks: self.inner_stacks.value as usize,
            ..InventoryLimits::of(self.inventory_slots.value)
        }
    }

    /// How much data blocks may keep for mods (validated by `load`).
    pub fn block_data_limits(&self) -> BlockDataLimits {
        BlockDataLimits {
            block_bytes: self.block_data_bytes.value as usize,
            chunk_bytes: self.chunk_data_bytes.value as usize,
        }
    }

    /// The rate of a player's slot actions (validated by `load`).
    pub fn slot_action_limits(&self) -> SlotActionLimits {
        SlotActionLimits {
            burst: self.slot_action_burst.value,
            refill_ticks: self.slot_action_refill_ticks.value,
        }
    }

    /// What is sent of the lists of screens in a tick (validated by `load`).
    pub fn list_limits(&self) -> ListLimits {
        ListLimits {
            bytes_per_player: self.screen_list_bytes_per_player.value as usize,
            bytes_per_tick: self.screen_list_bytes_per_tick.value as usize,
        }
    }

    /// The bound of what the blocks that work alone do in a tick (validated by `load`).
    pub fn works_limits(&self) -> WorksLimits {
        WorksLimits {
            changes_per_tick: self.works_changes_per_tick.value as usize,
        }
    }

    /// The bound of the stacks that blocks move by themselves in a tick (validated by `load`).
    pub fn movers_limits(&self) -> MoversLimits {
        MoversLimits {
            moves_per_tick: self.moves_per_tick.value as usize,
        }
    }

    /// The limits of the stacks that lie in the world (validated by `load`).
    pub fn lying_limits(&self) -> LyingLimits {
        LyingLimits::of(
            self.lying_per_chunk.value,
            self.lying_moved_per_tick.value,
            self.lying_told_radius.value,
            (
                self.lying_lifetime_s.value,
                self.death_drop_lifetime_s.value,
            ),
        )
    }

    /// The limits of the creatures (validated by `load`).
    pub fn creature_limits(&self) -> CreatureLimits {
        CreatureLimits::of(
            (
                self.creatures_most.value,
                self.creature_groups_per_100_pieces.value,
            ),
            self.creatures_moved_per_tick.value,
            (
                self.creatures_told_radius.value,
                self.creatures_alive_radius.value,
            ),
            (
                self.creature_ways_per_tick.value,
                self.creature_way_places.value,
                self.creature_way_threads.value,
            ),
            self.creature_save_interval_ticks.value,
            (
                self.creatures_strike_players.value,
                self.creatures_change_blocks.value,
            ),
        )
    }

    /// How many realms there may be beside the main one, and for how long (validated by `load`).
    pub fn realm_limits(&self) -> RealmLimits {
        let limits = RealmLimits::of(
            self.realm_idle_secs.value,
            (
                self.realms_open_most.value,
                self.realms_opening_at_once.value,
            ),
            self.realm_memory_mib.value,
        );
        let made = (
            self.realms_made_per_hour.value,
            self.pack_realms_made_per_hour.value,
            self.player_realms_made_per_hour.value,
        );
        RealmLimits {
            modes_never: self.realm_modes_never.value.rules().unwrap_or_default(),
            passage_cooldown_ticks: ticks_of_ms(self.realm_passage_cooldown_ms.value),
            ..limits.making(made, self.realm_may_destroy_items.value)
        }
    }

    /// The packs without which no realm opens (validated by `load`).
    pub fn realm_guards(&self) -> RealmGuards {
        self.realm_guards.value.clone()
    }

    /// How long before a death what harmed is said of it (validated by `load`).
    pub fn death_recap(&self) -> DeathRecap {
        DeathRecap::of_seconds(self.death_lines_s.value)
    }

    /// How far back a blow puts those it strikes (validated by `load`).
    pub fn strike_limits(&self) -> StrikeLimits {
        StrikeLimits::of_ms(self.strike_rewind_ms.value)
    }

    /// The limits of what flies (validated by `load`).
    pub fn flight_limits(&self) -> FlightLimits {
        FlightLimits::of(
            self.projectiles_per_player.value,
            self.projectiles_moved_per_tick.value,
        )
    }

    /// The slow-tick log's threshold and rate limit (validated by `load`).
    pub fn slow_tick_settings(&self) -> SlowTickSettings {
        SlowTickSettings {
            threshold: Duration::from_millis(u64::from(self.slow_tick_ms.value)),
            log_interval: Duration::from_millis(u64::from(self.slow_tick_log_interval_ms.value)),
        }
    }

    /// What a system that fails does to the server (validated by `load`).
    pub fn failure_settings(&self) -> FailureSettings {
        FailureSettings {
            stop_ticks: self.failed_system_stop_ticks.value,
            log_interval: Duration::from_millis(u64::from(
                self.failed_system_log_interval_ms.value,
            )),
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

    /// The metrics file to write and what it says of these settings; `None` without one.
    pub fn metrics_file_settings(&self) -> Option<MetricsFileSettings> {
        Some(MetricsFileSettings {
            path: self.metrics_file_path()?,
            interval_ticks: self.metrics_interval_ticks(),
            max_players: self.max_players.value,
            streaming_radius: self.streaming_radius.value,
            streaming_half_height: self.streaming_half_height.value,
            streaming_bytes_per_tick: self.streaming_bytes_per_tick.value,
        })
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

    /// The world to open, or to create, and what is asked of it.
    pub fn world_to_open(&self) -> WorldToOpen {
        WorldToOpen {
            worlds_dir: self.worlds_dir.value.clone(),
            name: self.world_name.value.clone(),
            seed: self.seed.clone(),
            allow_cheats: self.allow_cheats.clone(),
            on_death: self.on_death.clone(),
            mode: self.mode.clone(),
        }
    }

    /// How the world's database is opened.
    pub fn world_store_settings(&self) -> WorldStoreSettings {
        WorldStoreSettings {
            database: self.database_settings(),
            timed_max_unloaded_ticks: self.timed_max_unloaded_ticks.value,
            timed_records_per_chunk: self.timed_records_per_chunk.value,
            removal_batch_bytes: self.removal_batch_bytes(),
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

    /// Whether the key is the public development key (`game_net::DEV_PRIVATE_KEY`), compared
    /// in place: no copy of the key leaves the secret.
    pub fn is_dev_key(&self) -> bool {
        self.netcode_key.value.expose_secret() == &game_net::DEV_PRIVATE_KEY
    }

    /// Whether anybody who reaches this server may join as any of its players: it listens
    /// beyond this machine with the public development key, and a development identity is a
    /// number in a token signed with that key (`session::identity`). Such an identity then gives
    /// no right: `admins` is refused ([`load_dedicated`](crate::config::load_dedicated)), and what
    /// the world stored counts for nothing
    /// ([`ServerRights::forgeable_identities`](crate::rights::ServerRights)).
    pub fn identities_are_forgeable(&self) -> bool {
        self.exposure != Exposure::Loopback && self.is_dev_key()
    }
}
