//! A chunk that arrives, generated, loaded or of the spawn area, and one that leaves: what every
//! block mechanism is told, in one place. Every function takes [`BlockUpdates`] apart without `..`, so
//! that a mechanism more does not compile until each of them says what it does of it.

use game_sim::{Tick, VoxelWorld};
use game_voxel::{ChunkPos, ChunkRevision, LocalPos, chunk::SupportScan};

use super::BlockUpdates;
use crate::mechanisms::responses::Event;
use crate::mechanisms::{ContentRules, Mechanism, TimedArrival};

/// What a chunk owes as it enters the world, worked out where it was acquired, off the tick
/// (`world::SavedBlocks::owes`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ChunkOwes {
    /// Its support checks (ADR 0038): its cells already unsupported, and its borders. With them its
    /// blocks that hang in the air (ADR 0045) and those that push and are not where they want to be
    /// (ADR 0057).
    pub supports: SupportScan,
    /// Its fluid cells with something to do (ADR 0047).
    pub flow: Vec<LocalPos>,
    /// Its cells owed a change back (ADR 0041).
    pub reverts: Vec<LocalPos>,
    /// Its cells that answer its coming (ADR 0058).
    pub answers: Vec<LocalPos>,
    /// Its cells that may wait to be taken by those around them (ADR 0060).
    pub bare: Vec<LocalPos>,
    /// Its cells that carry or read a signal and may be wrong (ADR 0075).
    pub signals: Vec<LocalPos>,
    /// Its cells that count what is around them.
    pub senses: Vec<LocalPos>,
    /// Its cells that are the core of a structure (ADR 0094).
    pub cores: Vec<LocalPos>,
    /// Its cells that are in a network.
    pub networks: Vec<LocalPos>,
    /// Its cells that move stacks by themselves (ADR 0095).
    pub movers: Vec<LocalPos>,
    /// Its cells that move a fluid or show what they hold (ADR 0098).
    pub reservoirs: Vec<LocalPos>,
    /// Its cells that change as time passes (ADR 0053), and what it did of them before it came.
    pub timed: TimedArrival,
}

/// The world a chunk arrives in, itself in it already with its message.
pub(crate) struct ArrivesIn<'a> {
    pub world: &'a VoxelWorld,
    /// The revision a loaded chunk is at, as clients were told it.
    pub revision: &'a dyn Fn(ChunkPos) -> Option<ChunkRevision>,
    /// The most borders that wait to be looked at for a fluid (`max_waiting_fluid_borders`).
    pub waiting_borders: usize,
    pub now: Tick,
}

impl BlockUpdates {
    /// From now on they follow `rules`. `distrusts_generated`: what the generator writes may
    /// flow (`SavedBlocks::distrusting_fluid`).
    pub(crate) fn follow(&mut self, rules: &ContentRules, distrusts_generated: bool) {
        let ContentRules {
            // A resource of its own: nothing of a collapse waits for a later tick.
            collapse: _,
            scripted: _,
            containers: _,
            opens: _,
            works: _,
            keeping: _,
            flow,
            reverts,
            falls,
            pushes,
            responds,
            timed,
            spreads,
            signals,
            senses,
            matches,
            networks,
            movers,
            reservoirs,
            touch: _,
            leads: _,
            statuses: _,
            improvements: _,
            consumed: _,
            held: _,
            holders: _,
            striking: _,
            projectiles: _,
            thrown: _,
            lying: _,
            noises: _,
            daylight: _,
        } = rules;
        let Self {
            // The queue, its counts and the support checks follow no rules of the content.
            queue: _,
            queued: _,
            broken: _,
            dropped: _,
            capped: _,
            warned_full: _,
            catch_up: _,
            flow: flows,
            scheduled,
            falls: falling,
            pushes: pushing,
            responses,
            timed: aging,
            spreads: spreading,
            signals: signalling,
            senses: counting,
            matches: matching,
            networks: joined,
            movers: moving,
            reservoirs: keeping,
        } = self;
        flows.follow(flow);
        flows.distrusts_generated = distrusts_generated;
        scheduled.follow(reverts);
        falling.follow(falls);
        pushing.follow(pushes);
        responses.follow(responds);
        aging.follow(timed);
        spreading.follow(spreads);
        signalling.follow(signals);
        counting.follow(senses);
        matching.follow(matches);
        joined.follow(networks);
        moving.follow(movers);
        keeping.follow(reservoirs);
    }

