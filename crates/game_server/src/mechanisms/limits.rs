//! What the block mechanisms may do in a tick and hold, from the server configuration
//! (`ServerConfig::mechanism_limits`).

use bevy::prelude::*;

use super::{
    Bounded, DEFAULT_BLOCK_UPDATES_PER_TICK, DEFAULT_PUSH_RETRY_TICKS,
    DEFAULT_SUPPORT_CATCH_UP_PER_TICK, FallLimits, FlowBudget, MAX_BLOCK_UPDATES_PER_TICK,
    MAX_COLLAPSE_CELLS, MAX_PUSH_RETRY_TICKS, MAX_SUPPORT_CATCH_UP_PER_TICK,
    MIN_BLOCK_UPDATES_PER_TICK, MatchLimits, ReservoirLimits, ResponseLimits, ScheduleLimits,
    SignalLimits, SpreadLimits, TimedLimits,
};

/// The bounds of every block mechanism, from the server configuration. The systems read them
/// [`clamped`](Bounded::clamped).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct MechanismLimits {
    /// Queued block updates checked per tick (`block_updates_per_tick`).
    pub block_updates_per_tick: usize,
    /// Owed support checks judged per tick (`support_catch_up_per_tick`, ADR 0038).
    pub support_catch_up_per_tick: usize,
    /// The most cells one collapse floods (`collapse_max_cells`, ADR 0045): a structure's
    /// own cap may be lower, never higher.
    pub collapse_max_cells: usize,
    /// What the fluids of a tick may do (`fluid_updates_per_tick`,
    /// `fluid_updates_per_chunk_per_tick`, `fluid_borders_per_tick`,
    /// `max_waiting_fluid_borders`, ADR 0047).
    pub flow: FlowBudget,
    /// What the scheduled changes may do and hold (`scheduled_changes_per_tick` and the three
    /// settings after it, ADR 0052).
    pub schedule: ScheduleLimits,
    /// What one fall may do (`fall_max_column_cells`, `fall_max_distance`, `fall_retry_ticks`,
    /// ADR 0045).
    pub falls: FallLimits,
    /// Ticks before a push a player is in the way of is tried again (`push_retry_ticks`, ADR
    /// 0057).
    pub push_retry_ticks: u32,
    /// What the blocks that answer may do (`responses_per_tick`, `responses_per_chunk_per_tick`,
    /// `max_response_chain`, and `revert_retry_ticks` before a change of theirs is tried again, ADR
    /// 0058).
    pub responses: ResponseLimits,
    /// What the blocks that change as time passes may do (`timed_changes_per_tick`,
    /// `timed_changes_per_chunk_per_tick`, `timed_checks_per_tick`, and `revert_retry_ticks` before a
    /// change of theirs is tried again, ADR 0053). What a chunk holds of them and how long it may
    /// have been away are their rules' ([`super::TimedWorld`]).
    pub timed: TimedLimits,
    /// What the blocks that spread may do (`spread_changes_per_tick`,
    /// `spread_changes_per_chunk_per_tick`, `spread_checks_per_tick`, `max_spreads_per_chunk`, and
    /// `revert_retry_ticks` before a change of theirs is tried again, ADR 0060).
    pub spreads: SpreadLimits,
    /// What signals may do (`signal_cells_per_tick`, `signal_network_max_cells`, and
    /// `revert_retry_ticks` before one that could not be written is tried again, ADR 0075).
    pub signals: SignalLimits,
    /// What the cores of structures may do (`structure_cells_per_tick`, and `revert_retry_ticks` before a
    /// change of theirs is tried again, ADR 0094).
    pub matches: MatchLimits,
    /// What the blocks that keep a fluid may do (`fluid_moves_per_tick`, and `revert_retry_ticks` before a
    /// level that could not be shown is tried again, ADR 0098).
    pub reservoirs: ReservoirLimits,
}

