//! The limits the systems read, on a dedicated server and on the integrated one.

use std::path::PathBuf;

use super::{config, errors, load};
use crate::config::settings::{
    INTEGRATED_BURST_BYTES, INTEGRATED_BYTES_PER_TICK, INTEGRATED_WINDOW,
};
use crate::mechanisms::MechanismLimits;
use crate::streaming::{
    DEFAULT_BURST_BYTES, DEFAULT_BYTES_PER_TICK, DEFAULT_WINDOW, Interest, MAX_STREAMING_RADIUS,
};
use crate::world::WorldLimits;

/// The integrated server makes room for its host and `max_lan_guests`, never past
/// `max_players`, which sizes the load queue.
#[test]
fn the_integrated_capacity_is_the_host_and_its_guests_within_max_players() {
    let config = |file: &str| load(Some(file), &[]).unwrap().config;
    assert_eq!(config("()").integrated_max_clients(), 5);
    assert_eq!(config("(max_lan_guests: 0)").integrated_max_clients(), 1);
    assert_eq!(
        config("(max_players: 2, max_lan_guests: 4)").integrated_max_clients(),
        2
    );
}

/// A lowered cylinder and byte budget reach the streaming limits; the burst is at least the
/// per-tick budget.
#[test]
fn lowered_streaming_settings_reach_the_streaming_limits() {
    // The cylinder of a lowered setting.
    let lowered = config(
        Some("(streaming_radius: 4, streaming_half_height: 2, streaming_window: 9)"),
        &[],
    );
    assert_eq!(lowered.interest(), Interest::new(4, 2).unwrap());
    let limits = lowered.streaming_limits();
    assert_eq!(
        (limits.interest, limits.window),
        (Interest::new(4, 2).unwrap(), 9)
    );
    // Dedicated: a view distance request is capped by `streaming_radius` (no explicit cap).
    assert_eq!(limits.max_view_radius, None);
    // The byte budget and the abuse threshold, with their bounds.
    let budget = config(
        Some(
            "(streaming_bytes_per_tick: 1000, streaming_burst_bytes: 5000, \
             streaming_ack_abuse_threshold: 3)",
        ),
        &[],
    );
    let limits = budget.streaming_limits();
    assert_eq!(
        (
            limits.bytes_per_tick,
            limits.burst_bytes,
            limits.ack_abuse_threshold
        ),
        (1000, 5000, 3)
    );
    for (file, expected) in [
        ("(streaming_bytes_per_tick: 0)", "out of range"),
        ("(streaming_bytes_per_tick: 2097153)", "never raise it"),
        ("(streaming_burst_bytes: 16777217)", "never raise it"),
        ("(streaming_ack_abuse_threshold: 0)", "out of range"),
        (
            "(streaming_bytes_per_tick: 5000, streaming_burst_bytes: 4999)",
            "must be at least",
        ),
    ] {
        let errors = load(Some(file), &[]).unwrap_err();
        assert!(errors.to_string().contains(expected), "{file}: {errors}");
    }
    // Below the lower bound that keeps `Interest::drawn` non-empty.
    assert!(load(Some("(streaming_radius: 1)"), &[]).is_err());
}

