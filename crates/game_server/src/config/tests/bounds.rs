//! Each setting within its range, and the checks from one setting to another.

use game_content::config::ConfigOrigin;

use super::{PATH, config, errors, load};
use crate::config::settings::file_setting_bounds;
use crate::config::*;
use crate::streaming::DEFAULT_VIEW_BONUS;
use crate::world::{
    MAX_GENERATION_THREADS, MAX_MODIFIED_CHUNKS, MAX_SPAWN_PREGEN_RADIUS,
    integrated_generation_threads,
};

/// The slow-tick log (step D4 of `reports/Debug tooling.md`): both settings from the file
/// only, in milliseconds, bounded; 0 is a valid interval (every slow tick logged), never a
/// valid threshold.
#[test]
fn slow_tick_settings_are_read_from_the_file_and_bounded() {
    use std::time::Duration;

    let loaded = config(
        Some("(slow_tick_ms: 40, slow_tick_log_interval_ms: 0)"),
        &[],
    );
    assert_eq!(loaded.slow_tick_ms.origin, ConfigOrigin::file(PATH));
    assert_eq!(
        loaded.slow_tick_settings(),
        crate::metrics::SlowTickSettings {
            threshold: Duration::from_millis(40),
            log_interval: Duration::ZERO,
        }
    );
    for (text, field) in [
        ("(slow_tick_ms: 0)", "slow_tick_ms"),
        ("(slow_tick_ms: 60001)", "slow_tick_ms"),
        (
            "(slow_tick_log_interval_ms: 3600001)",
            "slow_tick_log_interval_ms",
        ),
    ] {
        let found = errors(Some(text), &[]);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert_eq!(found[0].0, field, "{text}");
    }
    // Not a `u32`: a parse error, never a wrapped value.
    assert_eq!(errors(Some("(slow_tick_ms: -1)"), &[]).len(), 1);
    // In the start-up summary.
    let summary = loaded.to_string();
    assert!(summary.contains("slow_tick_ms = 40"), "{summary}");
    assert!(
        summary.contains("slow_tick_log_interval_ms = 0"),
        "{summary}"
    );
}

/// What a failing system does to the server: from the file only, bounded; 0 is valid for both
/// (never stop, log everything).
#[test]
fn failure_settings_are_read_from_the_file_and_bounded() {
    use std::time::Duration;

    let loaded = config(
        Some("(failed_system_stop_ticks: 0, failed_system_log_interval_ms: 250)"),
        &[],
    );
    assert_eq!(
        loaded.failure_settings(),
        crate::failures::FailureSettings {
            stop_ticks: 0,
            log_interval: Duration::from_millis(250),
        }
    );
    for (text, field) in [
        (
            "(failed_system_stop_ticks: 108001)",
            "failed_system_stop_ticks",
        ),
        (
            "(failed_system_log_interval_ms: 3600001)",
            "failed_system_log_interval_ms",
        ),
    ] {
        let found = errors(Some(text), &[]);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert_eq!(found[0].0, field, "{text}");
    }
}

/// The final save's budget (`shutdown::run`): file only, bounded, and the close reserve is
/// always less than the whole timeout.
#[test]
fn shutdown_settings_are_read_from_the_file_and_the_reserve_fits_the_timeout() {
    use std::time::Duration;

    let loaded = config(
        Some("(shutdown_save_timeout_ms: 2500, shutdown_close_reserve_ms: 300)"),
        &[],
    );
    assert_eq!(
        loaded.shutdown_settings(),
        crate::shutdown::ShutdownSettings {
            save_timeout: Duration::from_millis(2500),
            close_reserve: Duration::from_millis(300),
        }
    );
    assert_eq!(
        config(None, &[]).shutdown_settings(),
        crate::shutdown::ShutdownSettings::default()
    );
    for (text, field) in [
        ("(shutdown_save_timeout_ms: 99)", "shutdown_save_timeout_ms"),
        (
            "(shutdown_save_timeout_ms: 60001)",
            "shutdown_save_timeout_ms",
        ),
        (
            "(shutdown_close_reserve_ms: 10001)",
            "shutdown_close_reserve_ms",
        ),
        (
            "(shutdown_save_timeout_ms: 400, shutdown_close_reserve_ms: 400)",
            "shutdown_close_reserve_ms",
        ),
        (
            "(shutdown_save_timeout_ms: 400, shutdown_close_reserve_ms: 301)",
            "shutdown_close_reserve_ms",
        ),
    ] {
        let found = errors(Some(text), &[]);
        assert!(found.iter().any(|e| e.0 == field), "{text}: {found:?}");
    }
}

