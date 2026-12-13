//! The links' clock calibration (each nextest test runs in its own process, so this one
//! starts uncalibrated).

use std::time::{Duration, Instant};

use super::calibrate_transport_clock;

#[test]
fn once_calibrated_a_new_link_transport_costs_no_calibration() {
    calibrate_transport_clock();
    let started = Instant::now();
    drop(lightyear::prelude::Transport::default());
    let took = started.elapsed();
    // Building a `Transport` takes microseconds; an uncalibrated clock costs up to 200 ms on
    // the first one (on a machine whose counter converges sooner, this test cannot fail, but
    // never fails falsely either: 20 ms is far above a construction).
    assert!(took < Duration::from_millis(20), "{took:?}");
}
