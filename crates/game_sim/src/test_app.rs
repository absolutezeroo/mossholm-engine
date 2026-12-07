//! Headless test harness: one `app.update()` = exactly one fixed step.

use bevy::ecs::schedule::ScheduleBuildSettings;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;

use crate::SimPlugin;

/// `MinimalPlugins` + `SimPlugin`, primed so that every following `app.update()` runs
/// `FixedMain` exactly once.
pub(crate) fn sim_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, SimPlugin))
        // Advance virtual time by exactly one timestep per update (Bevy 0.20.1).
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));
    // The first update only records the start instant (zero delta, no fixed step) and runs
    // `Startup`: absorb it here so tests can count steps from zero.
    app.update();
    app
}

/// Same as [`sim_app`], with the `FixedUpdate` systems shuffled by `seed` (within the
/// ordering constraints). A test that fails only here relies on an implicit order.
pub(crate) fn sim_app_shuffled(seed: u64) -> App {
    let mut app = sim_app();
    app.edit_schedule(FixedUpdate, |schedule| {
        schedule.set_build_settings(ScheduleBuildSettings {
            shuffle_seed: Some(seed),
            ..schedule.get_build_settings()
        });
    });
    app
}
