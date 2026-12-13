//! The runner's arithmetic: merging snapshots and the saturation rule.

use super::*;

#[test]
fn snapshots_merge_counters_and_distributions() {
    let mut a = Snapshot::new();
    a.started = 3;
    a.joined = 2;
    a.chunks_received = 40;
    a.join_ms.saturating_record(100);
    let mut b = Snapshot::new();
    b.started = 4;
    b.refused = 1;
    b.chunks_received = 2;
    b.join_ms.saturating_record(300);
    a.merge(&b);
    assert_eq!(
        (a.started, a.joined, a.refused, a.chunks_received),
        (7, 2, 1, 42)
    );
    assert_eq!(a.join_ms.len(), 2);
    assert!(a.join_ms.max() >= 300);
}

#[test]
fn a_run_is_saturated_when_its_threads_fall_a_tick_behind() {
    let tick_us = u64::try_from(TICK_DURATION.as_micros()).unwrap_or(u64::MAX);
    let mut on_time = Snapshot::new();
    for _ in 0..1_000 {
        on_time.lateness_us.saturating_record(200);
    }
    // One late iteration in a thousand is under the 99th percentile.
    on_time.lateness_us.saturating_record(tick_us * 3);
    assert!(!on_time.saturated());
    let mut behind = Snapshot::new();
    for _ in 0..1_000 {
        behind.lateness_us.saturating_record(tick_us * 2);
    }
    assert!(behind.saturated());
}
