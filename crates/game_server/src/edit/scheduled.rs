//! Changes blocks are owed at a later tick (steps K8 and K10, ADR 0052): the timed revert of a
//! press (ADR 0041), and the wait of a state for a rule of its block (ADR 0058), which is told of
//! it and says what becomes of the block. Each is one cell, when it is due and the state that owes
//! it: a cell that changed since drops it, so a late change never flips another block. Each part of
//! a block of several cells (ADR 0056) is owed its own, and the first that fires makes them all.
//!
//! A cell enters when a change of the frame, whoever made it, leaves a state that is owed one
//! ([`FrameEdits::schedule`]), or when its chunk loads ([`ScheduledChanges::integrated`], from
//! [`RevertRules::scan`]). It fires in a chunk some client holds, within the tick's budget, as an
//! edit does (modified chunk, revision, journal row, message, then the supports, the fluid and
//! the sky): elsewhere it waits. Nothing loads a chunk, nothing is stored but the blocks, and
//! nothing pending costs nothing (INV-30).
//!
//! The fluids keep a schedule of their own (`edit/flow/schedule.rs`): a turn of theirs looks at
//! its surroundings, whatever became of the cell.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::error;
use game_protocol::Edit;
use game_sim::{EditError, TICK_HZ, VoxelWorld, change_whole, writes_obstruct};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, LocalPos};

mod reverts;

#[cfg(test)]
pub(crate) use reverts::Revert;
pub use reverts::RevertRules;
pub(in crate::edit) use reverts::ticks;

use super::{FlowContext, FrameEdits};

/// Default of `scheduled_changes_per_tick`.
pub const DEFAULT_SCHEDULED_CHANGES_PER_TICK: usize = 256;
/// Code ceiling of `scheduled_changes_per_tick`.
pub const MAX_SCHEDULED_CHANGES_PER_TICK: usize = 4096;
/// Default of `scheduled_changes_per_chunk_per_tick`.
pub const DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK: usize = 32;
/// Default of `max_scheduled_per_chunk`.
pub const DEFAULT_MAX_SCHEDULED_PER_CHUNK: usize = 1024;
/// Code ceiling of `max_scheduled_per_chunk`: a chunk's cells.
pub const MAX_SCHEDULED_PER_CHUNK: usize = 32_768;
/// Default of `revert_retry_ticks`: a third of a second.
pub const DEFAULT_REVERT_RETRY_TICKS: u32 = TICK_HZ / 3;
/// Code ceiling of `revert_retry_ticks`: a minute.
pub const MAX_REVERT_RETRY_TICKS: u32 = 60 * TICK_HZ;

/// Pending chunks looked at per tick: a bound on the bookkeeping. The next tick goes on where
/// it stopped.
const CHUNKS_LOOKED_AT: usize = 1024;

/// What the scheduled changes may do and hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScheduleLimits {
    /// Changes made or judged per tick.
    pub per_tick: usize,
    /// Of those, in one chunk.
    pub per_chunk: usize,
    /// Pending in one chunk: past it an edit that would add one is refused.
    pub max_per_chunk: usize,
    /// Ticks before a change that could not be made is tried again, for as long as it takes.
    pub retry_ticks: u32,
}

impl Default for ScheduleLimits {
    fn default() -> Self {
        Self {
            per_tick: DEFAULT_SCHEDULED_CHANGES_PER_TICK,
            per_chunk: DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK,
            max_per_chunk: DEFAULT_MAX_SCHEDULED_PER_CHUNK,
            retry_ticks: DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

/// The server's scheduled changes: the content's rules, what is pending, and counters since the
/// start. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct ScheduledChanges {
    pub reverts: Arc<RevertRules>,
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, Pending>,
    len: usize,
    cursor: Option<ChunkPos>,
    /// Cells whose state waited its time for a rule, since they were last taken.
    waited: Vec<(BlockPos, BlockId)>,
    /// Changes made.
    pub made: u64,
    /// Dropped: the cell no longer held the state that owed it.
    pub stale: u64,
    /// Put off: a player stood in the way, its chunk had no room among the modified ones, or a part
    /// of its block was not loaded.
    pub put_off: u64,
}

/// A chunk's cells, by when they are due, and where to find one.
#[derive(Default, Debug)]
struct Pending {
    turns: BTreeSet<(u32, LocalPos)>,
    cells: BTreeMap<LocalPos, Owed>,
}

/// A change one cell is owed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Owed {
    due: u32,
    /// The state that owes it.
    state: BlockId,
}

impl ScheduledChanges {
    /// `pos` is owed `owed`, in place of what it was owed.
    fn add(&mut self, pos: BlockPos, owed: Owed) {
        let (chunk, local) = pos.split();
        let pending = self.chunks.entry(chunk).or_default();
        match pending.cells.insert(local, owed) {
            Some(before) => {
                pending.turns.remove(&(before.due, local));
            }
            None => self.len += 1,
        }
        pending.turns.insert((owed.due, local));
    }

    /// `pos` is owed nothing any more.
    fn remove(&mut self, pos: BlockPos) -> Option<Owed> {
        let (chunk, local) = pos.split();
        let pending = self.chunks.get_mut(&chunk)?;
        let owed = pending.cells.remove(&local)?;
        pending.turns.remove(&(owed.due, local));
        if pending.cells.is_empty() {
            self.chunks.remove(&chunk);
        }
        self.len = self.len.saturating_sub(1);
        Some(owed)
    }

