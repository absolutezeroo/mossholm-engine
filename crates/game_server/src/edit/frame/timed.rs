//! Time in a frame: the cells due change after the frame's edits and the changes owed,
//! before what blocks answer ([`FrameEdits::age`]), so what follows from it is this tick's. Once every
//! change of the frame is made and the open sky follows them, what is kept of the cells follows too,
//! and the speeds that may have changed are judged ([`FrameEdits::judge_time`]).
//!
//! What time changed before a chunk came is in the chunk already, saved and sent with it: only what is
//! around those cells is told of them ([`FrameEdits::arrive`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use game_sim::VoxelWorld;
use game_voxel::{Aabb, BlockPos, BlockRegistry, ChunkPos};

use super::scheduled::Changing;
use crate::edit::{FlowContext, FrameEdits, Gives};
use crate::mechanisms::BlockUpdates;
use crate::mechanisms::around::Around;
use crate::mechanisms::marks::Marks;
use crate::mechanisms::timed::{Held, TimedLimits, TimedUpdates, alone};
use crate::mechanisms::trace::Cause;
use crate::mechanisms::updates::Judges;
use crate::world::ServerSky;

/// What the frame knows of its changes that time has to do with.
#[derive(Default, Debug)]
pub(crate) struct Aged {
    /// How many of its records what is kept of their cells follows.
    followed: usize,
    /// Those time made that change nothing of what a block reads around it.
    unseen: BTreeSet<usize>,
    /// The cells time changed before their chunk came, which the frame tells of.
    arrived: Vec<BlockPos>,
}

impl Aged {
    /// The cells time changed before their chunk came: changes no record says.
    pub(in crate::edit) fn arrived(&self) -> &[BlockPos] {
        &self.arrived
    }
}

impl FrameEdits {
    /// Before the frame's changes: what is held by the cells time changed before their chunk came, or
    /// waits for them, is to be judged under the catch-up's budget.
    pub(crate) fn arrive(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        updates: &mut BlockUpdates,
    ) {
        self.aged.arrived = updates.timed.take_arrived();
        updates.left(world, registry, &self.aged.arrived, Judges::CatchUp);
        updates.wake_pushes(world, &self.aged.arrived, Judges::CatchUp);
    }

    /// Changes the cells due at `clock`, within the tick's bounds: those of the chunks some client
    /// holds (`observed`), in turn. No block closes on one of `bodies`.
    pub(crate) fn age(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        limits: TimedLimits,
        clock: u64,
        observed: impl Fn(ChunkPos) -> bool,
        bodies: &[Aabb],
    ) {
        if self.not_saving || updates.timed.rules.is_empty() {
            return;
        }
        // What the frame's edits changed first: a block pressed in the tick it was due is where the
        // press put it.
        self.follow(ctx.world, &mut updates.timed, clock);
        let mut stands = Vec::new();
        let mut left = limits.per_tick;
        for chunk in updates.timed.chunks() {
            if left == 0 {
                break;
            }
            updates.timed.served(chunk);
            if updates.timed.due(chunk, clock).is_none() || !observed(chunk) {
                continue;
            }
            let mut share = left.min(limits.per_chunk);
            while share > 0 {
                let Some((pos, held)) = updates.timed.due(chunk, clock) else {
                    break;
                };
                let before = self.records.len();
                stands.extend(self.grow(
                    ctx,
                    &mut updates.timed,
                    limits,
                    clock,
                    bodies,
                    (pos, held),
                ));
                // Each cell it writes counts: a block of several is as many changes.
                let cost = self.records.len().saturating_sub(before).max(1);
                share = share.saturating_sub(cost);
                left = left.saturating_sub(cost);
            }
        }
        // Nothing says that what holds a block holds the one that took its place.
        for pos in stands {
            updates.owe(pos, Judges::Queue);
        }
    }