/// Every world limit, lowered, reaches `WorldLimits`, and every mechanism's its `MechanismLimits`.
#[test]
fn lowered_world_settings_reach_the_world_limits() {
    let lowered = config(
        Some(
            "(generation_tasks_per_tick: 2, generation_max_tasks: 3, \
             generation_results_per_tick: 4, generation_threads: 7, \
             chunk_unload_delay_ticks: 5, max_modified_chunks: 6, \
             max_modified_chunks_per_client: 6, chunk_load_retry_ticks: 8, \
             chunk_checkpoint_edits: 9, chunk_checkpoints_per_tick: 10, \
             chunk_checkpoint_age_ticks: 11, max_journal_rows: 1200, \
             max_unload_waits: 13, world_clock_save_interval_ticks: 31, \
             world_clock_runs_when_empty: true, \
             block_updates_per_tick: 14, \
             support_catch_up_per_tick: 15, collapse_max_cells: 16, \
             fluid_updates_per_tick: 17, fluid_updates_per_chunk_per_tick: 18, \
             fluid_borders_per_tick: 19, scheduled_changes_per_tick: 20, \
             scheduled_changes_per_chunk_per_tick: 21, max_scheduled_per_chunk: 22, \
             revert_retry_ticks: 23, fall_max_column_cells: 24, fall_max_distance: 25, \
             fall_retry_ticks: 26, push_retry_ticks: 27, responses_per_tick: 28, \
             responses_per_chunk_per_tick: 29, max_response_chain: 30, \
             timed_changes_per_tick: 32, timed_changes_per_chunk_per_tick: 33, \
             timed_checks_per_tick: 34, spread_changes_per_tick: 35, \
             spread_changes_per_chunk_per_tick: 36, spread_checks_per_tick: 37, \
             max_spreads_per_chunk: 38, max_waiting_fluid_borders: 39, \
             signal_cells_per_tick: 40, signal_network_max_cells: 41, \
             structure_cells_per_tick: 42, fluid_moves_per_tick: 43)",
        ),
        &[],
    );
    assert_eq!(
        lowered.world_limits(),
        WorldLimits {
            generation_tasks_per_tick: 2,
            generation_max_tasks: 3,
            generation_results_per_tick: 4,
            generation_threads: 7,
            unload_delay_ticks: 5,
            max_modified_chunks: 6,
            max_modified_chunks_per_client: 6,
            load_retry_ticks: 8,
            checkpoint_edits: 9,
            checkpoints_per_tick: 10,
            checkpoint_age_ticks: 11,
            max_journal_rows: 1200,
            max_unload_waits: 13,
            world_clock_save_interval_ticks: 31,
            world_clock_runs_when_empty: true,
        }
    );
    assert_eq!(
        lowered.mechanism_limits(),
        MechanismLimits {
            block_updates_per_tick: 14,
            support_catch_up_per_tick: 15,
            collapse_max_cells: 16,
            flow: crate::mechanisms::FlowBudget {
                updates: 17,
                per_chunk: 18,
                borders: 19,
                waiting: 39,
            },
            schedule: crate::mechanisms::ScheduleLimits {
                per_tick: 20,
                per_chunk: 21,
                max_per_chunk: 22,
                retry_ticks: 23,
            },
            falls: crate::mechanisms::FallLimits {
                column: 24,
                distance: 25,
                retry_ticks: 26,
            },
            push_retry_ticks: 27,
            responses: crate::mechanisms::ResponseLimits {
                per_tick: 28,
                per_chunk: 29,
                max_chain: 30,
                retry_ticks: 23,
            },
            timed: crate::mechanisms::TimedLimits {
                per_tick: 32,
                per_chunk: 33,
                checks: 34,
                retry_ticks: 23,
            },
            spreads: crate::mechanisms::SpreadLimits {
                per_tick: 35,
                per_chunk: 36,
                checks: 37,
                max_per_chunk: 38,
                retry_ticks: 23,
            },
            signals: crate::mechanisms::SignalLimits {
                per_tick: 40,
                network: 41,
                retry_ticks: 23,
            },
            matches: crate::mechanisms::MatchLimits {
                cells: 42,
                retry_ticks: 23,
            },
            reservoirs: crate::mechanisms::ReservoirLimits {
                moves: 43,
                retry_ticks: 23,
            },
        }
    );
}

/// In single player the link is in memory: the network flow-control limits get the
/// integrated defaults unless set explicitly (a radius of 32 could not fill at the default budget).
/// The dedicated server keeps its defaults.
#[test]
fn the_integrated_flow_limits_are_the_ceilings_unless_set_explicitly() {
    let defaults = config(None, &[]);
    let integrated = defaults.integrated_streaming_limits();
    assert_eq!(integrated.window, INTEGRATED_WINDOW);
    assert_eq!(integrated.bytes_per_tick, INTEGRATED_BYTES_PER_TICK);
    assert_eq!(integrated.burst_bytes, INTEGRATED_BURST_BYTES);
    let dedicated = defaults.streaming_limits();
    assert_eq!(dedicated.window, DEFAULT_WINDOW);
    assert_eq!(dedicated.bytes_per_tick, DEFAULT_BYTES_PER_TICK);
    assert_eq!(dedicated.burst_bytes, DEFAULT_BURST_BYTES);
    let explicit = config(
        Some("(streaming_window: 16, streaming_bytes_per_tick: 65536, streaming_burst_bytes: 131072)"),
        &[],
    )
    .integrated_streaming_limits();
    assert_eq!(explicit.window, 16);
    assert_eq!(explicit.bytes_per_tick, 65536);
    assert_eq!(explicit.burst_bytes, 131072);
}

