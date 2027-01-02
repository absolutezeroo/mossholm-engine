//! What the block mechanisms have done and hold, as the metrics read it (`metrics::ServerMetrics`).

use serde::Serialize;

use super::BlockUpdates;

/// The counters of the [`BlockUpdates`] of all the realms together, read once a tick: those that only grow count since the start,
/// the others are now's. Each is written under its own name in the metrics file, which the load tests
/// read: a name never changes.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockCounters {
    /// Block updates: blocks broken for want of a support since start, and
    /// cells waiting in the queue.
    pub blocks_broken: u64,
    pub block_updates_queued: usize,
    /// Support catch-up (ADR 0038): owed checks judged and blocks they broke since start
    /// (flat while the world idles), cells to judge, cells waiting for a chunk to load, and
    /// cells held by the modified-chunk cap.
    pub support_checks: u64,
    pub support_breaks: u64,
    pub support_candidates: usize,
    pub support_waiting: usize,
    pub support_held: usize,
    /// Fluid cells that had their turn and changes they made, since the start; cells waiting
    /// (ADR 0047), borders between chunks waiting, and those left out for want of room since the
    /// start.
    pub fluid_steps: u64,
    pub fluid_changes: u64,
    pub fluid_waiting: usize,
    pub fluid_borders_waiting: usize,
    pub fluid_borders_dropped: u64,
    /// Changes blocks were owed made since the start (ADR 0052) and times one was put off (a
    /// player in the way, no room to save it) or dropped, its cell holding another state by then;
    /// those pending.
    pub scheduled_made: u64,
    pub scheduled_put_off: u64,
    pub scheduled_stale: u64,
    pub scheduled_waiting: usize,
    /// Falls made since the start (ADR 0045), the blocks they brought down and those of them
    /// that broke; falls put off for a player in the way, and for want of room to save them;
    /// blocks whose turn is to come.
    pub falls_made: u64,
    pub falls_cells: u64,
    pub falls_broken: u64,
    pub falls_put_off: u64,
    pub falls_refused: u64,
    pub falls_waiting: usize,
    /// Pushes made since the start (ADR 0057), the blocks they moved and those they broke; pushes
    /// put off for a player in the way, and for want of room to save them; blocks stopped that
    /// are not remembered; blocks that push whose turn is to come, and those stopped now.
    pub pushes_made: u64,
    pub pushes_moved: u64,
    pub pushes_broken: u64,
    pub pushes_put_off: u64,
    pub pushes_refused: u64,
    pub pushes_forgotten: u64,
    pub pushes_waiting: usize,
    pub pushes_stopped: usize,
    /// Rules blocks ran since the start (ADR 0058), and the words they told; changes put off for a
    /// player in the way or for want of room; events lost past the queue's bound, and past the
    /// longest chain; events waiting to be judged.
    pub responses_made: u64,
    pub responses_told: u64,
    pub responses_put_off: u64,
    pub responses_dropped: u64,
    pub responses_ended: u64,
    pub responses_waiting: usize,
    /// Stages blocks came to since the start as time passed (ADR 0053), and those they came to before
    /// their chunk did; how fast they go judged; changes put off for a player in the way or a part not
    /// loaded; blocks left as they are past what their chunk may hold; stored times ahead of the
    /// world's clock, taken as now; blocks something is kept of, and chunks with some to judge.
    pub timed_made: u64,
    pub timed_caught_up: u64,
    pub timed_checks: u64,
    pub timed_put_off: u64,
    pub timed_dormant: u64,
    pub timed_ahead: u64,
    pub timed_waiting: usize,
    pub timed_checking: usize,
    /// Cells taken by the blocks around them since the start (ADR 0060), and cells judged; changes put
    /// off for a player in the way; cells left as they are past what may wait; cells that wait, and
    /// chunks with some to judge.
    pub spreads_made: u64,
    pub spreads_checks: u64,
    pub spreads_put_off: u64,
    pub spreads_dropped: u64,
    pub spreads_waiting: usize,
    pub spreads_checking: usize,
    /// Networks of signals worked out since the start (ADR 0075), the carriers looked at for that and
    /// those that changed; networks put off for want of room, changes left as they are for a network too
    /// large, and carriers past what may wait; carriers that wait for their turn, and those that wait
    /// for a chunk or for a change of a network too large.
    pub signals_made: u64,
    pub signals_looked: u64,
    pub signals_written: u64,
    pub signals_put_off: u64,
    pub signals_refused: u64,
    pub signals_dropped: u64,
    pub signals_waiting: usize,
    pub signals_parked: usize,
    /// Blocks changed since the start for what they count around them; changes put off for a player in the
    /// way or for want of room; blocks that count nothing, past what a chunk may have; those that have to
    /// count, now or later.
    pub senses_made: u64,
    pub senses_put_off: u64,
    pub senses_dropped: u64,
    pub senses_waiting: usize,
    /// Cores changed since the start as their structure came or went (ADR 0094), and the cells looked at
    /// for that; changes put off for a player in the way or for want of room; cores that do not look, past
    /// what a chunk may have; those that have to look, now or later.
    pub matches_made: u64,
    pub matches_looked: u64,
    pub matches_put_off: u64,
    pub matches_dropped: u64,
    pub matches_waiting: usize,
    /// Stacks moved by blocks since the start (ADR 0095), and looks that moved none; blocks that move
    /// nothing, past what a chunk may have; those with something to do, now or later.
    pub movers_made: u64,
    pub movers_idle: u64,
    pub movers_dropped: u64,
    pub movers_waiting: usize,
    /// Moves of fluid between blocks, and out of and into the world, since the start (ADR 0098), and looks
    /// that moved none; levels put off for a player in the way or for want of room; blocks that do nothing,
    /// past what a chunk may have; those with something to do, now or later.
    pub reservoirs_made: u64,
    pub reservoirs_idle: u64,
    pub reservoirs_put_off: u64,
    pub reservoirs_dropped: u64,
    pub reservoirs_waiting: usize,
}