    /// Takes the block of a cell to where its time says, all of it or not at all; the cell when what
    /// stands there now needs something to stand on. It is not due any more, whatever comes of it.
    fn grow(
        &mut self,
        ctx: &mut FlowContext<'_>,
        timed: &mut TimedUpdates,
        limits: TimedLimits,
        clock: u64,
        bodies: &[Aabb],
        (pos, held): (BlockPos, Held),
    ) -> Option<BlockPos> {
        let rules = Arc::clone(&timed.rules);
        let later = clock.saturating_add(limits.retry_ticks.max(1).into());
        let here = alone(ctx.world, pos);
        if here != Some(held.id) {
            // Never, while what is kept follows the world: what stands there is not overwritten.
            timed.settled(pos, here, clock);
            return None;
        }
        let (to, after) = rules.aged(ctx.registry, pos, held, clock);
        if to == held.id {
            match after {
                Some(after) if after.turn.is_none_or(|turn| turn > clock) => {
                    timed.stays(pos, after);
                }
                _ => timed.put_off(pos, later),
            }
            return None;
        }
        let fluid = ctx.world.fluid(pos);
        let first = self.records.len();
        let changing = self.change_by_time(ctx, bodies, pos, held.id, to);
        self.note_change(
            ctx,
            bodies,
            (pos, [held.id, to]),
            Cause::Time,
            first,
            &changing,
        );
        match changing {
            Changing::Made(_) => {}
            // Never given up: where it should be is known, however late.
            Changing::Later | Changing::Gone | Changing::NotCached => {
                timed.put_off(pos, later);
                return None;
            }
        }
        if rules.gives(ctx.registry, held.id, to) {
            self.turned(pos, held.id, Gives::Own);
        }
        if ctx.world.fluid(pos) == fluid && !rules.shows(ctx.registry, held.id, to) {
            self.aged.unseen.extend(first..self.records.len());
        }
        timed.grew(pos, after);
        (ctx.registry.held_faces(to) != 0).then_some(pos)
    }

    /// What is kept of the cells the frame changed since the last call follows what stands there.
    fn follow(&mut self, world: &VoxelWorld, timed: &mut TimedUpdates, clock: u64) {
        for record in self.records.iter().skip(self.aged.followed) {
            timed.settled(record.pos, alone(world, record.pos), clock);
        }
        self.aged.followed = self.records.len();
    }

    /// After every change of the frame, `sky` being what they left: what is kept of the cells follows
    /// them, and the speeds of the blocks whose tests read something that changed are judged, within
    /// the tick's bound. `now`: the tick.
    pub(crate) fn judge_time(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        sky: &ServerSky,
        timed: &mut TimedUpdates,
        limits: TimedLimits,
        clock: u64,
        now: u32,
    ) {
        if timed.rules.is_empty() {
            return;
        }
        self.follow(world, timed, clock);
        let rules = Arc::clone(&timed.rules);
        let mut marks = Marks::default();
        let has = |chunk| timed.has_tested(chunk);
        let records = self.records.iter().enumerate();
        let seen = records.filter(|(index, _)| !self.aged.unseen.contains(index));
        let changed = seen.map(|(_, record)| record.pos);
        for pos in changed.chain(self.aged.arrived.iter().copied()) {
            if let Some(reach) = rules.looks.around {
                marks.around(pos, reach, has);
            }
            if let Some(spread) = rules.looks.up {
                marks.under(pos, spread, has);
            }
        }
        if let Some(spread) = rules.looks.up {
            for (&chunk, &columns) in &self.turned {
                marks.sky(chunk, columns, spread, has);
            }
        }
        timed.mark(&marks);
        let around = Around {
            world,
            registry,
            sky,
            bodies: &[],
            now,
        };
        let mut left = limits.checks;
        while left > 0 {
            let Some(chunk) = timed.next_to_check() else {
                break;
            };
            // One is judged at each turn, whatever finding them took.
            left = left.saturating_sub(timed.read(chunk));
            while let Some((pos, held)) = timed.take_check(chunk) {
                left = left.saturating_sub(rules.cost(held.id));
                match rules.judge(around, pos, held.id) {
                    Ok(Some(speed)) => timed.judge(pos, speed, clock),
                    Ok(None) => {}
                    Err(missing) => timed.park(pos, missing),
                }
                if left == 0 {
                    break;
                }
            }
        }
    }
}
