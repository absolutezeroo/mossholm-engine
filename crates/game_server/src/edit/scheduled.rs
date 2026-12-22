//! Changes blocks are owed at a later tick (steps K8 and K10, ADR 0052): today the timed revert
//! of a press (ADR 0041). Each is one cell, when it is due and the state that owes it: a cell
//! that changed since drops it, so a late change never flips another block.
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
use game_sim::{TICK_HZ, obstructs_player};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, LocalPos};

mod reverts;

pub use reverts::{Revert, RevertRules};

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
/// Default of `revert_retries`: half a minute at the default pace.
pub const DEFAULT_REVERT_RETRIES: u32 = 90;
/// Code ceiling of `revert_retries`.
pub const MAX_REVERT_RETRIES: u32 = 100_000;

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
    /// Ticks before a change that could not be made is tried again.
    pub retry_ticks: u32,
    /// Tries of a change a player stands in the way of, after the first, before it is dropped.
    pub retries: u32,
}

impl Default for ScheduleLimits {
    fn default() -> Self {
        Self {
            per_tick: DEFAULT_SCHEDULED_CHANGES_PER_TICK,
            per_chunk: DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK,
            max_per_chunk: DEFAULT_MAX_SCHEDULED_PER_CHUNK,
            retry_ticks: DEFAULT_REVERT_RETRY_TICKS,
            retries: DEFAULT_REVERT_RETRIES,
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
    /// Changes made.
    pub made: u64,
    /// Dropped: the cell no longer held the state that owed it.
    pub stale: u64,
    /// Dropped: a player stood in the way at every try. The block stays as it is until its
    /// chunk loads again.
    pub given_up: u64,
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
    /// Times a player stood in the way.
    tries: u32,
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
                    tries: 0,
                },
            );
        }
    }

    /// `chunk` entered the world, its cells `owed` a change since before (each with its state,
    /// read by `block`): due at once, the time left when it was unloaded is not kept.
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
                self.add(
                    pos,
                    Owed {
                        due: now,
                        state,
                        tries: 0,
                    },
                );
            }
        }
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

    /// Whether `edit` of `pos` would leave a change owed in a chunk that holds `max` already:
    /// refused, so a block is never pressed without its revert.
    pub(crate) fn refuses(
        &self,
        registry: &BlockRegistry,
        edit: Edit,
        pos: BlockPos,
        max: usize,
    ) -> bool {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk).is_some_and(|pending| {
            pending.cells.len() >= max && !pending.cells.contains_key(&local)
        }) && self.reverts.owed_after(registry, edit)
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
        if self.not_saving || scheduled.is_empty() {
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

    /// Makes the change `pos` is owed, or puts it off.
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
        let chunk = pos.chunk();
        let again = ctx.now.saturating_add(limits.retry_ticks.max(1));
        let cell = Cell::single(revert.to);
        if obstructs_player(ctx.world, ctx.registry, pos, cell, bodies) {
            if owed.tries < limits.retries {
                scheduled.add(
                    pos,
                    Owed {
                        due: again,
                        tries: owed.tries + 1,
                        ..owed
                    },
                );
            } else {
                scheduled.given_up = scheduled.given_up.saturating_add(1);
            }
            return;
        }
        // Past the modified chunks' bounds it waits for room, however long: no one's fault. No
        // player pays for it, so it shares the flows' bound: blocks left pressed in many chunks
        // would else fill, as they load again, the room kept for the others.
        if !ctx.residency.admits_flow(chunk, ctx.caps) {
            scheduled.add(pos, Owed { due: again, ..owed });
            return;
        }
        // Checked before the world changes, as for an edit (audit F02-A).
        if ctx.messages.revision(chunk).is_none() {
            error!(
                ?chunk,
                "a loaded chunk has no cached message: a scheduled change dropped"
            );
            return;
        }
        let Some((_, [_, fluid])) = ctx.world.write_cell(ctx.registry, pos, cell) else {
            return;
        };
        // As an edit: the chunk must not unload before the change is saved.
        ctx.residency.mark_modified_by_flow(chunk);
        self.record(ctx.messages, pos, cell, fluid);
        scheduled.made = scheduled.made.saturating_add(1);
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
