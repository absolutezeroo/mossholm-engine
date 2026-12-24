//! Every limit is clamped to its bounds when read.

use super::super::integrated_generation_threads;
use super::*;

#[test]
fn generation_threads_default_to_a_share_of_the_cores() {
    for (cores, dedicated, integrated) in [
        (0, 1, 1),
        (1, 1, 1),
        (7, 3, 1),
        (8, 4, 2),
        (16, 8, 4),
        (1024, MAX_GENERATION_THREADS, MAX_GENERATION_THREADS),
    ] {
        assert_eq!(auto_generation_threads(cores), dedicated);
        assert_eq!(integrated_generation_threads(cores), integrated);
    }
    let limits = |generation_threads| WorldLimits {
        generation_threads,
        ..WorldLimits::default()
    };
    assert_eq!(
        limits(AUTO_GENERATION_THREADS).generation_threads(),
        auto_generation_threads(bevy::tasks::available_parallelism())
    );
    assert_eq!(limits(5).generation_threads(), 5);
    assert_eq!(
        limits(usize::MAX).generation_threads(),
        MAX_GENERATION_THREADS,
        "clamped when read"
    );
}

#[test]
fn the_clocks_interval_is_clamped_when_read() {
    let read = |ticks| {
        WorldLimits {
            world_clock_save_interval_ticks: ticks,
            ..WorldLimits::default()
        }
        .world_clock_save_interval_ticks()
    };
    assert_eq!(read(0), MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS);
    assert_eq!(read(u32::MAX), MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS);
    assert_eq!(
        WorldLimits::default().world_clock_save_interval_ticks(),
        DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS
    );
}

/// The checkpoint scheduler's settings are clamped to their bounds when read.
#[test]
fn checkpoint_settings_are_clamped_when_read() {
    let limits = |budget, age, rows| WorldLimits {
        checkpoints_per_tick: budget,
        checkpoint_age_ticks: age,
        max_journal_rows: rows,
        max_unload_waits: budget,
        ..WorldLimits::default()
    };
    let low = limits(0, 0, 0);
    assert_eq!(low.max_unload_waits(), 1);
    assert_eq!(
        limits(usize::MAX, 0, 0).max_unload_waits(),
        MAX_UNLOAD_WAITS
    );
    assert_eq!(
        WorldLimits::default().max_unload_waits(),
        DEFAULT_MAX_UNLOAD_WAITS
    );
    assert_eq!(
        (
            low.checkpoints_per_tick(),
            low.checkpoint_age_ticks(),
            low.max_journal_rows()
        ),
        (1, 1, MIN_JOURNAL_ROWS)
    );
    let high = limits(usize::MAX, u32::MAX, usize::MAX);
    assert_eq!(
        (
            high.checkpoints_per_tick(),
            high.checkpoint_age_ticks(),
            high.max_journal_rows()
        ),
        (
            MAX_CHECKPOINTS_PER_TICK,
            MAX_CHECKPOINT_AGE_TICKS,
            MAX_JOURNAL_ROWS_TOTAL
        )
    );
    let default = WorldLimits::default();
    assert_eq!(
        (
            default.checkpoints_per_tick(),
            default.checkpoint_age_ticks(),
            default.max_journal_rows()
        ),
        (
            DEFAULT_CHECKPOINTS_PER_TICK,
            DEFAULT_CHECKPOINT_AGE_TICKS,
            DEFAULT_MAX_JOURNAL_ROWS
        )
    );
}
