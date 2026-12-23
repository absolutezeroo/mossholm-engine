//! The world's clock counts the fixed steps, is the step's own for all it runs, stands still with
//! the simulation, and stops at its end instead of starting again.

use std::time::Duration;

use bevy::time::TimeUpdateStrategy;

use super::*;

const STEP: Duration = Duration::from_millis(20);

/// An app of one fixed step a frame, from its second frame on.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin))
        .insert_resource(Time::<Fixed>::from_duration(STEP))
        .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app.finish();
    app.cleanup();
    app
}

/// What each fixed step read of the clock.
#[derive(Resource, Default)]
struct Read(Vec<u64>);

#[test]
fn every_fixed_step_reads_its_own_time() {
    let mut app = app();
    app.init_resource::<Read>()
        .insert_resource(WorldClock::at(100))
        .add_systems(
            FixedUpdate,
            |clock: Res<'_, WorldClock>, mut read: ResMut<'_, Read>| read.0.push(clock.ticks()),
        );
    while app.world().resource::<Read>().0.len() < 5 {
        app.update();
    }
    // Three steps in one frame: a slow one is caught up.
    app.insert_resource(TimeUpdateStrategy::ManualDuration(STEP * 3));
    app.update();
    let read = &app.world().resource::<Read>().0;
    assert_eq!(*read, (101..=108).collect::<Vec<u64>>());
    assert_eq!(app.world().resource::<WorldClock>().ticks(), 108);
}

#[test]
fn a_paused_world_does_not_age() {
    let mut app = app();
    while app.world().resource::<WorldClock>().ticks() < 2 {
        app.update();
    }
    app.world_mut().resource_mut::<Time<Virtual>>().pause();
    let paused = *app.world().resource::<WorldClock>();
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(*app.world().resource::<WorldClock>(), paused);
    app.world_mut().resource_mut::<Time<Virtual>>().unpause();
    app.update();
    app.update();
    assert!(*app.world().resource::<WorldClock>() > paused);
}

#[test]
fn the_clock_stops_at_its_end() {
    let mut app = app();
    app.insert_resource(WorldClock::at(MAX_WORLD_CLOCK - 1));
    for _ in 0..6 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<WorldClock>().ticks(),
        MAX_WORLD_CLOCK
    );
}
