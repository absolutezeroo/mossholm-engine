//! The checkpoint scheduler (step S4b-6a of `reports/Chunk persistence S4b.md`): the optional
//! checkpoints a tick adds beyond the due ones, within `chunk_checkpoints_per_tick`, class by
//! class (see the parent module's documentation): chunks the unloading waits for, then the
//! longest journals past `max_journal_rows`, then journals older than
//! `chunk_checkpoint_age_ticks`, then the first saves of explored chunks.

use std::collections::{BTreeSet, Bound};

use game_persistence::TickBatch;
use game_sim::Tick;
use game_voxel::ChunkPos;

use super::super::{ChunkMessages, WorldLimits};
use super::{ChunkSaves, checkpoint_of};
use bevy::log::error;

/// Default checkpoints the scheduler adds to a tick, beyond the ones an edit makes due
/// (server setting `chunk_checkpoints_per_tick`): the generation rate (64 acquires a tick),
/// so explored chunks are saved as fast as they appear. About 1 to 2 ms of the writer's lock
/// a tick (`reports/Chunk persistence S4b.md`; measured in S4b-10).
pub const DEFAULT_CHECKPOINTS_PER_TICK: usize = 64;
/// Code ceiling of `chunk_checkpoints_per_tick`.
pub const MAX_CHECKPOINTS_PER_TICK: usize = 1_024;
/// Default explored chunks held past their unload delay for their first save, at most
/// (server setting `max_unload_waits`): 64 ticks of the default budget. Past it, an explored
/// chunk unloads without one, so a player outrunning the writer never piles chunks up.
pub const DEFAULT_MAX_UNLOAD_WAITS: usize = 4_096;
/// Code ceiling of `max_unload_waits`.
pub const MAX_UNLOAD_WAITS: usize = 65_536;
/// Default ticks a chunk's journal may grow before it gets a checkpoint, from its first row
/// (server setting `chunk_checkpoint_age_ticks`): five minutes.
pub const DEFAULT_CHECKPOINT_AGE_TICKS: u32 = 5 * 60 * game_sim::TICK_HZ;
/// Code ceiling of `chunk_checkpoint_age_ticks`: one hour.
pub const MAX_CHECKPOINT_AGE_TICKS: u32 = 3_600 * game_sim::TICK_HZ;
/// Default journal rows of all the loaded chunks together past which the chunks with the
/// longest journals get checkpoints first (server setting `max_journal_rows`).
pub const DEFAULT_MAX_JOURNAL_ROWS: usize = 100_000;
/// Floor of `max_journal_rows`: a tiny cap would turn the scheduler into a checkpoint per
/// edit.
pub const MIN_JOURNAL_ROWS: usize = 1_000;
/// Code ceiling of `max_journal_rows`.
pub const MAX_JOURNAL_ROWS_TOTAL: usize = 10_000_000;

/// What the checkpoint scheduler may add to a tick's batch ([`ChunkSaves::take_batch`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SaveSchedule {
    /// Checkpoints at most, beyond the due ones.
    pub budget: usize,
    /// A chunk whose journal is older than this many ticks gets one.
    pub age_ticks: u32,
    /// Past this many journal rows in all, the longest journals get one.
    pub max_journal_rows: usize,
    /// The current tick (journal ages).
    pub now: Tick,
}

impl SaveSchedule {
    /// The schedule of a tick at `now`. None while the server stops: the journal is enough
    /// to recover every edit, a chunk never edited is generated again identical, and the final
    /// save has seconds only (a full queue would let optional checkpoints eat them).
    pub(crate) fn of(limits: &WorldLimits, now: Tick, stopping: bool) -> Self {
        Self {
            budget: if stopping {
                0
            } else {
                limits.checkpoints_per_tick()
            },
            age_ticks: limits.checkpoint_age_ticks(),
            max_journal_rows: limits.max_journal_rows(),
            now,
        }
    }
}

