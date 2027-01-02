//! The changes blocks are owed, made in a frame when they are due ([`FrameEdits::fire`]), and one
//! change made of a block, whatever asks for it ([`FrameEdits::change`]).

use std::collections::BTreeSet;

use bevy::log::error;
use game_sim::{EditError, change_whole, writes_obstruct};
use game_voxel::{Aabb, BlockId, BlockPos, Cell, ChunkPos};

use super::FlowContext;
use crate::edit::{FrameEdits, Gives};
use crate::mechanisms::scheduled::{CHUNKS_LOOKED_AT, Owed};
use crate::mechanisms::trace::Cause;
use crate::mechanisms::{ScheduleLimits, ScheduledChanges};

/// What came of a change a block is owed, or that a rule makes of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::edit) enum Changing {
    /// Made, in each of these cells.
    Made(Vec<BlockPos>),
    /// Not now: a player stands in the way, the modified chunks have no room, or a part of the
    /// block is in a chunk not loaded.
    Later,
    /// A part of the block is missing: this one is on its way out too (`mechanisms::support_of`).
    Gone,
    /// It could not be told of: not made, and logged.
    NotCached,
}

impl FrameEdits {
    /// Makes the changes due, after the frame's edits and before its flow. `observed`: some
    /// client holds the chunk; `bodies`: the players' boxes (no block closes on one).
    pub(crate) fn fire(
        &mut self,
        ctx: &mut FlowContext<'_>,
        scheduled: &mut ScheduledChanges,
        limits: &mut ScheduleLimits,
        observed: impl Fn(ChunkPos) -> bool,
        bodies: &[Aabb],
    ) {
        if self.not_saving {
            return;
        }
        // What the frame's edits changed first: a block broken and pressed again in the tick it
        // was due starts its time again.
        self.schedule(scheduled, ctx.now);
        if scheduled.is_empty() {
            return;
        }
        let chunks: Vec<ChunkPos> =
            crate::round_robin::round_robin(&scheduled.chunks, scheduled.cursor)
                .take(CHUNKS_LOOKED_AT)
                .collect();
        let each = *limits;
        let left = &mut limits.per_tick;
        for chunk in chunks {
            if *left == 0 {
                break;
            }
            scheduled.cursor = Some(chunk);
            if !scheduled.is_due(chunk, ctx.now) || !observed(chunk) {
                continue;
            }
            for _ in 0..(*left).min(each.per_chunk) {
                let Some((pos, owed)) = scheduled.next(chunk, ctx.now) else {
                    break;
                };
                *left -= 1;
                self.revert(ctx, scheduled, each, bodies, pos, owed);
            }
        }
    }

    /// Makes the change `pos` is owed, or puts it off; or says that it waited its time, and has it
    /// wait again.
    fn revert(
        &mut self,
        ctx: &mut FlowContext<'_>,
        scheduled: &mut ScheduledChanges,
        limits: ScheduleLimits,
        bodies: &[Aabb],
        pos: BlockPos,
        owed: Owed,
    ) {
        let revert = scheduled
            .reverts
            .of(owed.state)
            .filter(|_| ctx.world.cell(pos) == Some(Cell::single(owed.state)));
        let Some(revert) = revert else {
            scheduled.stale = scheduled.stale.saturating_add(1);
            return;
        };
        let Some(to) = revert.to else {
            scheduled.waited.push((pos, owed.state));
            let due = ctx.now.saturating_add(revert.after);
            scheduled.add(pos, Owed { due, ..owed });
            return;
        };
        let first = self.records.len();
        let changing = self.change(ctx, bodies, pos, owed.state, to);
        let states = (pos, [owed.state, to]);
        self.note_change(ctx, bodies, states, Cause::Waited, first, &changing);
        match changing {
            Changing::Made(cells) => {
                for at in cells {
                    // Made: what this part was owed.
                    scheduled.remove(at);
                }
                scheduled.made = scheduled.made.saturating_add(1);
            }
            // Never given up: a press answers at rest only, so the block would stay as it is for
            // good. It costs a try each `retry_ticks` where a player stands, or where no room is
            // left among the modified chunks.
            Changing::Later => {
                let due = ctx.now.saturating_add(limits.retry_ticks.max(1));
                scheduled.add(pos, Owed { due, ..owed });
                scheduled.put_off = scheduled.put_off.saturating_add(1);
            }
            Changing::Gone => scheduled.stale = scheduled.stale.saturating_add(1),
            Changing::NotCached => {}
        }
    }

