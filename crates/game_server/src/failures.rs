//! What fails in the server's systems: Bevy catches it and the server runs on, so it is counted,
//! logged at most once per interval for each system (a panic also leaves its own line each time, the
//! panic hook's), and a system of ours that keeps failing stops the server in good order (the final
//! save, then an error code). A server whose edits or saves panic at every tick is only alive in
//! appearance.
//!
//! Bevy's error handler is a plain function, called from any thread of the executor, with no access
//! to the world: what it learns goes through one process-wide [`Failures`]. One server runs at a time
//! in a process (the `game` binary's integrated server ends before another starts), and
//! [`install`] starts the count again.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bevy::ecs::error::{BevyError, ErrorContext};
use bevy::log::error;
use bevy::prelude::{App, AppExit, IntoScheduleConfigs as _, MessageWriter, Res, Resource};

use crate::schedule::TickEnd;

/// Default `failed_system_stop_ticks`: 3 s. Something passing is over by then.
pub const DEFAULT_FAILED_SYSTEM_STOP_TICKS: u32 = 90;
/// Bounds of `failed_system_stop_ticks`; 0 never stops the server.
pub const FAILED_SYSTEM_STOP_TICKS_RANGE: RangeInclusive<u32> = 0..=108_000;
/// Default `failed_system_log_interval_ms`: at most one line every 10 s for each system.
pub const DEFAULT_FAILED_SYSTEM_LOG_INTERVAL_MS: u32 = 10_000;
/// Bounds of `failed_system_log_interval_ms`; 0 logs every failure.
pub const FAILED_SYSTEM_LOG_INTERVAL_MS_RANGE: RangeInclusive<u32> = 0..=3_600_000;

/// Updates in a row without a failure that do not end a streak: a system of the fixed step does not
/// run in every update (none when the update came early, several after a late one).
const QUIET_UPDATES: u32 = 2;

/// How Bevy 0.20.1 reports a panic in what a system left to apply after it, under the system's name
/// (`schedule/executor`, `apply_deferred`). Not one in a command: the command queue catches it and
/// reports the command (`world/command_queue.rs`).
const COMMANDS_PANICKED: &str = "Encountered a panic while applying system buffers";

/// What the server does of a system that fails (`failed_system_stop_ticks`,
/// `failed_system_log_interval_ms` of `server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct FailureSettings {
    /// A system that failed in this many ticks, never [`QUIET_UPDATES`] apart by more, stops the
    /// server; 0: never.
    pub stop_ticks: u32,
    /// At most one line per system and per this much wall time.
    pub log_interval: Duration,
}

impl Default for FailureSettings {
    fn default() -> Self {
        Self {
            stop_ticks: DEFAULT_FAILED_SYSTEM_STOP_TICKS,
            log_interval: Duration::from_millis(u64::from(DEFAULT_FAILED_SYSTEM_LOG_INTERVAL_MS)),
        }
    }
}

/// What one system, run condition, command or observer did wrong.
#[derive(Default, Debug)]
struct Failure {
    last_logged: Option<Instant>,
    /// Failures since the last line, not logged.
    unlogged: u64,
    /// It failed since the last [`Failures::end_tick`].
    failed: bool,
    /// Ticks it failed in, and the updates without a failure since the last of them.
    streak: u32,
    quiet: u32,
    /// Failing tick after tick stops the server ([`stops_the_server`]).
    stops: bool,
}

/// Every failure since [`install`], by the name of what failed: as many entries as the code has
/// systems, never one per player or per message.
#[derive(Debug)]
struct Failures {
    by_name: BTreeMap<String, Failure>,
    total: u64,
    log_interval: Duration,
}

impl Failures {
    const fn new(log_interval: Duration) -> Self {
        Self {
            by_name: BTreeMap::new(),
            total: 0,
            log_interval,
        }
    }