/// ADR 0014, amendment of 2026-12-10: in single player, the view distance is capped by the
/// code ceiling, not by the default `streaming_radius`; an explicit `streaming_radius` caps
/// it as on a dedicated server. Either way a client that never asked gets `streaming_radius`.
#[test]
fn the_integrated_view_distance_cap_is_the_ceiling_unless_set_explicitly() {
    let defaults = config(None, &[]).integrated_streaming_limits();
    assert_eq!(defaults.max_view_radius, Some(MAX_STREAMING_RADIUS));
    assert_eq!(defaults.interest, Interest::DEFAULT);
    let explicit = config(Some("(streaming_radius: 12)"), &[]).integrated_streaming_limits();
    assert_eq!(explicit.max_view_radius, Some(12));
    assert_eq!(explicit.interest.radius(), 12);
    // Set to the default value, but explicitly: still the owner's choice.
    let same = config(Some("(streaming_radius: 8)"), &[]).integrated_streaming_limits();
    assert_eq!(same.max_view_radius, Some(8));
    // The rest is the dedicated server's.
    let cooldown = config(Some("(view_distance_cooldown_ticks: 7)"), &[]);
    assert_eq!(
        cooldown.integrated_streaming_limits().view_cooldown_ticks,
        7
    );
    assert_eq!(
        cooldown.integrated_streaming_limits().max_view_radius,
        Some(MAX_STREAMING_RADIUS),
        "another field set explicitly does not count"
    );
}

/// The metrics file (ADR 0030, step LT-2a): off by default and for a blank path, a path
/// otherwise; the interval in whole ticks.
#[test]
fn the_metrics_file_is_off_unless_a_path_is_given() {
    let default = config(None, &[]);
    assert_eq!(default.metrics_file_path(), None);
    assert_eq!(default.metrics_interval_ticks(), 30, "one row a second");
    assert_eq!(
        config(Some("(metrics_file: \"  \")"), &[]).metrics_file_path(),
        None
    );
    let set = config(
        Some("(metrics_file: \"runs/load.jsonl\", metrics_interval_ms: 100)"),
        &[],
    );
    assert_eq!(
        set.metrics_file_path(),
        Some(PathBuf::from("runs/load.jsonl"))
    );
    assert_eq!(set.metrics_interval_ticks(), 3);
    let found = errors(Some("(metrics_interval_ms: 99)"), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "metrics_interval_ms");
}

#[test]
fn the_changes_of_the_blocks_that_work_reach_their_limit() {
    let set = config(Some("(works_changes_per_tick: 7)"), &[]);
    assert_eq!(set.works_limits().changes_per_tick, 7);
}

#[test]
fn the_moves_of_blocks_reach_their_limit() {
    let set = config(Some("(moves_per_tick: 9)"), &[]);
    assert_eq!(set.movers_limits().moves_per_tick, 9);
}

/// Each setting of the stacks lying in the world reaches its own limit; no time at all is for ever.
#[test]
fn the_settings_of_lying_stacks_reach_their_limits() {
    let set = config(
        Some(
            "(lying_per_chunk: 20, lying_moved_per_tick: 30, lying_told_radius: 2, \
             lying_lifetime_s: 10, death_drop_lifetime_s: 20)",
        ),
        &[],
    );
    let limits = set.lying_limits();
    assert_eq!((limits.per_chunk, limits.moved_per_tick), (20, 30));
    assert_eq!((limits.told_radius, limits.lifetime), (2, Some(300)));
    assert_eq!(limits.death_lifetime, Some(600));
    let ever = config(Some("(lying_lifetime_s: 0)"), &[]);
    assert_eq!(ever.lying_limits().lifetime, None);
}

#[test]
fn how_long_before_a_death_is_told_reaches_its_limit() {
    let of = |text: Option<&str>| config(text, &[]).death_recap().ticks;
    assert_eq!(of(None), 900);
    assert_eq!(of(Some("(death_lines_s: 0)")), 0);
}

