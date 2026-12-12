//! Tick histograms (ADR 0030, step LT-1): every server tick's wall time, by phase, with its
//! period and its lateness, kept as HdrHistograms so that a run reads as percentiles (p50, p99,
//! p99.9, max), never as an average that hides the rare slow ticks players feel.
//!
//! **Lateness.** The runner (`shutdown::run`) sleeps what is left of `TICK_DURATION` after
//! each update, so a tick is due one `TICK_DURATION` after the previous one started; its
//! lateness is how far past that it starts (`period - TICK_DURATION`, never negative). A slow
//! tick shows twice: in its own work (`Total`) and in the next tick's lateness. Work alone
//! would hide the stall (coordinated omission, `reports/Server load testing with bots.md`).
//! The simulation catches up by running more fixed steps in the next update.
//!
//! Fixed memory (one histogram per phase, values from 1 µs to [`MAX_RECORDED`] at 3
//! significant figures, about 140 KB each) and a constant cost per tick: nothing here grows
//! with the run's length or the players (INV-09, INV-30).

#[cfg(test)]
mod tests;

use std::time::Duration;

use bevy::prelude::*;
use game_sim::TICK_DURATION;
use hdrhistogram::{CreationError, Histogram};

use super::TickTimes;

/// The longest value a histogram holds: a longer one is recorded as this one and counted in
/// [`Percentiles::clamped`], so it never vanishes from the report.
pub const MAX_RECORDED: Duration = Duration::from_secs(60);

/// Decimal digits of precision kept: a value reads back within 0.1 %.
const SIGNIFICANT_FIGURES: u8 = 3;

/// How late a tick started, from the time since the previous tick started: the part of
/// `period` past `TICK_DURATION`.
pub fn lateness(period: Duration) -> Duration {
    period.saturating_sub(TICK_DURATION)
}

/// What one histogram measures: the [`TickTimes`] field of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TickPhase {
    Total,
    Receive,
    Simulation,
    Update,
    Send,
    Replication,
    Period,
    Lateness,
}

impl TickPhase {
    pub const ALL: [Self; 8] = [
        Self::Total,
        Self::Receive,
        Self::Simulation,
        Self::Update,
        Self::Send,
        Self::Replication,
        Self::Period,
        Self::Lateness,
    ];