/// Every acquire in flight may queue a load: the queue holds at least `generation_max_tasks`.
#[test]
fn the_database_queue_holds_every_acquire_and_join_in_flight() {
    // Step S4c-5c: the chunk acquires and one player load per player share the queue, and the
    // far view's builds and stored row reads (ADR 0046: 2 x `far_max_build_tasks`, 32).
    let found = errors(
        Some("(generation_max_tasks: 200, max_players: 8, db_queue_capacity: 271)"),
        &[],
    );
    assert!(
        found.iter().any(|e| e.0 == "db_queue_capacity"),
        "{found:?}"
    );
    assert!(
        load(
            Some("(generation_max_tasks: 200, max_players: 8, db_queue_capacity: 272)"),
            &[]
        )
        .is_ok()
    );
}

#[test]
fn max_fly_speed_is_read_from_the_file_and_bounded_by_the_level_table() {
    use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};
    let fast = config(Some("(allow_flight: true, max_fly_speed: 6)"), &[]);
    assert_eq!(fast.max_fly_speed.origin, ConfigOrigin::file(PATH));
    assert_eq!(fast.default_role_flight().max_fly_speed, FLY_SPEED_MAX);
    let slow = config(Some(&format!("(max_fly_speed: {FLY_SPEED_MIN})")), &[]);
    assert_eq!(slow.default_role_flight().max_fly_speed, FLY_SPEED_MIN);
    assert!(!slow.default_role_flight().fly, "allow_flight unset");
    // Outside the table: refused, never clamped silently.
    for level in [FLY_SPEED_MAX + 1, FLY_SPEED_MIN - 1, i8::MAX] {
        let text = format!("(max_fly_speed: {level})");
        let found = errors(Some(&text), &[]);
        assert_eq!(found.len(), 1, "{level}: {found:?}");
        assert_eq!(found[0].0, "max_fly_speed");
    }
    // Not an `i8`: a parse error, not a wrapped value.
    assert_eq!(errors(Some("(max_fly_speed: 300)"), &[]).len(), 1);
}

/// Every bounded file-only setting, driven by the settings table: its minimum and its maximum
/// load, and one past either is refused, naming the setting (past a code ceiling: "never
/// raise it"). One below a minimum of 0 is negative, which an unsigned setting does not even
/// read (a parse error).
#[test]
fn every_bounded_file_setting_accepts_its_range_and_refuses_one_past_it() {
    let bounds = file_setting_bounds();
    assert!(
        bounds.len() >= 30,
        "the table lost its bounds: {}",
        bounds.len()
    );
    let bound = |field: &str| {
        bounds
            .iter()
            .find(|b| b.field == field)
            .unwrap_or_else(|| panic!("{field} is not a bounded setting"))
    };
    // The settings checked against one another, set so that only the bounds of the setting
    // under test can fail, wherever it is in its range.
    let context = [
        (
            "streaming_bytes_per_tick",
            bound("streaming_bytes_per_tick").min,
        ),
        ("streaming_burst_bytes", bound("streaming_burst_bytes").max),
        ("max_modified_chunks", bound("max_modified_chunks").max),
        (
            "max_modified_chunks_per_client",
            bound("max_modified_chunks_per_client").min,
        ),
        (
            "shutdown_save_timeout_ms",
            bound("shutdown_save_timeout_ms").max,
        ),
        (
            "shutdown_close_reserve_ms",
            bound("shutdown_close_reserve_ms").min,
        ),
        ("generation_max_tasks", bound("generation_max_tasks").min),
        // With the queue's floor (`generation_max_tasks + max_players`, step S4c-5c, plus two
        // far view loads per far build task, ADR 0046).
        ("max_players", 1),
        ("far_max_build_tasks", bound("far_max_build_tasks").min),
        ("db_queue_capacity", bound("db_queue_capacity").max),
    ];
    let file = |field: &str, value: i64| {
        let mut text = format!("({field}: {value}");
        for (other, other_value) in context {
            if other != field {
                text.push_str(&format!(", {other}: {other_value}"));
            }
        }
        text.push(')');
        text
    };
    let refused = |text: &str| -> Vec<game_content::config::ConfigError> {
        load(Some(text), &[]).unwrap_err().as_slice().to_vec()
    };
    for b in &bounds {
        for value in [b.min, b.max] {
            let text = file(b.field, value);
            if let Err(errors) = load(Some(&text), &[]) {
                panic!("{text}: {errors}");
            }
        }
        let above = file(b.field, b.max + 1);
        let expected = if b.ceiling {
            "never raise it"
        } else {
            "out of range"
        };
        let found = refused(&above);
        assert!(
            found
                .iter()
                .any(|e| e.field == b.field && e.message.contains(expected)),
            "{above}: {found:?}"
        );
        let below = file(b.field, b.min - 1);
        let found = refused(&below);
        if b.min > 0 {
            assert!(
                found
                    .iter()
                    .any(|e| e.field == b.field && e.message.contains("out of range")),
                "{below}: {found:?}"
            );
        } else {
            assert!(!found.is_empty(), "{below}");
        }
    }
}