impl ChunkSaves {
    /// Adds up to `schedule.budget` optional checkpoints to `batch`, class by class (see the
    /// module documentation), never a chunk already in it (a batch with two checkpoints of
    /// one chunk is refused by the writer).
    pub(super) fn schedule(
        &mut self,
        messages: &ChunkMessages,
        schedule: SaveSchedule,
        batch: &mut TickBatch,
        in_batch: &mut BTreeSet<ChunkPos>,
    ) {
        let mut budget = schedule.budget;
        // 1. Chunks the unload sweep waits to drop, round robin: under a sustained flight
        // every waiting chunk is served within `max_unload_waits / budget` ticks, never only
        // the smallest positions.
        {
            let waiting: Vec<ChunkPos> = after(&self.unload_waiting, self.unload_cursor)
                .take(budget)
                .collect();
            for pos in waiting {
                if budget == 0 {
                    break;
                }
                if !self.first_saves.contains(&pos) {
                    self.unload_waiting.remove(&pos);
                    continue;
                }
                if self.add_optional(pos, messages, batch, in_batch) {
                    budget -= 1;
                    self.unload_cursor = Some(pos);
                }
            }
        }
        // 2. The longest journals while all of them together exceed the cap.
        if budget > 0 && self.journal_total > schedule.max_journal_rows {
            // Most rows first, ties by position (the index's order): its head only.
            let longest: Vec<ChunkPos> = self
                .by_rows
                .iter()
                .map(|&(_, pos)| pos)
                .take(budget)
                .collect();
            for pos in longest {
                if budget == 0 || self.journal_total <= schedule.max_journal_rows {
                    break;
                }
                if self.add_optional(pos, messages, batch, in_batch) {
                    budget -= 1;
                }
            }
        }
        // 3. Journals older than the age, oldest first.
        if budget > 0 {
            let now = schedule.now;
            // Oldest first: the head of `age_order` until a journal younger than the age.
            let old: Vec<ChunkPos> = self
                .age_order
                .iter()
                .map(|&(_, pos)| pos)
                .take_while(|pos| {
                    self.dirty_since.get(pos).is_some_and(|&(since, _)| {
                        // Wrapping: ticks wrap after years.
                        now.0.wrapping_sub(since.0) >= schedule.age_ticks
                    })
                })
                .take(budget)
                .collect();
            for pos in old {
                if self.add_optional(pos, messages, batch, in_batch) {
                    budget -= 1;
                }
            }
        }
        // 4. First saves of explored chunks, round robin.
        if budget > 0 {
            let explored: Vec<ChunkPos> = after(&self.first_saves, self.first_save_cursor)
                .take(budget)
                .collect();
            // The last class: `take(budget)` already bounds it.
            for pos in explored {
                if self.add_optional(pos, messages, batch, in_batch) {
                    self.first_save_cursor = Some(pos);
                }
            }
        }
    }

    /// Adds a checkpoint of `pos` to `batch` if it has none yet and is loaded; returns whether
    /// it did. A chunk not in `messages` is not loaded any more: forgotten.
    fn add_optional(
        &mut self,
        pos: ChunkPos,
        messages: &ChunkMessages,
        batch: &mut TickBatch,
        in_batch: &mut BTreeSet<ChunkPos>,
    ) -> bool {
        if in_batch.contains(&pos) {
            return false;
        }
        if !messages.0.contains_key(&pos) {
            self.forget(pos);
            return false;
        }
        let Some(checkpoint) = checkpoint_of(messages, pos) else {
            // Never: a cached chunk is always a `ChunkData` with a valid payload. Not
            // scheduled again by age or first save.
            error!(
                ?pos,
                "a loaded chunk has no bytes to save: checkpoint skipped"
            );
            // Out of every class: never tried again each tick.
            self.clear_dirty(pos);
            self.set_rows(pos, Some(0));
            self.first_saves.remove(&pos);
            self.unload_waiting.remove(&pos);
            return false;
        };
        self.checkpointed(pos);
        in_batch.insert(pos);
        batch.checkpoints.push(checkpoint);
        true
    }
}

/// The keys of `set` from the one after `cursor` to the last, then from the first: each key
/// once (`round_robin` for a set).
fn after(
    set: &BTreeSet<ChunkPos>,
    cursor: Option<ChunkPos>,
) -> impl Iterator<Item = ChunkPos> + '_ {
    let start = cursor.map_or(Bound::Unbounded, Bound::Excluded);
    set.range((start, Bound::Unbounded))
        .chain(set.iter())
        .copied()
        .take(set.len())
}