    /// One failure of `name` at `now`. `Some` when it is to be logged, with the failures left
    /// unlogged since its last line.
    fn failed(&mut self, name: &str, stops: bool, now: Instant) -> Option<u64> {
        self.total = self.total.saturating_add(1);
        let interval = self.log_interval;
        let failure = self.by_name.entry(name.to_owned()).or_default();
        failure.failed = true;
        failure.stops = stops;
        let due = failure
            .last_logged
            .is_none_or(|last| now.saturating_duration_since(last) >= interval);
        if due {
            failure.last_logged = Some(now);
            Some(std::mem::take(&mut failure.unlogged))
        } else {
            failure.unlogged = failure.unlogged.saturating_add(1);
            None
        }
    }

    /// The tick ends. The name of a system whose streak has now reached `stop_ticks`, if there is
    /// one (never for 0).
    fn end_tick(&mut self, stop_ticks: u32) -> Option<&str> {
        let mut dead = None;
        for (name, failure) in &mut self.by_name {
            if std::mem::take(&mut failure.failed) {
                failure.streak = failure.streak.saturating_add(1);
                failure.quiet = 0;
            } else {
                failure.quiet = failure.quiet.saturating_add(1);
                if failure.quiet > QUIET_UPDATES {
                    failure.streak = 0;
                }
            }
            if failure.stops && stop_ticks > 0 && failure.streak >= stop_ticks {
                dead = dead.or(Some(name.as_str()));
            }
        }
        dead
    }
}

static FAILURES: Mutex<Failures> = Mutex::new(Failures::new(Duration::ZERO));

fn failures() -> MutexGuard<'static, Failures> {
    // Counters only: usable whatever a thread was doing when it panicked.
    FAILURES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Failures since [`install`], logged or not (`metrics::Counters::system_failures`).
pub(crate) fn total() -> u64 {
    failures().total
}

/// Makes `app` count and log what its systems do wrong, and stop when one of them keeps failing.
pub(crate) fn install(app: &mut App, settings: FailureSettings) {
    *failures() = Failures::new(settings.log_interval);
    app.set_error_handler(report)
        .insert_resource(settings)
        .add_systems(
            TickEnd,
            stop_when_a_system_keeps_failing.run_if(crate::shutdown::running),
        );
}

/// Whether what failed, tick after tick, is a reason to stop: one of our own systems, or its run
/// condition. A library's is not, because a client may make it fail at will (lightyear 0.31.0 panics
/// on a `Pong` with a time out of range, ADR 0003), and no client stops the server: its failures are
/// counted and logged. A command or an observer fails for one entity (gone, most often), the next
/// one has nothing to do with it, and it fails under its own name, a panic included (a library's hook on
/// what we despawn, for example). Anything else a system leaves to apply after it fails under the
/// system's name ([`COMMANDS_PANICKED`]).
fn stops_the_server(error: &BevyError, context: &ErrorContext) -> bool {
    matches!(
        context,
        ErrorContext::System { .. } | ErrorContext::RunCondition { .. }
    ) && context.name().starts_with("game_")
        && !error.to_string().contains(COMMANDS_PANICKED)
}

/// Bevy's error handler of the server: an error a system returned, or a panic it caught.
fn report(error: BevyError, context: ErrorContext) {
    let name = format!("{} `{}`", context.kind(), context.name());
    let stops = stops_the_server(&error, &context);
    let logged = failures().failed(&name, stops, Instant::now());
    // Written once the lock is free: an error may write a whole backtrace.
    if let Some(unlogged) = logged {
        error!(unlogged, "Encountered an error in {name}: {error}");
    }
}

fn stop_when_a_system_keeps_failing(
    settings: Res<'_, FailureSettings>,
    mut exit: MessageWriter<'_, AppExit>,
) {
    let dead = failures()
        .end_tick(settings.stop_ticks)
        .map(ToOwned::to_owned);
    if let Some(name) = dead {
        error!(
            ticks = settings.stop_ticks,
            "operator alert: {name} keeps failing; the server saves the world and stops"
        );
        exit.write(AppExit::error());
    }
}
