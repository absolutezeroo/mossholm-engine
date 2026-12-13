//! Building the client calibrates lightyear's link clock, so the first connection's frame does
//! not pay it (each nextest test is its own process: this one starts uncalibrated).

use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_client::ClientCorePlugin;

#[test]
fn building_the_client_calibrates_the_link_clock() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ClientCorePlugin));
    let started = Instant::now();
    drop(lightyear::prelude::Transport::default());
    let took = started.elapsed();
    // A `Transport` takes microseconds once the clock is calibrated, up to 200 ms before
    // (on a machine whose counter calibrates sooner this cannot fail, never falsely).
    assert!(took < Duration::from_millis(20), "{took:?}");
}
