//! What is logged, what ends a streak, and a real app whose system always panics: stopped with an
//! error code, its world saved.

use std::sync::atomic::AtomicBool;

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use game_persistence::{DbSettings, WorldDb};

use super::*;
use crate::shutdown::{ShutdownSettings, run};
use crate::test_support::TempDir;
use crate::world::WorldDatabase;

const EDITS: &str = "system `edits`";

fn at(start: Instant, seconds: u64) -> Instant {
    start + Duration::from_secs(seconds)
}

#[test]
fn a_system_is_logged_once_per_interval_and_every_failure_counted() {
    let mut failures = Failures::new(Duration::from_secs(10));
    let start = Instant::now();
    assert_eq!(failures.failed(EDITS, true, at(start, 0)), Some(0));
    assert_eq!(failures.failed(EDITS, true, at(start, 1)), None);
    assert_eq!(failures.failed(EDITS, true, at(start, 9)), None);
    assert_eq!(
        failures.failed("system `saves`", true, at(start, 9)),
        Some(0),
        "another system has its own line"
    );
    assert_eq!(
        failures.failed(EDITS, true, at(start, 10)),
        Some(2),
        "the next line tells how many were not logged"
    );
    assert_eq!(failures.total, 5);
}

#[test]
fn a_system_that_fails_tick_after_tick_is_found() {
    let mut failures = Failures::new(Duration::ZERO);
    let now = Instant::now();
    for _ in 0..4 {
        // Several times in one tick (the fixed step catching up) is still one tick.
        failures.failed(EDITS, true, now);
        failures.failed(EDITS, true, now);
        assert_eq!(failures.end_tick(5), None);
        // An update without a fixed step does not end the streak.
        assert_eq!(failures.end_tick(5), None);
    }
    failures.failed(EDITS, true, now);
    assert_eq!(failures.end_tick(5), Some(EDITS));
}

#[test]
fn a_system_that_works_again_starts_from_zero() {
    let mut failures = Failures::new(Duration::ZERO);
    let now = Instant::now();
    for _ in 0..3 {
        for _ in 0..4 {
            failures.failed(EDITS, true, now);
            assert_eq!(failures.end_tick(5), None);
        }
        for _ in 0..=QUIET_UPDATES {
            assert_eq!(failures.end_tick(5), None);
        }
    }
}

/// A client can make a library's system panic at every tick (a forged `Pong`): it must not be able
/// to stop the server with it.
#[test]
fn only_our_own_systems_stop_the_server() {
    use bevy::ecs::change_detection::Tick;
    use bevy::utils::prelude::DebugName;

    let system = |name| ErrorContext::System {
        name: DebugName::borrowed(name),
        last_run: Tick::new(0),
    };
    let error = BevyError::error("a test's");
    assert!(stops_the_server(
        &error,
        &system("game_server::edit::systems::settle_edits")
    ));
    assert!(!stops_the_server(
        &error,
        &system("lightyear_sync::ping::plugin::PingPlugin::receive")
    ));
    let command = ErrorContext::Command {
        name: DebugName::borrowed("game_server::session::Leave"),
    };
    assert!(!stops_the_server(&error, &command));
}

/// What Bevy says of a panic in our own system, and of one in a command it queued (where a library's
/// hooks run): the second is the command's. Fails if Bevy says it otherwise.
#[test]
fn a_panic_in_a_queued_command_is_not_our_system_failing() {
    static SEEN: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
    fn record(error: BevyError, context: ErrorContext) {
        let stops = stops_the_server(&error, &context);
        SEEN.lock()
            .unwrap()
            .push((context.name().to_string(), stops));
    }
    fn queues_a_panic(mut commands: Commands<'_, '_>) {
        commands.queue(hook_panics);
    }
    fn hook_panics(_: &mut World) {
        panic!("a library's hook, in this test");
    }

    let mut app = App::new();
    app.set_error_handler(record)
        .add_systems(Update, (always_panics, queues_a_panic));
    app.update();
    let mut seen = SEEN.lock().unwrap().clone();
    seen.sort();
    let of = |name: &str| {
        let found: Vec<_> = seen.iter().filter(|(who, _)| who.contains(name)).collect();
        let [(_, stops)] = found[..] else {
            panic!("{name} once in {seen:?}");
        };
        *stops
    };
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(of("::always_panics"));
    assert!(!of("::hook_panics"));
}

/// An entity gone when its command runs, at every tick for another entity, is no reason to stop;
/// nor is anything when the setting says never.
#[test]
fn commands_and_a_setting_of_zero_never_stop_the_server() {
    let mut failures = Failures::new(Duration::ZERO);
    let now = Instant::now();
    for _ in 0..10 {
        failures.failed("command `despawn`", false, now);
        assert_eq!(failures.end_tick(5), None);
    }
    for _ in 0..10 {
        failures.failed(EDITS, true, now);
        assert_eq!(failures.end_tick(0), None);
    }
}

/// Failed before: the server went on for ever, with one error line a tick.
#[test]
fn a_server_whose_system_always_panics_saves_and_stops_with_an_error() {
    let temp = TempDir::new("failures", "panics");
    let WorldDb { client, writer, .. } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let mut app = App::new();
    app.add_plugins(MinimalPlugins.build().disable::<ScheduleRunnerPlugin>())
        .add_plugins(crate::metrics::plugin)
        .insert_resource(WorldDatabase(client))
        .add_systems(Update, always_panics);
    let settings = FailureSettings {
        stop_ticks: 5,
        log_interval: Duration::from_secs(3_600),
    };
    install(&mut app, settings);
    // Without the stop, the test ends too, by the flag: raised after far more ticks than needed.
    let stop = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let (done, ended) = std::sync::mpsc::channel::<()>();
        let flag = &stop;
        scope.spawn(move || {
            if ended.recv_timeout(Duration::from_secs(30)).is_err() {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
        let outcome = run(app, &stop, ShutdownSettings::default());
        let _ = done.send(());
        outcome
    });
    assert_eq!(outcome.exit, Some(AppExit::error()));
    assert!(outcome.save.saved, "{outcome:?}");
    assert!(total() >= 5, "{} failures counted", total());
    writer.shutdown().unwrap();
}

fn always_panics() {
    panic!("always, in this test");
}