/// The nearest tick, and none when a blow is to strike the others where they are.
#[test]
fn how_far_a_blow_puts_the_others_back_reaches_its_limit() {
    let of = |ms: u32| {
        let text = format!("(strike_rewind_ms: {ms})");
        config(Some(&text), &[]).strike_limits().rewind
    };
    assert_eq!([0, 100, 250, 500].map(of), [0, 3, 8, 15]);
}

#[test]
fn the_settings_of_the_realms_reach_their_limits() {
    let text = "(realms_open_most: 3, realms_opening_at_once: 4, realm_memory_mib: 30, \
                realm_idle_secs: 7, realm_passage_cooldown_ms: 500, realms_made_per_hour: 9, \
                pack_realms_made_per_hour: 5, player_realms_made_per_hour: 2, \
                realm_may_destroy_items: false)";
    let limits = config(Some(text), &[]).realm_limits();
    assert_eq!((limits.open_most, limits.opening_at_once), (3, 4));
    assert_eq!((limits.chunks_most, limits.idle_ticks), (2048, 7 * 30));
    assert_eq!(limits.passage_cooldown_ticks, 15);
    let made = (limits.made_per_hour, limits.made_per_hour_by_pack);
    assert_eq!((made, limits.may_destroy), ((9, 5), false));
    assert_eq!(limits.made_per_hour_by_player, 2);
    let usual = config(None, &[]).realm_limits();
    assert_eq!(usual, crate::realms::RealmLimits::default());
}

/// Each setting of the creatures reaches its own limit; none stops where a client still sees it.
#[test]
fn the_settings_of_the_creatures_reach_their_limits() {
    let of = |told: u32, alive: u32| {
        let text = format!(
            "(creatures_most: 20, creatures_moved_per_tick: 30, creatures_told_radius: {told}, \
             creatures_alive_radius: {alive})"
        );
        config(Some(&text), &[]).creature_limits()
    };
    let limits = of(2, 7);
    assert_eq!((limits.most, limits.moved_per_tick), (20, 30));
    assert_eq!((limits.told_radius, limits.alive_radius), (2, 7));
    assert_eq!(of(6, 3).alive_radius, 7);
    let ways = config(
        Some(
            "(creature_ways_per_tick: 3, creature_way_places: 500, creature_way_threads: 2, \
             creature_save_interval_ticks: 90, creature_groups_per_100_pieces: 70, \
             creatures_strike_players: false, creatures_change_blocks: false)",
        ),
        &[],
    );
    let limits = ways.creature_limits();
    assert_eq!((limits.ways_per_tick, limits.way_places), (3, 500));
    assert_eq!((limits.way_threads, limits.save_interval), (2, 90));
    assert_eq!((limits.land_groups, limits.strike_players), (70, false));
    assert!(!limits.change_blocks);
    assert!(of(2, 7).strike_players && of(2, 7).change_blocks);
}

/// Each rule is listed where the operator reads of them, and one there is not is refused.
#[test]
fn realms_may_be_kept_from_changing_rules() {
    use game_content::modes::RuleSet;

    let template = crate::config::ServerConfig::template().unwrap();
    for rule in RuleSet::known() {
        assert!(template.contains(rule), "{rule}");
    }
    let set = config(Some("(realm_modes_never: [\"fly\", \"catalogue\"])"), &[]);
    let never = set.realm_limits().modes_never;
    assert_eq!(
        Some(never),
        (RuleSet::NONE.and("catalogue")).and_then(|set| set.and("fly"))
    );
    assert_eq!(config(None, &[]).realm_limits().modes_never, RuleSet::NONE);
    let found = errors(Some("(realm_modes_never: [\"fly\", \"flying\"])"), &[]);
    let fields: Vec<_> = found.iter().map(|(field, _)| field.as_str()).collect();
    assert_eq!(fields, ["realm_modes_never"]);
}

#[test]
fn the_packs_that_guard_the_realms_are_named_by_their_ids() {
    let set = config(Some("(realm_guards: [\"locks\", \"claims\"])"), &[]);
    assert_eq!(set.realm_guards().to_string(), "[locks, claims]");
    let found = errors(Some("(realm_guards: [\"locks\", \"not an id\"])"), &[]);
    let fields: Vec<_> = found.iter().map(|(field, _)| field.as_str()).collect();
    assert_eq!(fields, ["realm_guards"]);
}
