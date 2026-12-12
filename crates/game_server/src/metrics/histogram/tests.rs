//! The histograms alone, on hand-made tick times: exact counts, percentiles within the
//! histograms' own precision (3 significant figures: a value reads back within 0.1 %).

use std::time::Duration;

use game_sim::TICK_DURATION;

use super::*;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A tick whose phases are all zero, of total `total` and period `period`.
fn tick(total: Duration, period: Duration) -> TickTimes {
    TickTimes {
        total,
        period,
        lateness: lateness(period),
        ..TickTimes::default()
    }
}

/// `got` reads back as `want` at 3 significant figures: within 0.1 % plus one microsecond.
#[track_caller]
fn assert_equivalent(got: Duration, want: Duration) {
    let margin = want / 1000 + Duration::from_micros(1);
    assert!(
        got.abs_diff(want) <= margin,
        "got {got:?}, want {want:?} within {margin:?}"
    );
}

fn histograms() -> PhaseHistograms {
    PhaseHistograms::new().expect("constant bounds are valid")
}

#[test]
fn percentiles_show_the_rare_slow_ticks_a_mean_hides() {
    // 990 ticks of 5 ms and 10 of 80 ms: the mean (5.75 ms) looks fine, the tail does not.
    let mut set = histograms();
    for _ in 0..990 {
        set.record(&tick(ms(5), TICK_DURATION));
    }
    for _ in 0..10 {
        set.record(&tick(ms(80), TICK_DURATION));
    }
    let total = set.summary(TickPhase::Total);
    assert_eq!(total.samples, 1000);
    assert_eq!(total.clamped, 0);
    assert_equivalent(total.p50, ms(5));
    assert_equivalent(total.p99, ms(5));
    assert_equivalent(total.p999, ms(80));
    assert_equivalent(total.max, ms(80));
}

#[test]
fn every_phase_lands_in_its_own_histogram() {
    let times = TickTimes {
        total: ms(30),
        period: ms(41),
        lateness: lateness(ms(41)),
        receive: ms(2),
        simulation: ms(3),
        update: ms(11),
        send: ms(13),
        replication: ms(7),
    };
    let mut set = histograms();
    set.record(&times);
    let want = [
        (TickPhase::Total, ms(30)),
        (TickPhase::Receive, ms(2)),
        (TickPhase::Simulation, ms(3)),
        (TickPhase::Update, ms(11)),
        (TickPhase::Send, ms(13)),
        (TickPhase::Replication, ms(7)),
        (TickPhase::Period, ms(41)),
        (TickPhase::Lateness, ms(41) - TICK_DURATION),
    ];
    assert_eq!(want.len(), TickPhase::ALL.len(), "one row per phase");
    for (phase, value) in want {
        let summary = set.summary(phase);
        assert_eq!(summary.samples, 1, "{phase:?}");
        assert_equivalent(summary.max, value);
    }
}

#[test]
fn lateness_is_how_far_a_tick_starts_past_one_tick_after_the_previous() {
    assert_eq!(lateness(Duration::ZERO), Duration::ZERO);
    assert_eq!(lateness(TICK_DURATION), Duration::ZERO);
    assert_eq!(lateness(TICK_DURATION - ms(1)), Duration::ZERO);
    assert_eq!(lateness(ms(80)), ms(80) - TICK_DURATION);
}

#[test]
fn the_first_tick_has_no_period_nor_lateness() {
    let mut set = histograms();
    set.record(&tick(ms(5), Duration::ZERO));
    assert_eq!(set.summary(TickPhase::Total).samples, 1);
    assert_eq!(set.summary(TickPhase::Period).samples, 0);
    assert_eq!(set.summary(TickPhase::Lateness).samples, 0);
    set.record(&tick(ms(5), TICK_DURATION));
    assert_eq!(set.summary(TickPhase::Period).samples, 1);
    assert_eq!(set.summary(TickPhase::Lateness).samples, 1);
}

#[test]
fn a_tick_past_the_range_is_kept_at_the_top_and_counted() {
    let mut set = histograms();
    set.record(&tick(Duration::from_secs(120), TICK_DURATION));
    set.record(&tick(ms(5), TICK_DURATION));
    let total = set.summary(TickPhase::Total);
    assert_eq!(total.samples, 2);
    assert_eq!(total.clamped, 1);
    assert_equivalent(total.max, MAX_RECORDED);
    assert_eq!(set.summary(TickPhase::Period).clamped, 0);
}

#[test]
fn an_empty_set_reads_zero() {
    let summary = histograms().summary(TickPhase::Lateness);
    assert_eq!(summary, Percentiles::default());
}

#[test]
fn the_interval_starts_again_and_the_run_keeps_counting() {
    let mut histograms = TickHistograms::new().expect("constant bounds are valid");
    for _ in 0..3 {
        histograms.record(&tick(ms(5), TICK_DURATION));
    }
    histograms.reset_interval();
    histograms.record(&tick(Duration::from_secs(120), TICK_DURATION));
    let interval = histograms.interval().summary(TickPhase::Total);
    assert_eq!((interval.samples, interval.clamped), (1, 1));
    let run = histograms.since_start().summary(TickPhase::Total);
    assert_eq!((run.samples, run.clamped), (4, 1));
}