impl Default for MechanismLimits {
    fn default() -> Self {
        Self {
            block_updates_per_tick: DEFAULT_BLOCK_UPDATES_PER_TICK,
            support_catch_up_per_tick: DEFAULT_SUPPORT_CATCH_UP_PER_TICK,
            collapse_max_cells: MAX_COLLAPSE_CELLS,
            flow: FlowBudget::default(),
            schedule: ScheduleLimits::default(),
            falls: FallLimits::default(),
            push_retry_ticks: DEFAULT_PUSH_RETRY_TICKS,
            responses: ResponseLimits::default(),
            timed: TimedLimits::default(),
            spreads: SpreadLimits::default(),
            signals: SignalLimits::default(),
            matches: MatchLimits::default(),
            reservoirs: ReservoirLimits::default(),
        }
    }
}

impl Bounded for MechanismLimits {
    fn clamped(self) -> Self {
        // Without `..`: a mechanism more is clamped too.
        let Self {
            block_updates_per_tick,
            support_catch_up_per_tick,
            collapse_max_cells,
            flow,
            schedule,
            falls,
            push_retry_ticks,
            responses,
            timed,
            spreads,
            signals,
            matches,
            reservoirs,
        } = self;
        Self {
            block_updates_per_tick: block_updates_per_tick
                .clamp(MIN_BLOCK_UPDATES_PER_TICK, MAX_BLOCK_UPDATES_PER_TICK),
            support_catch_up_per_tick: support_catch_up_per_tick
                .clamp(1, MAX_SUPPORT_CATCH_UP_PER_TICK),
            collapse_max_cells: collapse_max_cells.clamp(1, MAX_COLLAPSE_CELLS),
            flow: flow.clamped(),
            schedule: schedule.clamped(),
            falls: falls.clamped(),
            push_retry_ticks: push_retry_ticks.clamp(1, MAX_PUSH_RETRY_TICKS),
            responses: responses.clamped(),
            timed: timed.clamped(),
            spreads: spreads.clamped(),
            signals: signals.clamped(),
            matches: matches.clamped(),
            reservoirs: reservoirs.clamped(),
        }
    }
}

impl MechanismLimits {
    /// What the mechanisms may do in one tick, in all the realms together.
    pub(crate) fn of_a_tick(&self) -> TickBudget {
        TickBudget {
            schedule: self.schedule,
            timed: self.timed,
            spreads: self.spreads,
            responses: self.responses,
            senses: self.responses,
            matches: self.matches,
            pours: self.reservoirs,
            shows: self.reservoirs,
            flow: self.flow,
            settle: self.settle_budget(),
            signals: self.signals,
        }
    }

    /// What settling one frame may do.
    pub(crate) fn settle_budget(&self) -> SettleBudget {
        SettleBudget {
            updates: self.block_updates_per_tick,
            catch_up: self.support_catch_up_per_tick,
            falls: self.falls,
            push_retry_ticks: self.push_retry_ticks,
        }
    }
}

/// What is left of a tick to each mechanism, which takes off it what it does: a realm settled after another has the
/// rest, so that their number multiplies nothing (ADR 0109).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TickBudget {
    pub schedule: ScheduleLimits,
    pub timed: TimedLimits,
    pub spreads: SpreadLimits,
    pub responses: ResponseLimits,
    /// Of the blocks that count, which have as much as those that answer.
    pub senses: ResponseLimits,
    pub matches: MatchLimits,
    /// Of the blocks that move a fluid.
    pub pours: ReservoirLimits,
    /// Of those that show what they hold, which have as much.
    pub shows: ReservoirLimits,
    pub flow: FlowBudget,
    pub settle: SettleBudget,
    pub signals: SignalLimits,
}

/// What settling one frame may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SettleBudget {
    /// Queued cells judged (`block_updates_per_tick`).
    pub updates: usize,
    /// Cells owed by chunks that loaded, judged after them (`support_catch_up_per_tick`).
    pub catch_up: usize,
    /// What each fall may do.
    pub falls: FallLimits,
    /// Ticks before a push a player is in the way of is tried again (`push_retry_ticks`).
    pub push_retry_ticks: u32,
}

#[cfg(test)]
mod tests;