    /// `pos` was written `cell` at `now`: what it is owed follows. A state written again as it
    /// was (its fluid alone changed) keeps its time.
    fn written(&mut self, pos: BlockPos, cell: Cell, now: u32) {
        let revert = (cell.second == BlockId::AIR)
            .then(|| self.reverts.of(cell.first))
            .flatten();
        let Some(revert) = revert else {
            self.remove(pos);
            return;
        };
        let (chunk, local) = pos.split();
        let held = self
            .chunks
            .get(&chunk)
            .and_then(|pending| pending.cells.get(&local));
        if held.is_none_or(|owed| owed.state != cell.first) {
            self.add(
                pos,
                Owed {
                    due: now.saturating_add(revert.after),
                    state: cell.first,
                },
            );
        }
    }

    /// `chunk` entered the world, its cells `owed` a change since before (each with its state,
    /// read by `block`): due at once, the time left when it was unloaded is not kept. One that waits
    /// for a rule starts its time again: a load never makes it come sooner.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        owed: &[LocalPos],
        block: impl Fn(BlockPos) -> Option<BlockId>,
        now: u32,
    ) {
        for &local in owed {
            let pos = chunk.block(local);
            if let Some(state) = block(pos) {
                let waits = self.reverts.of(state).filter(|owed| owed.to.is_none());
                let due = now.saturating_add(waits.map_or(0, |waits| waits.after));
                self.add(pos, Owed { due, state });
            }
        }
    }

    /// The cells whose state waited its time for a rule of its block, each with that state.
    pub(in crate::edit) fn take_waited(&mut self) -> Vec<(BlockPos, BlockId)> {
        std::mem::take(&mut self.waited)
    }

    /// `chunk` left the world: its next load finds what it is owed.
    pub(crate) fn unloaded(&mut self, chunk: ChunkPos) {
        if let Some(pending) = self.chunks.remove(&chunk) {
            self.len = self.len.saturating_sub(pending.cells.len());
        }
    }

    /// Whether `chunk` has a change due at `now`.
    fn is_due(&self, chunk: ChunkPos, now: u32) -> bool {
        self.chunks
            .get(&chunk)
            .and_then(|pending| pending.turns.first())
            .is_some_and(|&(due, _)| due <= now)
    }

    /// The next cell of `chunk` due at `now`, taken out.
    fn next(&mut self, chunk: ChunkPos, now: u32) -> Option<(BlockPos, Owed)> {
        let &(due, local) = self.chunks.get(&chunk)?.turns.first()?;
        if due > now {
            return None;
        }
        let pos = chunk.block(local);
        Some((pos, self.remove(pos)?))
    }

    /// The chunk where `edit`, which changes `cells`, would leave more than `max` changes owed:
    /// refused, so a block is never pressed without its revert.
    pub(crate) fn refuses(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        edit: Edit,
        cells: &[BlockPos],
        max: usize,
    ) -> Option<ChunkPos> {
        if self.reverts.is_empty() {
            return None;
        }
        // What each chunk would hold, those owed one already counted once.
        let mut held: BTreeMap<ChunkPos, usize> = BTreeMap::new();
        for &pos in cells {
            let (chunk, local) = pos.split();
            let pending = self.chunks.get(&chunk).map(|pending| &pending.cells);
            if pending.is_some_and(|cells| cells.contains_key(&local))
                || !self.reverts.owed_after(registry, edit, world.block(pos))
            {
                continue;
            }
            let held = held
                .entry(chunk)
                .or_insert_with(|| pending.map_or(0, BTreeMap::len));
            *held = held.saturating_add(1);
            if *held > max {
                return Some(chunk);
            }
        }
        None
    }

    /// Changes pending.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// What came of a change a block is owed, or that a rule makes of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::edit) enum Changing {
    /// Made, in each of these cells.
    Made(Vec<BlockPos>),
    /// Not now: a player stands in the way, the modified chunks have no room, or a part of the
    /// block is in a chunk not loaded.
    Later,
    /// A part of the block is missing: this one is on its way out too (`updates::support_of`).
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
        limits: ScheduleLimits,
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
        let chunks: Vec<ChunkPos> = crate::world::round_robin(&scheduled.chunks, scheduled.cursor)
            .take(CHUNKS_LOOKED_AT)
            .collect();
        let mut left = limits.per_tick;
        for chunk in chunks {
            if left == 0 {
                break;
            }
            scheduled.cursor = Some(chunk);
            if !scheduled.is_due(chunk, ctx.now) || !observed(chunk) {
                continue;
            }
            for _ in 0..left.min(limits.per_chunk) {
                let Some((pos, owed)) = scheduled.next(chunk, ctx.now) else {
                    break;
                };
                left -= 1;
                self.revert(ctx, scheduled, limits, bodies, pos, owed);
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
        match self.change(ctx, bodies, pos, owed.state, to) {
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
        // Checked before the world changes, as for an edit (audit F02-A).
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
        let mut made = Vec::with_capacity(writes.len());
        for (at, cell) in writes {
            let Some((_, [_, fluid])) = ctx.world.write_cell(ctx.registry, at, cell) else {
                continue;
            };
            if counts {
                // As an edit: the chunk must not unload before the change is saved.
                ctx.residency.mark_modified_by_flow(at.chunk());
            }
            self.record(ctx.messages, at, cell, fluid);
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

#[cfg(test)]
mod tests;
