//! Changes blocks are owed at a later tick (ADR 0052): the timed revert of a
//! press (ADR 0041), and the wait of a state for a rule of its block (ADR 0058), which is told of
//! it and says what becomes of the block. Each is one cell, when it is due and the state that owes
//! it: a cell that changed since drops it, so a late change never flips another block. Each part of
//! a block of several cells (ADR 0056) is owed its own, and the first that fires makes them all.
//!
//! A cell enters when a change of the frame, whoever made it, leaves a state that is owed one
//! (`edit::FrameEdits::schedule`), or when its chunk loads ([`ScheduledChanges::integrated`], from
//! [`RevertRules::scan`]). It fires in a chunk some client holds, within the tick's budget, as an
//! edit does (modified chunk, revision, journal row, message, then the supports, the fluid and
//! the sky): elsewhere it waits. Nothing loads a chunk, nothing is stored but the blocks, and
//! nothing pending costs nothing (INV-30).
//!
//! The fluids keep a schedule of their own (`mechanisms/flow/schedule.rs`): a turn of theirs looks at
//! its surroundings, whatever became of the cell.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{Bounded, Mechanism};
use game_protocol::Edit;
use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, LocalPos};

mod reverts;

#[cfg(test)]
pub(crate) use reverts::Revert;
pub use reverts::RevertRules;
pub(crate) use reverts::ticks;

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
pub(crate) const CHUNKS_LOOKED_AT: usize = 1024;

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

impl Bounded for ScheduleLimits {
    fn clamped(self) -> Self {
        Self {
            per_tick: self.per_tick.clamp(1, MAX_SCHEDULED_CHANGES_PER_TICK),
            per_chunk: self.per_chunk.clamp(1, MAX_SCHEDULED_CHANGES_PER_TICK),
            max_per_chunk: self.max_per_chunk.clamp(1, MAX_SCHEDULED_PER_CHUNK),
            retry_ticks: self.retry_ticks.clamp(1, MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// The server's scheduled changes: the content's rules, what is pending, and counters since the
/// start. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct ScheduledChanges {
    pub reverts: Arc<RevertRules>,
    /// Never an empty entry.
    pub(crate) chunks: BTreeMap<ChunkPos, Pending>,
    len: usize,
    pub(crate) cursor: Option<ChunkPos>,
    /// Cells whose state waited its time for a rule, since they were last taken.
    pub(crate) waited: Vec<(BlockPos, BlockId)>,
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
pub(crate) struct Pending {
    turns: BTreeSet<(u32, LocalPos)>,
    cells: BTreeMap<LocalPos, Owed>,
}

/// A change one cell is owed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Owed {
    pub(crate) due: u32,
    /// The state that owes it.
    pub(crate) state: BlockId,
}

impl ScheduledChanges {
    /// `pos` is owed `owed`, in place of what it was owed.
    pub(crate) fn add(&mut self, pos: BlockPos, owed: Owed) {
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
    pub(crate) fn remove(&mut self, pos: BlockPos) -> Option<Owed> {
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
    pub(crate) fn written(&mut self, pos: BlockPos, cell: Cell, now: u32) {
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
    pub(crate) fn take_waited(&mut self) -> Vec<(BlockPos, BlockId)> {
        std::mem::take(&mut self.waited)
    }

    /// What `pos` is owed.
    pub(crate) fn owed(&self, pos: BlockPos) -> Option<Owed> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk)?.cells.get(&local).copied()
    }

    /// Whether `chunk` has a change due at `now`.
    pub(crate) fn is_due(&self, chunk: ChunkPos, now: u32) -> bool {
        self.chunks
            .get(&chunk)
            .and_then(|pending| pending.turns.first())
            .is_some_and(|&(due, _)| due <= now)
    }

    /// The next cell of `chunk` due at `now`, taken out.
    pub(crate) fn next(&mut self, chunk: ChunkPos, now: u32) -> Option<(BlockPos, Owed)> {
        let &(due, local) = self.chunks.get(&chunk)?.turns.first()?;
        if due > now {
            return None;
        }
        let pos = chunk.block(local);
        Some((pos, self.remove(pos)?))
    }

    /// The chunk where `edit`, which changes `cells`, would leave more than `max` changes owed:
    /// refused, so a block is never pressed without its revert. `worked`: what a press makes of a block that what
    /// is in hand works.
    pub(crate) fn refuses(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        (edit, worked): (Edit, Option<BlockId>),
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
                || !(self.reverts).owed_after(registry, (edit, worked), world.block(pos))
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

impl Mechanism for ScheduledChanges {
    type Rules = RevertRules;

    fn follow(&mut self, rules: &Arc<RevertRules>) {
        self.reverts = Arc::clone(rules);
    }

    /// `chunk` left the world: its next load finds what it is owed.
    fn unloaded(&mut self, chunk: ChunkPos) {
        if let Some(pending) = self.chunks.remove(&chunk) {
            self.len = self.len.saturating_sub(pending.cells.len());
        }
    }
}

#[cfg(test)]
mod tests;