impl BlockCounters {
    /// Those of one realm, for who asks of it alone.
    #[cfg(test)]
    pub(crate) fn of(updates: &BlockUpdates) -> Self {
        let mut counters = Self::default();
        counters.add(updates);
        counters
    }

    /// Those that only grow: what is left of a realm that closed.
    pub(crate) const fn since_the_start(self) -> Self {
        // Each that is a count of now.
        Self {
            block_updates_queued: 0,
            support_candidates: 0,
            support_waiting: 0,
            support_held: 0,
            fluid_waiting: 0,
            fluid_borders_waiting: 0,
            scheduled_waiting: 0,
            falls_waiting: 0,
            pushes_waiting: 0,
            pushes_stopped: 0,
            responses_waiting: 0,
            timed_waiting: 0,
            timed_checking: 0,
            spreads_waiting: 0,
            spreads_checking: 0,
            signals_waiting: 0,
            signals_parked: 0,
            senses_waiting: 0,
            matches_waiting: 0,
            movers_waiting: 0,
            reservoirs_waiting: 0,
            ..self
        }
    }

    /// Adds those of a realm: they are counted for the server.
    pub(crate) fn add(&mut self, updates: &BlockUpdates) {
        // Without `..`: a mechanism more is counted, or said not to be.
        let BlockUpdates {
            queue,
            queued: _,
            broken,
            // The cells the queue had no room for wait with the catch-up's, and those of the breaks
            // the cap refused are held there: both are counted with it.
            dropped: _,
            capped: _,
            warned_full: _,
            catch_up,
            flow,
            scheduled,
            falls,
            pushes,
            responses,
            timed,
            spreads,
            signals,
            senses,
            matches,
            // Nothing of theirs waits: they are brought up to date as they change.
            networks: _,
            movers,
            reservoirs,
        } = updates;
        // Nor here: one that is not added to is an unused name.
        let Self {
            blocks_broken,
            block_updates_queued,
            support_checks,
            support_breaks,
            support_candidates,
            support_waiting,
            support_held,
            fluid_steps,
            fluid_changes,
            fluid_waiting,
            fluid_borders_waiting,
            fluid_borders_dropped,
            scheduled_made,
            scheduled_put_off,
            scheduled_stale,
            scheduled_waiting,
            falls_made,
            falls_cells,
            falls_broken,
            falls_put_off,
            falls_refused,
            falls_waiting,
            pushes_made,
            pushes_moved,
            pushes_broken,
            pushes_put_off,
            pushes_refused,
            pushes_forgotten,
            pushes_waiting,
            pushes_stopped,
            responses_made,
            responses_told,
            responses_put_off,
            responses_dropped,
            responses_ended,
            responses_waiting,
            timed_made,
            timed_caught_up,
            timed_checks,
            timed_put_off,
            timed_dormant,
            timed_ahead,
            timed_waiting,
            timed_checking,
            spreads_made,
            spreads_checks,
            spreads_put_off,
            spreads_dropped,
            spreads_waiting,
            spreads_checking,
            signals_made,
            signals_looked,
            signals_written,
            signals_put_off,
            signals_refused,
            signals_dropped,
            signals_waiting,
            signals_parked,
            senses_made,
            senses_put_off,
            senses_dropped,
            senses_waiting,
            matches_made,
            matches_looked,
            matches_put_off,
            matches_dropped,
            matches_waiting,
            movers_made,
            movers_idle,
            movers_dropped,
            movers_waiting,
            reservoirs_made,
            reservoirs_idle,
            reservoirs_put_off,
            reservoirs_dropped,
            reservoirs_waiting,
        } = self;
        *blocks_broken += *broken;
        *block_updates_queued += queue.len();
        *support_checks += catch_up.checks;
        *support_breaks += catch_up.breaks;
        *support_candidates += catch_up.candidates();
        *support_waiting += catch_up.waiting();
        *support_held += catch_up.held();
        *fluid_steps += flow.steps;
        *fluid_changes += flow.changed;
        *fluid_waiting += flow.schedule.len();
        *fluid_borders_waiting += flow.schedule.borders();
        *fluid_borders_dropped += flow.schedule.borders_dropped;
        *scheduled_made += scheduled.made;
        *scheduled_put_off += scheduled.put_off;
        *scheduled_stale += scheduled.stale;
        *scheduled_waiting += scheduled.len();
        *falls_made += falls.made;
        *falls_cells += falls.cells;
        *falls_broken += falls.broken;
        *falls_put_off += falls.put_off;
        *falls_refused += falls.refused;
        *falls_waiting += falls.turns.len();
        *pushes_made += pushes.made;
        *pushes_moved += pushes.moved;
        *pushes_broken += pushes.broken;
        *pushes_put_off += pushes.put_off;
        *pushes_refused += pushes.refused;
        *pushes_forgotten += pushes.forgotten;
        *pushes_waiting += pushes.turns.len();
        *pushes_stopped += pushes.blocked();
        *responses_made += responses.made;
        *responses_told += responses.told;
        *responses_put_off += responses.put_off;
        *responses_dropped += responses.dropped;
        *responses_ended += responses.ended;
        *responses_waiting += responses.len();
        *timed_made += timed.made;
        *timed_caught_up += timed.caught_up;
        *timed_checks += timed.checks;
        *timed_put_off += timed.put_off;
        *timed_dormant += timed.dormant;
        *timed_ahead += timed.ahead;
        *timed_waiting += timed.len();
        *timed_checking += timed.checking();
        *spreads_made += spreads.made;
        *spreads_checks += spreads.checks;
        *spreads_put_off += spreads.put_off;
        *spreads_dropped += spreads.dropped;
        *spreads_waiting += spreads.len();
        *spreads_checking += spreads.checking();
        *signals_made += signals.made;
        *signals_looked += signals.looked;
        *signals_written += signals.written;
        *signals_put_off += signals.put_off;
        *signals_refused += signals.refused;
        *signals_dropped += signals.dropped;
        *signals_waiting += signals.len();
        *signals_parked += signals.parked();
        *senses_made += senses.made;
        *senses_put_off += senses.put_off;
        *senses_dropped += senses.dropped;
        *senses_waiting += senses.len();
        *matches_made += matches.made;
        *matches_looked += matches.looked;
        *matches_put_off += matches.put_off;
        *matches_dropped += matches.dropped;
        *matches_waiting += matches.len();
        *movers_made += movers.made;
        *movers_idle += movers.idle;
        *movers_dropped += movers.dropped;
        *movers_waiting += movers.len();
        *reservoirs_made += reservoirs.made;
        *reservoirs_idle += reservoirs.idle;
        *reservoirs_put_off += reservoirs.put_off;
        *reservoirs_dropped += reservoirs.dropped;
        *reservoirs_waiting += reservoirs.len();
    }
}