    /// `chunk` entered the world, owing `owes`. What waited for it, on either side of its borders, is
    /// to be judged; `never_loads` says which chunks nothing is to wait for. What time did of it
    /// before is the caller's to save (`world::save_arrival`).
    pub(crate) fn chunk_arrived(
        &mut self,
        chunk: ChunkPos,
        owes: &ChunkOwes,
        around: ArrivesIn<'_>,
        never_loads: impl Fn(ChunkPos) -> bool,
    ) {
        let ArrivesIn {
            world,
            revision,
            waiting_borders,
            now,
        } = around;
        let ChunkOwes {
            supports,
            flow: flowing,
            reverts,
            answers,
            bare,
            signals: owed_signals,
            senses: owed_senses,
            cores,
            networks: joining,
            movers: owed_movers,
            reservoirs: owed_reservoirs,
            timed: aged,
        } = owes;
        let Self {
            // What a change of a frame made to judge: nothing of a chunk's coming.
            queue: _,
            queued: _,
            broken: _,
            dropped: _,
            capped: _,
            warned_full: _,
            catch_up,
            flow,
            scheduled,
            // What hangs in the air is in `supports`.
            falls: _,
            pushes,
            responses,
            timed,
            spreads,
            signals,
            senses,
            matches,
            networks,
            movers,
            reservoirs,
        } = self;
        catch_up.integrated(
            chunk,
            supports,
            |other| world.chunk(other).is_some(),
            never_loads,
        );
        // The blocks that push which waited for it.
        for asked in pushes.loaded(chunk) {
            catch_up.add(asked);
        }
        flow.integrated(world, chunk, flowing, revision, waiting_borders, now.0);
        scheduled.integrated(chunk, reverts, |at| world.block(at), now.0);
        responses.integrated(chunk, answers, now.0);
        spreads.integrated(chunk, bare);
        for (pos, waits) in signals.integrated(chunk, owed_signals, |at| world.block(at)) {
            let due = now.0.saturating_add(waits.after);
            responses.add(pos, Event::Signal(waits.way), 0, due);
        }
        senses.integrated(chunk, owed_senses, |at| world.block(at));
        matches.integrated(chunk, cores, |at| world.block(at));
        let cells = joining.iter().map(|&local| chunk.block(local));
        networks.set(cells.map(|at| (at, world.block(at))));
        movers.integrated(chunk, owed_movers, |at| world.block(at));
        reservoirs.integrated(chunk, owed_reservoirs, |at| world.block(at));
        timed.integrated(chunk, aged);
    }

    /// `chunk` left the world: all it owed goes, and its next load works it out again. Whether time
    /// has to do with its cells: the caller then saves when it left (`ChunkSaves::record_release`).
    #[must_use = "when the chunk left is to be saved"]
    pub(crate) fn chunk_unloaded(&mut self, chunk: ChunkPos) -> bool {
        let Self {
            // A cell of the queue is judged where it is: nothing, in a chunk that is not there.
            queue: _,
            queued: _,
            broken: _,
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
            networks,
            movers,
            reservoirs,
        } = self;
        let aged = timed.holds(chunk);
        catch_up.unloaded(chunk);
        flow.unloaded(chunk);
        scheduled.unloaded(chunk);
        falls.unloaded(chunk);
        pushes.unloaded(chunk);
        responses.unloaded(chunk);
        spreads.unloaded(chunk);
        signals.unloaded(chunk);
        senses.unloaded(chunk);
        matches.unloaded(chunk);
        networks.unloaded(chunk);
        movers.unloaded(chunk);
        reservoirs.unloaded(chunk);
        timed.unloaded(chunk);
        aged
    }
}