/// The ceilings written by hand (fields an environment variable may set, or outside the
/// table): the code constant may be lowered, never raised.
#[test]
fn a_setting_may_lower_a_ceiling_never_raise_it() {
    let at = |field: &str, value: i64| format!("({field}: {value})");
    let ceiling = MAX_PLAYERS as i64;
    // The database queue holds a request per player (a `load_test` build's ceiling needs more
    // than the default).
    let at_ceiling = format!("(max_players: {ceiling}, db_queue_capacity: 65536)");
    assert!(load(Some(&at_ceiling), &[]).is_ok());
    assert!(load(Some(&at("max_players", 2)), &[]).is_ok());
    let errors = load(Some(&at("max_players", ceiling + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    let errors = load(Some(&at("max_players", 0)), &[]).unwrap_err();
    assert!(errors.to_string().contains("out of range"), "{errors}");
    // The spawn area may be a single chunk, not more than the ceiling.
    let at_zero = config(Some("(spawn_pregen_radius: 0)"), &[]);
    assert_eq!(at_zero.spawn_pregen_radius.value, 0);
    assert!(
        load(
            Some(&at(
                "spawn_pregen_radius",
                i64::from(MAX_SPAWN_PREGEN_RADIUS)
            )),
            &[]
        )
        .is_ok()
    );
    let errors = load(
        Some(&at(
            "spawn_pregen_radius",
            i64::from(MAX_SPAWN_PREGEN_RADIUS) + 1,
        )),
        &[],
    )
    .unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(load(Some("(spawn_pregen_radius: -1)"), &[]).is_err());
}

/// The generation pool: 0 is automatic (the default), any count up to the ceiling.
#[test]
fn generation_threads_are_automatic_at_zero_and_capped() {
    let ceiling = MAX_GENERATION_THREADS;
    for threads in [0, 1, ceiling] {
        let loaded = config(Some(&format!("(generation_threads: {threads})")), &[]);
        assert_eq!(loaded.world_limits().generation_threads, threads);
        let integrated = loaded.integrated_world_limits().generation_threads;
        if threads == 0 {
            let cores = bevy::tasks::available_parallelism();
            assert_eq!(integrated, integrated_generation_threads(cores));
        } else {
            assert_eq!(integrated, threads, "what the file says");
        }
    }
    let errors = load(Some(&format!("(generation_threads: {})", ceiling + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(load(Some("(generation_threads: -1)"), &[]).is_err());
}

/// The modified chunks caps: the quota is at most the global cap, and an unset quota follows
/// a lowered cap.
#[test]
fn the_modified_chunks_quota_is_at_most_the_global_cap() {
    let max = MAX_MODIFIED_CHUNKS;
    assert!(load(Some(&format!("(max_modified_chunks: {max})")), &[]).is_ok());
    let errors = load(Some(&format!("(max_modified_chunks: {})", max + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    let lowered = config(Some("(max_modified_chunks: 2)"), &[]);
    assert_eq!(
        lowered.max_modified_chunks_per_client.value, 2,
        "an unset quota follows the lowered cap"
    );
    let errors = load(
        Some("(max_modified_chunks: 2, max_modified_chunks_per_client: 3)"),
        &[],
    )
    .unwrap_err();
    assert!(
        errors
            .to_string()
            .contains("max_modified_chunks_per_client")
            && errors.to_string().contains("at most that"),
        "{errors}"
    );
    let caps = config(
        Some("(max_modified_chunks: 2, max_modified_chunks_per_client: 1)"),
        &[],
    )
    .world_limits()
    .modified_caps();
    assert_eq!((caps.global, caps.per_client), (2, 1));
    assert!(load(Some("(max_modified_chunks_per_client: 0)"), &[]).is_err());
}

/// The view bonus of the send order: default 50, 0 to 90, the same for both servers.
#[test]
fn the_streaming_view_bonus_is_bounded() {
    assert_eq!(
        config(None, &[]).streaming_limits().view_bonus,
        DEFAULT_VIEW_BONUS
    );
    for bonus in [0, 90] {
        let loaded = config(Some(&format!("(streaming_view_bonus: {bonus})")), &[]);
        assert_eq!(loaded.streaming_limits().view_bonus, bonus);
        assert_eq!(loaded.integrated_streaming_limits().view_bonus, bonus);
    }
    let errors = load(Some("(streaming_view_bonus: 91)"), &[]).unwrap_err();
    assert!(
        errors.to_string().contains("streaming_view_bonus"),
        "{errors}"
    );
}

/// The world database settings (ADR 0006 amendment of 2026-12-10): defaults, the file's
/// values in `DbSettings`, every range error at once.
#[test]
fn database_settings_come_from_the_file_within_their_ranges() {
    let defaults = config(None, &[]).database_settings();
    assert_eq!(defaults, game_persistence::DbSettings::default());
    let set = config(
        Some(
            "(db_full_sync: true, db_checkpoint_interval_secs: 3, db_busy_timeout_ms: 250, \
             db_commit_retry_ms: 1500, db_journal_size_limit_mib: 2, db_read_connections: 4, db_queue_capacity: 80, \
             db_quick_check: false, generation_max_tasks: 62, far_max_build_tasks: 1)",
        ),
        &[],
    )
    .database_settings();
    assert_eq!(
        set,
        game_persistence::DbSettings {
            durability: game_persistence::Durability::Full,
            checkpoint_interval: std::time::Duration::from_secs(3),
            busy_timeout: std::time::Duration::from_millis(250),
            commit_retry: std::time::Duration::from_millis(1_500),
            journal_size_limit: 2 * 1024 * 1024,
            read_connections: 4,
            queue_capacity: 80,
            quick_check: false,
        }
    );
    let fields: Vec<String> = errors(
        Some(
            "(db_checkpoint_interval_secs: 0, db_busy_timeout_ms: 60001, \
             db_commit_retry_ms: 60001, db_journal_size_limit_mib: 0, db_read_connections: 9, db_queue_capacity: 15, \
             generation_max_tasks: 8, max_players: 4, far_max_build_tasks: 1)",
        ),
        &[],
    )
    .into_iter()
    .map(|(field, _)| field)
    .collect();
    assert_eq!(
        fields,
        [
            "db_checkpoint_interval_secs",
            "db_busy_timeout_ms",
            "db_commit_retry_ms",
            "db_journal_size_limit_mib",
            "db_read_connections",
            "db_queue_capacity",
        ]
    );
}

/// A shipped build never lets a `server.ron` past the measured ceiling (ADR 0029); the code
/// constant is the default.
#[cfg(not(feature = "load_test"))]
#[test]
fn a_shipped_build_allows_sixteen_players_at_most() {
    assert_eq!(MAX_PLAYERS, DEFAULT_MAX_PLAYERS);
    assert_eq!(MAX_PLAYERS, 16);
    let errors = load(Some("(max_players: 17)"), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
}

/// A `load_test` build (ADR 0030, step LT-3) takes a thousand bots, still with the database
/// queue's room for each of them, and keeps the shipped default.
#[cfg(feature = "load_test")]
#[test]
fn a_load_test_build_takes_a_thousand_players_with_their_database_queue() {
    assert_eq!(MAX_PLAYERS, LOAD_TEST_MAX_PLAYERS);
    assert_eq!(config(None, &[]).max_players.value, DEFAULT_MAX_PLAYERS);
    let thousand = config(Some("(max_players: 1000, db_queue_capacity: 2048)"), &[]);
    assert_eq!(thousand.max_players.value, 1000);
    // The queue must hold a request per player plus the generation's: refused below.
    let found = errors(Some("(max_players: 1000)"), &[]);
    assert!(
        found.iter().any(|(field, _)| field == "db_queue_capacity"),
        "{found:?}"
    );
    assert!(
        load(
            Some(&format!("(max_players: {})", LOAD_TEST_MAX_PLAYERS + 1)),
            &[]
        )
        .is_err()
    );
}

/// ADR 0032 (step IM-4): the interest radius never passes the drawn terrain. Set past it, the
/// start is refused; left to its default, it follows a lowered `streaming_radius`.
#[test]
fn the_interest_radius_stays_within_the_drawn_terrain() {
    let default = config(None, &[]).interest_limits();
    assert_eq!(
        (
            default.radius,
            default.hysteresis,
            default.crossings_per_tick
        ),
        (4, 1, 256)
    );
    assert_eq!(
        (
            default.max_visible,
            default.swap_margin,
            default.cap_recomputes_per_tick
        ),
        (64, 8, 32)
    );
    let capped = config(
        Some("(interest_max_visible: 5, interest_swap_margin: 0, interest_cap_recomputes_per_tick: 7)"),
        &[],
    )
    .interest_limits();
    assert_eq!(
        (
            capped.max_visible,
            capped.swap_margin,
            capped.cap_recomputes_per_tick
        ),
        (5, 0, 7)
    );
    let lowered = config(Some("(streaming_radius: 4)"), &[]).interest_limits();
    assert_eq!(lowered.radius, 2, "the default follows the drawn radius");
    let set = config(
        Some("(entity_interest_radius: 3, entity_interest_hysteresis: 2, interest_crossings_per_tick: 9)"),
        &[],
    )
    .interest_limits();
    assert_eq!(
        (set.radius, set.hysteresis, set.crossings_per_tick),
        (3, 2, 9)
    );
    let refused = errors(
        Some("(streaming_radius: 4, entity_interest_radius: 3)"),
        &[],
    );
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].0, "entity_interest_radius");
}
