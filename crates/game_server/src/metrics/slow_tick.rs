//! The slow-tick log: a `warn!` when a server tick takes longer than `slow_tick_ms`, with its
//! phases and what it did, at most once per `slow_tick_log_interval_ms` (a server that cannot
//! keep up would otherwise log 30 lines a second). Every slow tick is counted
//! (`ServerMetrics::slow_ticks`), logged or not, and the next warning says how many were not.

use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use bevy::prelude::*;

use super::ServerMetrics;

/// Default `slow_tick_ms`: one and a half times the 33.3 ms tick budget. A tick slightly over
/// budget is caught up by the next updates (more fixed steps, shorter waits); 50 ms is a
/// hitch the players feel. Server setting.
pub const DEFAULT_SLOW_TICK_MS: u32 = 50;
/// Bounds of `slow_tick_ms`.
pub const SLOW_TICK_MS_RANGE: RangeInclusive<u32> = 1..=60_000;
/// Default `slow_tick_log_interval_ms`: at most one warning every 10 s.
pub const DEFAULT_SLOW_TICK_LOG_INTERVAL_MS: u32 = 10_000;
/// Bounds of `slow_tick_log_interval_ms`; 0 logs every slow tick (debugging only).
pub const SLOW_TICK_LOG_INTERVAL_MS_RANGE: RangeInclusive<u32> = 0..=3_600_000;

/// The slow-tick log's settings (`slow_tick_ms`, `slow_tick_log_interval_ms` of
/// `server.ron`, read through `ServerConfig::slow_tick_settings`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlowTickSettings {
    /// A tick longer than this is slow.
    pub threshold: Duration,
    /// At most one warning per this much wall time.
    pub log_interval: Duration,
}

impl Default for SlowTickSettings {
    fn default() -> Self {
        Self {
            threshold: Duration::from_millis(u64::from(DEFAULT_SLOW_TICK_MS)),
            log_interval: Duration::from_millis(u64::from(DEFAULT_SLOW_TICK_LOG_INTERVAL_MS)),
        }
    }
}

/// The rate limit of the slow-tick log.
#[derive(Resource, Default, Debug)]
pub struct SlowTickLog {
    last_warning: Option<Instant>,
    /// Slow ticks since the last warning, not logged.
    suppressed: u64,
    /// Warnings written since start.
    pub warnings: u64,
}

impl SlowTickLog {
    /// A slow tick at `now`: whether to log it (the first, then the first one at least
    /// `interval` after the previous warning). `Some` holds the slow ticks left unlogged since
    /// the previous warning.
    pub fn should_warn(&mut self, now: Instant, interval: Duration) -> Option<u64> {
        let due = self
            .last_warning
            .is_none_or(|last| now.saturating_duration_since(last) >= interval);
        if due {
            self.last_warning = Some(now);
            self.warnings = self.warnings.saturating_add(1);
            Some(std::mem::take(&mut self.suppressed))
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
            None
        }
    }
}

/// Logs `metrics`' tick if it is slow and the rate limit allows it. `metrics` already counts it.
pub(super) fn log_if_slow(
    metrics: &ServerMetrics,
    settings: &SlowTickSettings,
    log: &mut SlowTickLog,
    now: Instant,
) {
    let times = metrics.times;
    if times.total <= settings.threshold {
        return;
    }
    let Some(not_logged) = log.should_warn(now, settings.log_interval) else {
        return;
    };
    let (phase, phase_time) = times.largest_phase();
    let (work, counters) = (metrics.work, &metrics.counters);
    warn!(
        tick = counters.tick,
        tick_ms = ms(times.total),
        threshold_ms = ms(settings.threshold),
        receive_ms = ms(times.receive),
        simulation_ms = ms(times.simulation),
        update_ms = ms(times.update),
        send_ms = ms(times.send),
        fixed_steps = work.fixed_steps,
        chunks_generated = work.chunks_generated,
        chunks_read = work.chunks_read,
        chunks_sent = work.chunks_sent,
        bytes_sent = work.bytes_sent,
        edits = work.edits,
        chunks_generating = counters.chunks_generating,
        chunks_loaded = counters.chunks_loaded,
        clients = counters.clients,
        slow_ticks_not_logged = not_logged,
        "slow server tick: {:.1} ms, mostly {phase} ({:.1} ms)",
        ms(times.total),
        ms(phase_time),
    );
}

/// Milliseconds, for logs and displays.
fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