    /// Takes the block of `pos` from the state `from`, which stands there alone, to `to`: with it
    /// every other part of a block of several cells (ADR 0056), all or none, as an edit does. No
    /// player pays for the room it needs among the modified chunks, so it shares the flows' bound:
    /// blocks left pressed in many chunks would else fill, as they load again, what is kept for
    /// others.
    pub(in crate::edit) fn change(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        pos: BlockPos,
        from: BlockId,
        to: BlockId,
    ) -> Changing {
        self.change_in(ctx, bodies, pos, [from, to], true)
    }

    /// As [`Self::change`], for one that time alone makes: it takes no room among the modified chunks,
    /// and never waits for some. Its chunk stays until it is saved, as any with a row not confirmed;
    /// one lost would be made again when its chunk loads.
    pub(in crate::edit) fn change_by_time(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        pos: BlockPos,
        from: BlockId,
        to: BlockId,
    ) -> Changing {
        self.change_in(ctx, bodies, pos, [from, to], false)
    }

    /// The change of [`Self::change`], which takes room among the modified chunks when it `counts`.
    fn change_in(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        pos: BlockPos,
        [from, to]: [BlockId; 2],
        counts: bool,
    ) -> Changing {
        let writes = match change_whole(ctx.world, ctx.registry, pos, from, to) {
            Ok(writes) => writes,
            // A part no one can tell of yet.
            Err(EditError::NotLoaded(_)) => return Changing::Later,
            Err(_) => return Changing::Gone,
        };
        let chunks: BTreeSet<ChunkPos> = writes.iter().map(|(at, _)| at.chunk()).collect();
        if writes_obstruct(ctx.world, ctx.registry, &writes, bodies)
            || (counts && !ctx.residency.admits_flows(chunks.iter().copied(), ctx.caps))
        {
            return Changing::Later;
        }
        // Checked before the world changes, as for an edit.
        if let Some(chunk) = chunks
            .iter()
            .find(|&&chunk| ctx.messages.revision(chunk).is_none())
        {
            error!(
                ?chunk,
                "a loaded chunk has no cached message: a change of its blocks dropped"
            );
            return Changing::NotCached;
        }
        // Another block stands there: what the one before gives is for its rule to say.
        let another = ctx.registry.block_type(from) != ctx.registry.block_type(to);
        let mut made = Vec::with_capacity(writes.len());
        for (at, cell) in writes {
            let before = ctx.world.cell(at);
            let Some((was, [_, fluid])) = ctx.world.write_cell(ctx.registry, at, cell) else {
                continue;
            };
            if counts {
                // As an edit: the chunk must not unload before the change is saved.
                ctx.residency.mark_modified_by_flow(at.chunk());
            }
            if before.is_some_and(|before| ctx.registry.signal_table().alike(before, cell)) {
                self.answered.linked_alike(self.records.len());
            }
            self.record(ctx.messages, at, [was, cell], fluid);
            if let Some(before) = before.filter(|_| another) {
                self.turned(at, before.first, Gives::Nothing);
            }
            made.push(at);
        }
        Changing::Made(made)
    }

    /// After every change of the frame: each cell written is owed what its new state says, and
    /// nothing else.
    pub(crate) fn schedule(&self, scheduled: &mut ScheduledChanges, now: u32) {
        if scheduled.reverts.is_empty() {
            return;
        }
        for record in &self.records {
            let cell = Cell {
                first: record.block,
                second: record.second,
            };
            scheduled.written(record.pos, cell, now);
        }
    }
}