    /// The name used in logs and reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Total => "total",
            Self::Receive => "receive",
            Self::Simulation => "simulation",
            Self::Update => "update",
            Self::Send => "send",
            Self::Replication => "replication",
            Self::Period => "period",
            Self::Lateness => "lateness",
        }
    }

    /// This phase's value in `times`, or `None` when the tick has none (the first tick has no
    /// previous one, so neither period nor lateness).
    fn value(self, times: &TickTimes) -> Option<Duration> {
        let first = times.period.is_zero();
        match self {
            Self::Total => Some(times.total),
            Self::Receive => Some(times.receive),
            Self::Simulation => Some(times.simulation),
            Self::Update => Some(times.update),
            Self::Send => Some(times.send),
            Self::Replication => Some(times.replication),
            Self::Period => (!first).then_some(times.period),
            Self::Lateness => (!first).then_some(times.lateness),
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// One phase's distribution over a span of ticks. Every field is zero when nothing was
/// recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Percentiles {
    /// Ticks recorded.
    pub samples: u64,
    /// Of those, values past [`MAX_RECORDED`], counted there.
    pub clamped: u64,
    pub p50: Duration,
    pub p99: Duration,
    pub p999: Duration,
    pub max: Duration,
}

/// One histogram per [`TickPhase`], over one span of ticks.
#[derive(Clone, Debug)]
pub struct PhaseHistograms {
    histograms: [Histogram<u64>; TickPhase::ALL.len()],
    clamped: [u64; TickPhase::ALL.len()],
}

impl PhaseHistograms {
    /// Empty histograms. Fails only if the constant bounds were invalid.
    pub fn new() -> Result<Self, CreationError> {
        let max = u64::try_from(MAX_RECORDED.as_micros()).unwrap_or(u64::MAX);
        let one = || Histogram::new_with_bounds(1, max, SIGNIFICANT_FIGURES);
        Ok(Self {
            histograms: [
                one()?,
                one()?,
                one()?,
                one()?,
                one()?,
                one()?,
                one()?,
                one()?,
            ],
            clamped: [0; TickPhase::ALL.len()],
        })
    }

    /// Records one tick: every phase it has a value for.
    pub fn record(&mut self, times: &TickTimes) {
        for phase in TickPhase::ALL {
            let Some(value) = phase.value(times) else {
                continue;
            };
            let index = phase.index();
            if value > MAX_RECORDED {
                self.clamped[index] = self.clamped[index].saturating_add(1);
            }
            let micros = u64::try_from(value.as_micros()).unwrap_or(u64::MAX);
            self.histograms[index].saturating_record(micros);
        }
    }

    /// The distribution of `phase` over the ticks recorded.
    pub fn summary(&self, phase: TickPhase) -> Percentiles {
        let histogram = &self.histograms[phase.index()];
        if histogram.is_empty() {
            return Percentiles::default();
        }
        let at = |quantile: f64| Duration::from_micros(histogram.value_at_quantile(quantile));
        Percentiles {
            samples: histogram.len(),
            clamped: self.clamped[phase.index()],
            p50: at(0.5),
            p99: at(0.99),
            p999: at(0.999),
            max: Duration::from_micros(histogram.max()),
        }
    }

    /// `phase`'s histogram as `[value in µs, count]` pairs, by increasing value, empty buckets
    /// left out: each value is the top of its bucket. Enough to merge spans exactly.
    pub fn recorded(&self, phase: TickPhase) -> Vec<[u64; 2]> {
        self.histograms[phase.index()]
            .iter_recorded()
            .map(|value| [value.value_iterated_to(), value.count_at_value()])
            .collect()
    }

    /// Forgets every tick recorded, keeping the memory.
    pub fn reset(&mut self) {
        for histogram in &mut self.histograms {
            histogram.reset();
        }
        self.clamped = [0; TickPhase::ALL.len()];
    }
}

/// The server's tick histograms, a resource of the server app written by `end_tick` at the
/// end of every tick: one set since the server started, one since the last
/// [`TickHistograms::reset_interval`] (the metrics sink's interval, step LT-2a).
#[derive(Resource, Clone, Debug)]
pub struct TickHistograms {
    since_start: PhaseHistograms,
    interval: PhaseHistograms,
}

impl TickHistograms {
    pub fn new() -> Result<Self, CreationError> {
        Ok(Self {
            since_start: PhaseHistograms::new()?,
            interval: PhaseHistograms::new()?,
        })
    }

    pub fn record(&mut self, times: &TickTimes) {
        self.since_start.record(times);
        self.interval.record(times);
    }

    /// Every tick since the server started.
    pub fn since_start(&self) -> &PhaseHistograms {
        &self.since_start
    }

    /// Every tick since the last [`Self::reset_interval`].
    pub fn interval(&self) -> &PhaseHistograms {
        &self.interval
    }

    /// Starts a new interval.
    pub fn reset_interval(&mut self) {
        self.interval.reset();
    }

    /// One `info` line per phase that matters for a run's verdict: the whole run's ticks.
    pub(crate) fn log_summary(&self) {
        for phase in [
            TickPhase::Total,
            TickPhase::Lateness,
            TickPhase::Replication,
        ] {
            let summary = self.since_start.summary(phase);
            info!(
                phase = phase.name(),
                ticks = summary.samples,
                clamped = summary.clamped,
                p50 = ?summary.p50,
                p99 = ?summary.p99,
                p999 = ?summary.p999,
                max = ?summary.max,
                "server tick distribution since start"
            );
        }
    }
}
