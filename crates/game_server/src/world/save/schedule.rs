//! The checkpoint scheduler (step S4b-6a of `reports/Chunk persistence S4b.md`): the optional
//! checkpoints a tick adds beyond the due ones, within `chunk_checkpoints_per_tick`, class by
//! class (see the parent module's documentation): chunks the unloading waits for, then the
//! longest journals past `max_journal_rows`, then journals older than
//! `chunk_checkpoint_age_ticks`, then the first saves of explored chunks.

use std::collections::BTreeSet;

use bevy::log::error;
use game_persistence::TickBatch;
use game_sim::Tick;

use super::clock::ClockTurn;
use super::{ChunkSaves, RealmBytes, checkpoint_from};
use crate::realm::RealmChunk;
use crate::streaming::ChunkBytes as _;
use crate::world::{WorldClock, WorldLimits};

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

/// What the checkpoint scheduler may add to a tick's batch ([`ChunkSaves::take_batch`]), and the
/// clock the batch carries.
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
    /// The world's clock at the end of the tick, and how long it may go without being saved
    /// (`clock.rs`); `None` without one (tests).
    pub clock: Option<ClockTurn>,
}

impl SaveSchedule {
    /// The schedule of a tick at `now`, the world's clock at `clock`. No checkpoint while the
    /// server stops: the journal is enough to recover every edit, and the final save has seconds
    /// only (a full queue would let optional checkpoints eat them). What is left of them goes to
    /// the first saves (`schedule::SavingExplored`).
    pub(crate) fn of(
        limits: &WorldLimits,
        now: Tick,
        clock: Option<WorldClock>,
        stopping: bool,
    ) -> Self {
        Self {
            budget: if stopping {
                0
            } else {
                limits.checkpoints_per_tick()
            },
            age_ticks: limits.checkpoint_age_ticks(),
            max_journal_rows: limits.max_journal_rows(),
            now,
            clock: clock.map(|clock| ClockTurn::of(clock, limits, stopping)),
        }
    }
}

impl ChunkSaves {
    /// Adds up to `schedule.budget` optional checkpoints to `batch`, class by class (see the
    /// module documentation), never a chunk already in it (a batch with two checkpoints of
    /// one chunk is refused by the writer).
    pub(super) fn schedule(
        &mut self,
        bytes: &mut impl RealmBytes,
        schedule: SaveSchedule,
        batch: &mut TickBatch,
        in_batch: &mut BTreeSet<RealmChunk>,
    ) {
        let mut budget = schedule.budget;
        // 1. Chunks the unload sweep waits to drop, round robin: under a sustained flight
        // every waiting chunk is served within `max_unload_waits / budget` ticks, never only
        // the smallest positions.
        for chunk in self.first_saves.unload_turn(budget) {
            if budget == 0 {
                break;
            }
            if !self.first_saves.needs(chunk) {
                // Saved since it started waiting (read back from the database).
                self.first_saves.cancel_unload_wait(chunk);
                continue;
            }
            if self.add_optional(chunk, bytes, batch, in_batch) {
                budget -= 1;
                self.first_saves.served_unload(chunk);
            }
        }
        // 2. The longest journals while all of them together exceed the cap.
        if budget > 0 && self.journal.total() > schedule.max_journal_rows {
            // Most rows first, ties by position (the index's order): its head only.
            let longest: Vec<RealmChunk> = self
                .journal
                .longest_first()
                .map(|(_, chunk)| chunk)
                .take(budget)
                .collect();
            for chunk in longest {
                if budget == 0 || self.journal.total() <= schedule.max_journal_rows {
                    break;
                }
                if self.add_optional(chunk, bytes, batch, in_batch) {
                    budget -= 1;
                }
            }
        }
        // 3. Journals older than the age, oldest first (the head of the age order).
        if budget > 0 {
            let old: Vec<RealmChunk> = self
                .journal
                .older_than(schedule.now, schedule.age_ticks)
                .take(budget)
                .collect();
            for chunk in old {
                if self.add_optional(chunk, bytes, batch, in_batch) {
                    budget -= 1;
                }
            }
        }
        // 4. First saves of explored chunks, round robin.
        if budget > 0 {
            // The last class: the turn's length already bounds it.
            for chunk in self.first_saves.first_turn(budget) {
                if self.add_optional(chunk, bytes, batch, in_batch) {
                    self.first_saves.served_first(chunk);
                }
            }
        }
    }

    /// Adds a checkpoint of `chunk` to `batch` if it has none yet and is loaded; returns whether
    /// it did. A chunk not in `bytes` is not loaded any more: forgotten. One that changed since
    /// it was encoded, with no room left this tick to encode it again, keeps its place for the
    /// next ticks.
    fn add_optional(
        &mut self,
        chunk: RealmChunk,
        bytes: &mut impl RealmBytes,
        batch: &mut TickBatch,
        in_batch: &mut BTreeSet<RealmChunk>,
    ) -> bool {
        if in_batch.contains(&chunk) {
            return false;
        }
        let RealmChunk { realm, pos } = chunk;
        let Some(mut bytes) = bytes.of(realm).filter(|bytes| bytes.is_loaded(pos)) else {
            self.drop_chunk(chunk);
            return false;
        };
        if !bytes.has_room(pos) {
            return false;
        }
        let message = bytes.current(pos);
        let Some(checkpoint) = message.and_then(|message| checkpoint_from(realm, message)) else {
            // A cached chunk is always a `ChunkData`: its bytes could not be made (no memory).
            // Not scheduled again by age or first save; its journal rows stay in the database.
            error!(
                ?chunk,
                "a loaded chunk has no bytes to save: checkpoint skipped"
            );
            // Out of every class: never tried again each tick.
            self.journal.clear_dirty(chunk);
            self.journal.set_rows(chunk, Some(0));
            self.first_saves.remove(chunk);
            return false;
        };
        self.checkpointed(chunk);
        in_batch.insert(chunk);
        batch.checkpoints.push(checkpoint);
        true
    }
}
