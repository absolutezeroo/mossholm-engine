//! How many uploads and arrivals a frame takes.

use std::time::Duration;

use crate::terrain::meshing::pacing::next_upload_estimate;
use crate::terrain::meshing::*;

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn pacing(budget_ms: f32, min: usize, max: usize) -> UploadPacing {
    UploadPacing::new(&MeshingSettings {
        upload_budget_ms: budget_ms,
        min_uploads_per_frame: min,
        max_uploads_per_frame: max,
        ..MeshingSettings::default()
    })
}

/// The floor goes through whatever the time, then the budget and the ceiling decide.
#[test]
fn upload_pacing_keeps_the_floor_the_budget_and_the_ceiling() {
    let pacing = pacing(2.0, 2, 5);
    // Floor: even far over budget.
    assert!(pacing.allows(0, ms(50), ms(50)));
    assert!(pacing.allows(1, ms(50), ms(50)));
    assert!(!pacing.allows(2, ms(50), ms(50)));
    // Budget: the next upload must fit, by the estimate.
    assert!(pacing.allows(2, ms(1), Duration::from_micros(990)));
    assert!(!pacing.allows(2, ms(1), Duration::from_micros(1010)));
    // Ceiling: even with time left.
    assert!(pacing.allows(4, Duration::ZERO, Duration::ZERO));
    assert!(!pacing.allows(5, Duration::ZERO, Duration::ZERO));
}

/// Out-of-range settings: no time budget (floor only), a ceiling below the floor raised.
#[test]
fn upload_pacing_survives_bad_settings() {
    for budget in [-1.0, f32::NAN, f32::INFINITY] {
        let pacing = pacing(budget, 3, 10);
        assert!(pacing.allows(2, ms(5), ms(5)), "{budget}: floor");
        assert!(
            !pacing.allows(3, Duration::ZERO, Duration::ZERO),
            "{budget}"
        );
    }
    let pacing = pacing(1.0, 6, 2);
    assert!(
        pacing.allows(5, ms(9), ms(9)),
        "the floor wins over the ceiling"
    );
    assert!(!pacing.allows(6, Duration::ZERO, Duration::ZERO));
}

/// The estimate moves 1/8 of the way to each sample and settles on a steady cost.
#[test]
fn upload_estimate_is_a_moving_average() {
    assert_eq!(next_upload_estimate(Duration::ZERO, ms(8)), ms(1));
    assert_eq!(next_upload_estimate(ms(8), ms(8)), ms(8));
    let mut estimate = Duration::ZERO;
    for _ in 0..100 {
        estimate = next_upload_estimate(estimate, ms(2));
    }
    assert!(ms(2) - estimate < Duration::from_micros(1), "{estimate:?}");
}

/// The floor goes through whatever the time, then the budget decides; unloads also stop at
/// their own ceiling, never below the floor.
#[test]
fn arrival_pacing_keeps_the_floor_the_budget_and_the_unload_ceiling() {
    let pacing = ArrivalPacing::new(&MeshingSettings {
        arrival_budget_ms: 2.0,
        min_arrivals_per_frame: 3,
        max_unloads_per_frame: 5,
        ..MeshingSettings::default()
    });
    assert!(pacing.allows(2, ms(50)), "floor");
    assert!(!pacing.allows(3, ms(2)), "budget spent");
    assert!(pacing.allows(100, ms(1)), "budget left");
    assert!(pacing.allows_unload(2, ms(50)), "floor");
    assert!(pacing.allows_unload(4, ms(1)));
    assert!(!pacing.allows_unload(5, ms(0)), "ceiling");
    assert!(!pacing.allows_unload(3, ms(2)), "budget spent");
    // Bad settings: no time budget, the floor alone (at least one message a frame).
    let bad = ArrivalPacing::new(&MeshingSettings {
        arrival_budget_ms: f32::NAN,
        min_arrivals_per_frame: 0,
        max_unloads_per_frame: 0,
        ..MeshingSettings::default()
    });
    assert!(bad.allows(0, ms(9)));
    assert!(!bad.allows(1, Duration::ZERO));
    assert!(bad.allows_unload(0, ms(9)));
    assert!(!bad.allows_unload(1, Duration::ZERO));
}
