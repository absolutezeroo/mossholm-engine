//! When the world's clock is saved (step K7, ADR 0052): with everything a tick stores, so no time
//! stored is ever ahead of it, and alone once it has gone `world_clock_save_interval_ticks`
//! without, so a crash of a server where nothing changes takes no more than that from the world's
//! time. A server that stops saves it as it is.

use crate::world::{WorldClock, WorldLimits};

#[cfg(test)]
mod tests;

/// Default ticks the clock goes without being saved while nothing else is (server setting
/// `world_clock_save_interval_ticks`): thirty seconds, one small write.
pub const DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS: u32 = 30 * game_sim::TICK_HZ;
/// Floor of `world_clock_save_interval_ticks`: a second. An idle server writes no more often.
pub const MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS: u32 = game_sim::TICK_HZ;
/// Code ceiling of `world_clock_save_interval_ticks`: one hour.
pub const MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS: u32 = 3_600 * game_sim::TICK_HZ;

/// The clock at a tick, and how long it may go without being saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClockTurn {
    pub now: u64,
    pub every: u64,
}

impl ClockTurn {
    /// `clock`'s turn: as `limits` says, or at once while the server stops.
    pub(super) fn of(clock: WorldClock, limits: &WorldLimits, stopping: bool) -> Self {
        Self {
            now: clock.ticks(),
            every: if stopping {
                1
            } else {
                u64::from(limits.world_clock_save_interval_ticks())
            },
        }
    }
}

/// What was handed to the writer of the clock, and what is not yet.
#[derive(Debug, Default)]
pub(super) struct ClockSaves {
    /// The latest tick's turn; `None` in a server without a clock (tests).
    turn: Option<ClockTurn>,
    /// The clock of the last batch given one. Before the first, the clock as it was first seen:
    /// what the world was opened with is stored already.
    given: Option<u64>,
}

impl ClockSaves {
    /// A new tick.
    pub(super) fn set_turn(&mut self, turn: Option<ClockTurn>) {
        self.turn = turn;
        if let Some(turn) = turn {
            self.given.get_or_insert(turn.now);
        }
    }

    /// The clock has gone too long without being saved.
    pub(super) fn is_due(&self) -> bool {
        self.turn
            .zip(self.given)
            .is_some_and(|(turn, given)| turn.now.saturating_sub(given) >= turn.every.max(1))
    }

    /// The clock the tick's batch carries: always when it stores something else, else once it is
    /// due.
    pub(super) fn give(&mut self, nothing_else: bool) -> Option<u64> {
        let now = self.turn?.now;
        if nothing_else && !self.is_due() {
            return None;
        }
        self.given = Some(now);
        Some(now)
    }
}
