//! Every bound of a mechanism is within its code bounds once clamped, whatever the settings say.

use super::super::*;

/// Every count at `count`, the longest chain at `short`, every delay at `ticks`.
fn all_at(count: usize, short: u16, ticks: u32) -> MechanismLimits {
    MechanismLimits {
        block_updates_per_tick: count,
        support_catch_up_per_tick: count,
        collapse_max_cells: count,
        flow: FlowBudget {
            updates: count,
            per_chunk: count,
            borders: count,
            waiting: count,
        },
        schedule: ScheduleLimits {
            per_tick: count,
            per_chunk: count,
            max_per_chunk: count,
            retry_ticks: ticks,
        },
        falls: FallLimits {
            column: count,
            distance: short,
            retry_ticks: ticks,
        },
        push_retry_ticks: ticks,
        responses: ResponseLimits {
            per_tick: count,
            per_chunk: count,
            max_chain: short,
            retry_ticks: ticks,
        },
        timed: TimedLimits {
            per_tick: count,
            per_chunk: count,
            checks: count,
            retry_ticks: ticks,
        },
        spreads: SpreadLimits {
            per_tick: count,
            per_chunk: count,
            checks: count,
            max_per_chunk: count,
            retry_ticks: ticks,
        },
        signals: SignalLimits {
            per_tick: count,
            network: count,
            retry_ticks: ticks,
        },
        matches: MatchLimits {
            cells: count,
            retry_ticks: ticks,
        },
        reservoirs: ReservoirLimits {
            moves: count,
            retry_ticks: ticks,
        },
    }
}

#[test]
fn the_defaults_are_within_their_bounds() {
    let limits = MechanismLimits::default();
    assert_eq!(limits.clamped(), limits);
}

#[test]
fn a_bound_of_nothing_still_lets_each_mechanism_go_on() {
    let expected = MechanismLimits {
        block_updates_per_tick: MIN_BLOCK_UPDATES_PER_TICK,
        ..all_at(1, 1, 1)
    };
    assert_eq!(all_at(0, 0, 0).clamped(), expected);
}

#[test]
fn no_bound_goes_past_its_ceiling() {
    let expected = MechanismLimits {
        block_updates_per_tick: MAX_BLOCK_UPDATES_PER_TICK,
        support_catch_up_per_tick: MAX_SUPPORT_CATCH_UP_PER_TICK,
        collapse_max_cells: MAX_COLLAPSE_CELLS,
        flow: FlowBudget {
            updates: MAX_FLUID_UPDATES_PER_TICK,
            per_chunk: MAX_FLUID_UPDATES_PER_TICK,
            borders: MAX_FLUID_BORDERS_PER_TICK,
            waiting: MAX_WAITING_FLUID_BORDERS,
        },
        schedule: ScheduleLimits {
            per_tick: MAX_SCHEDULED_CHANGES_PER_TICK,
            per_chunk: MAX_SCHEDULED_CHANGES_PER_TICK,
            max_per_chunk: MAX_SCHEDULED_PER_CHUNK,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
        falls: FallLimits {
            column: MAX_FALL_COLUMN_CELLS,
            distance: MAX_FALL_DISTANCE,
            retry_ticks: MAX_FALL_RETRY_TICKS,
        },
        push_retry_ticks: MAX_PUSH_RETRY_TICKS,
        responses: ResponseLimits {
            per_tick: MAX_RESPONSES_PER_TICK,
            per_chunk: MAX_RESPONSES_PER_TICK,
            max_chain: MAX_RESPONSE_CHAIN,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
        timed: TimedLimits {
            per_tick: MAX_TIMED_CHANGES_PER_TICK,
            per_chunk: MAX_TIMED_CHANGES_PER_TICK,
            checks: MAX_TIMED_CHECKS_PER_TICK,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
        spreads: SpreadLimits {
            per_tick: MAX_SPREAD_CHANGES_PER_TICK,
            per_chunk: MAX_SPREAD_CHANGES_PER_TICK,
            checks: MAX_SPREAD_CHECKS_PER_TICK,
            max_per_chunk: MAX_SPREADS_PER_CHUNK,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
        signals: SignalLimits {
            per_tick: MAX_SIGNAL_CELLS_PER_TICK,
            network: MAX_SIGNAL_NETWORK_MAX_CELLS,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
        matches: MatchLimits {
            cells: MAX_STRUCTURE_CELLS_PER_TICK,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
        reservoirs: ReservoirLimits {
            moves: MAX_FLUID_MOVES_PER_TICK,
            retry_ticks: MAX_REVERT_RETRY_TICKS,
        },
    };
    let most = all_at(usize::MAX, u16::MAX, u32::MAX);
    assert_eq!(most.clamped(), expected);
}
