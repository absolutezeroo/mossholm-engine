//! Chunk saves, tick side (steps S4b-4 and S4b-6a of `reports/Chunk persistence S4b.md`;
//! ADR 0006 amendment of 2026-12-10 "chunk persistence design"; ADR 0024's ordered stream).
//!
//! Every accepted edit is journaled: [`ChunkSaves`] collects the tick's rows, and
//! [`commit_chunk_saves`] (in `PostUpdate`, after every edit of the tick) sends them as one
//! `Request::CommitTick`, with the checkpoints due: a chunk with no checkpoint on disk yet
//! gets one **in the same transaction as its first edit**, so the journal never holds rows
//! of a chunk the database has no bytes for (those would be quarantined at load).
//!
//! The **checkpoint scheduler** (step S4b-6a) adds up to `chunk_checkpoints_per_tick`
//! optional checkpoints to each tick's batch, never two of one chunk, in this order: chunks
//! the unload sweep waits to drop that still need a first save, then the longest journals
//! while all the loaded chunks' rows together exceed `max_journal_rows`, then journals older
//! than `chunk_checkpoint_age_ticks` (oldest first), then the **first save** of each explored
//! chunk (generated and integrated with nothing on disk; round robin). A chunk never edited is
//! saved too, so a later generator version cannot change terrain players have seen. No first
//! saves while the server stops: such a chunk is generated again identical, and the final
//! save has seconds only.
//!
//! The unconfirmed map holds every chunk with a journal row or a checkpoint not confirmed by
//! the writer: `None` until its batch is sent (a batch a full queue refused included), then
//! the `CommitTick` that carries its latest save. Only the confirmation of **that request**
//! clears it (the writer is FIFO: every earlier request is confirmed too). A chunk is never
//! unloaded while unconfirmed or waiting for its first save (`unload.rs`), and never loaded
//! from the database while unconfirmed (`generation.rs`: a load would read older bytes).
//!
//! The server never drops a journal row: when the writer's queue is full, the batch is kept
//! and sent first at the next tick, and edits are refused meanwhile; when a commit fails, the
//! writer refuses every later tick (`DbError::JournalHalted`) and edits are refused for good
//! (an operator alert): the database stays a prefix of the game's history.

use std::collections::{BTreeMap, BTreeSet};

use bevy::log::{error, info, warn};
use bevy::prelude::*;
use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, DbClient, JournalEdit, Outcome, Reply, Request, RequestId,
    SendError, TickBatch,
};
use game_protocol::WorldToClient;
use game_sim::Tick;
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision};

use super::{ChunkMessages, WorldDatabase, WorldLimits};
use crate::shutdown::{FinalSave, Stopping};

mod schedule;

pub(crate) use schedule::SaveSchedule;
pub use schedule::{
    DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_MAX_JOURNAL_ROWS,
    DEFAULT_MAX_UNLOAD_WAITS, MAX_CHECKPOINT_AGE_TICKS, MAX_CHECKPOINTS_PER_TICK,
    MAX_JOURNAL_ROWS_TOTAL, MAX_UNLOAD_WAITS, MIN_JOURNAL_ROWS,
};

/// Default journal rows after which a chunk's next edit carries a checkpoint (server setting
/// `chunk_checkpoint_edits`): replaying 256 rows costs little, and a checkpoint every 256
/// edits of a chunk is rare.
pub const DEFAULT_CHECKPOINT_EDITS: usize = 256;
/// Code ceiling of `chunk_checkpoint_edits`: far below the loader's `MAX_JOURNAL_ROWS`, so a
/// chunk's journal never reaches it.
pub const MAX_CHECKPOINT_EDITS: usize = 4_096;
const _: () = assert!(MAX_CHECKPOINT_EDITS < game_persistence::MAX_JOURNAL_ROWS);

/// One accepted edit, as the edit handler hands it over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditRecord {
    pub pos: BlockPos,
    /// The chunk's revision once the edit is applied.
    pub revision: ChunkRevision,
    pub block: BlockId,
}

/// The tick's side of chunk persistence.
#[derive(Resource, Debug, Default)]
pub struct ChunkSaves {
    /// The tick's journal rows, in the order the edits were applied.
    edits: Vec<JournalEdit>,
    /// Chunks whose checkpoint the tick's batch must carry.
    due: BTreeSet<ChunkPos>,
    /// Loaded chunks with a checkpoint committed or queued (FIFO writer: a queued checkpoint
    /// commits before any later edit). Updated when queued, never when confirmed.
    on_disk: BTreeSet<ChunkPos>,
    /// Chunks with a journal row or a checkpoint the writer has not confirmed: `None` until
    /// the batch holding it is sent, then the `CommitTick` carrying its latest save. Entries
    /// stay after a halt: never confirmed, so never unloaded.
    unconfirmed: BTreeMap<ChunkPos, Option<RequestId>>,
    /// Journal rows of each loaded chunk since its last checkpoint (read back at load, then
    /// counted): past `chunk_checkpoint_edits`, its next edit carries a checkpoint, which
    /// deletes them. Without it a chunk loaded from disk never got a checkpoint again, and
    /// its journal grew across sessions until the loader quarantined it.
    journal_rows: BTreeMap<ChunkPos, usize>,
    /// The sum of `journal_rows` (the scheduler's global cap).
    journal_total: usize,
    /// Chunks with journal rows since their last checkpoint, with the tick of the first one
    /// (or of their load, for rows read back) and its place in `age_order`: the age rule.
    dirty_since: BTreeMap<ChunkPos, (Tick, u64)>,
    /// `dirty_since` in the order the chunks became dirty (oldest first, a counter rather
    /// than the wrapping tick): the age rule looks at its head only.
    age_order: BTreeSet<(u64, ChunkPos)>,
    /// The next place in `age_order`.
    dirty_seq: u64,
    /// The chunks with journal rows, longest journal first (ties by position): the global
    /// cap looks at its head only.
    by_rows: BTreeSet<(std::cmp::Reverse<usize>, ChunkPos)>,
    /// Explored chunks unloaded without their first save because `max_unload_waits` chunks
    /// were already held for theirs (generated again identical when needed; a sign the
    /// saves fall behind the players' moves).
    pub first_saves_dropped: u64,
    /// Explored chunks (generated and integrated with nothing on disk) waiting for their
    /// first save.
    first_saves: BTreeSet<ChunkPos>,
    /// Chunks the unload sweep wants to drop that still need their first save: served first.
    unload_waiting: BTreeSet<ChunkPos>,
    /// The last chunk given its first save: the next tick starts after it.
    first_save_cursor: Option<ChunkPos>,
    /// The last chunk the unload class saved: the next tick starts after it.
    unload_cursor: Option<ChunkPos>,
    /// The latest tick the resource was told of (the age of rows read back at load).
    now: Tick,
    /// `CommitTick` requests not answered yet, with the chunks each one carries.
    commits: BTreeMap<RequestId, Vec<ChunkPos>>,
    /// A batch the full queue refused: sent first at the next tick.
    carry: Option<TickBatch>,
    /// A commit failed or the database is gone: nothing more is saved.
    halted: bool,
}

impl ChunkSaves {
    /// Edits may be accepted: they will be journaled (the writer keeps up, nothing failed).
    pub fn accepts_edits(&self) -> bool {
        !self.halted && self.carry.is_none()
    }

    /// Nothing more can be saved: edits are refused for the rest of the run.
    pub fn halted(&self) -> bool {
        self.halted
    }

    /// Rows or due checkpoints not handed to the writer yet (the final save runs
    /// [`FinalSave`] again while a full queue keeps them here). The scheduler's optional
    /// checkpoints never count: they must not hold the final save back.
    pub fn has_unsent(&self) -> bool {
        !self.halted && (self.carry.is_some() || !self.edits.is_empty() || !self.due.is_empty())
    }

    /// `pos` was read back from the database with `journal_rows` rows after its checkpoint:
    /// its checkpoint is on disk, its next edit needs none until the journal reaches
    /// `chunk_checkpoint_edits`.
    pub(crate) fn mark_on_disk(&mut self, pos: ChunkPos, journal_rows: usize) {
        self.on_disk.insert(pos);
        self.first_saves.remove(&pos);
        self.set_rows(pos, Some(journal_rows));
        if journal_rows > 0 {
            // The rows are older, but their age counts from the load: a restart does not make
            // every journal due at once.
            let now = self.now;
            self.mark_dirty(pos, now);
        }
    }

    /// `pos` was generated and integrated with nothing on disk (explored): the scheduler
    /// gives it its first save. Nothing to do for a chunk already on disk, or once halted
    /// (nothing more is saved: a chunk never edited is generated again identical).
    pub(crate) fn mark_explored(&mut self, pos: ChunkPos) {
        if !self.halted && !self.on_disk.contains(&pos) {
            self.first_saves.insert(pos);
        }
    }

    /// `pos` was unloaded: forget what was known of it, so these maps stay the size of the
    /// chunks in memory; a later load marks it again with the journal it reads back. Its
    /// unconfirmed entry stays until confirmed (the unload sweep never drops an unconfirmed
    /// chunk anyway).
    pub(crate) fn forget(&mut self, pos: ChunkPos) {
        self.on_disk.remove(&pos);
        self.set_rows(pos, None);
        self.clear_dirty(pos);
        self.first_saves.remove(&pos);
        self.unload_waiting.remove(&pos);
    }

    /// Sets chunk `pos`'s journal rows (`None`: forgotten), keeping `journal_total` and
    /// `by_rows` in step.
    fn set_rows(&mut self, pos: ChunkPos, rows: Option<usize>) {
        let before = match rows {
            Some(rows) => self.journal_rows.insert(pos, rows),
            None => self.journal_rows.remove(&pos),
        }
        .unwrap_or(0);
        let after = rows.unwrap_or(0);
        self.journal_total = self
            .journal_total
            .saturating_sub(before)
            .saturating_add(after);
        if before > 0 {
            self.by_rows.remove(&(std::cmp::Reverse(before), pos));
        }
        if after > 0 {
            self.by_rows.insert((std::cmp::Reverse(after), pos));
        }
    }

    /// `pos` has journal rows from `now` on (kept if it had some already).
    fn mark_dirty(&mut self, pos: ChunkPos, now: Tick) {
        if !self.dirty_since.contains_key(&pos) {
            self.dirty_seq = self.dirty_seq.wrapping_add(1);
            self.dirty_since.insert(pos, (now, self.dirty_seq));
            self.age_order.insert((self.dirty_seq, pos));
        }
    }

    /// `pos` has no journal rows any more.
    fn clear_dirty(&mut self, pos: ChunkPos) {
        if let Some((_, seq)) = self.dirty_since.remove(&pos) {
            self.age_order.remove(&(seq, pos));
        }
    }

    /// Something of `pos` (a journal row or a checkpoint) is recorded and not confirmed by
    /// the writer yet: its bytes on disk are older than in memory.
    pub fn is_unconfirmed(&self, pos: ChunkPos) -> bool {
        self.unconfirmed.contains_key(&pos)
    }

    /// `pos` has a checkpoint committed or queued (FIFO writer): with
    /// [`is_unconfirmed`](Self::is_unconfirmed) false, every edit of it is on disk.
    pub fn is_on_disk(&self, pos: ChunkPos) -> bool {
        self.on_disk.contains(&pos)
    }

    /// `pos` was explored and is not saved yet.
    pub fn needs_first_save(&self, pos: ChunkPos) -> bool {
        self.first_saves.contains(&pos)
    }

    /// `pos` is wanted again (a stream holds it, or it is pinned): it no longer waits to be
    /// unloaded, so it leaves the unload class and frees its place under `max_unload_waits`
    /// (it keeps its first save, served later by its own class).
    pub(crate) fn cancel_unload_wait(&mut self, pos: ChunkPos) {
        self.unload_waiting.remove(&pos);
    }

    /// The current tick: rows read back by the next `mark_on_disk` count their age from it.
    pub(crate) fn set_now(&mut self, now: Tick) {
        self.now = now;
    }

    /// The unload sweep wants to drop `pos`, which is confirmed: returns whether it must wait
    /// for its first save. If so, the scheduler serves it before anything else. With
    /// `max_waits` chunks already held for theirs, it is released instead (counted in
    /// `first_saves_dropped`, one warning per run) and unloads like a chunk never explored:
    /// chunks left behind faster than the writer saves them never pile up in memory, and a
    /// chunk never edited is generated again identical.
    pub(crate) fn wants_unload(&mut self, pos: ChunkPos, max_waits: usize) -> bool {
        if !self.first_saves.contains(&pos) {
            return false;
        }
        if self.unload_waiting.contains(&pos) {
            return true;
        }
        if self.unload_waiting.len() < max_waits {
            self.unload_waiting.insert(pos);
            return true;
        }
        if self.first_saves_dropped == 0 {
            warn!(
                max_waits,
                "explored chunks unload without their first save: the saves fall behind \
                 (see `chunk_checkpoints_per_tick` and `max_unload_waits`)"
            );
        }
        self.first_saves_dropped = self.first_saves_dropped.saturating_add(1);
        self.first_saves.remove(&pos);
        false
    }

    /// The journal rows waiting for this tick's commit.
    pub fn queued_edits(&self) -> usize {
        self.edits.len()
    }

    /// Journal rows of loaded chunk `pos` since its last checkpoint (0 if unknown).
    pub fn journal_rows(&self, pos: ChunkPos) -> usize {
        self.journal_rows.get(&pos).copied().unwrap_or(0)
    }

    /// Journals `edits`, in order, at tick `now`. The first edit of a chunk with nothing on
    /// disk, or the edit that brings its journal to `checkpoint_edits` rows, makes its
    /// checkpoint due this tick: a chunk's journal stays bounded whatever the edits and the
    /// sessions.
    pub fn record(
        &mut self,
        edits: impl IntoIterator<Item = EditRecord>,
        checkpoint_edits: usize,
        now: Tick,
    ) {
        self.now = now;
        for EditRecord {
            pos,
            revision,
            block,
        } in edits
        {
            let (chunk, local) = pos.split();
            let Some(key) = ChunkKey::of(chunk) else {
                // Never: an accepted edit is always in the world (`check_and_apply`). Applied
                // and not journaled, it lives in memory only: halt, so its chunk (modified)
                // is never unloaded behind older bytes, as for an unjournaled edit.
                error!(?pos, "an applied edit is outside the saved world");
                self.halt("an applied edit is outside the saved world");
                continue;
            };
            let rows = self.journal_rows(chunk).saturating_add(1);
            self.set_rows(chunk, Some(rows));
            self.mark_dirty(chunk, now);
            self.unconfirmed.insert(chunk, None);
            if !self.on_disk.contains(&chunk) || rows >= checkpoint_edits {
                self.due.insert(chunk);
            }
            self.edits.push(JournalEdit {
                chunk: key,
                revision,
                local,
                block,
            });
        }
    }

    /// The bookkeeping of a checkpoint of `pos` put in the tick's batch: it deletes every
    /// journal row of the chunk, and commits before any later edit (FIFO writer).
    fn checkpointed(&mut self, pos: ChunkPos) {
        self.unconfirmed.insert(pos, None);
        self.set_rows(pos, Some(0));
        self.clear_dirty(pos);
        self.first_saves.remove(&pos);
        self.unload_waiting.remove(&pos);
        self.on_disk.insert(pos);
    }

    /// The batch to send: a refused one first, else the tick's rows, its due checkpoints and
    /// the scheduler's optional ones (each at the chunk's revision and bytes at the end of the
    /// tick, from `messages`).
    pub(crate) fn take_batch(
        &mut self,
        messages: &ChunkMessages,
        schedule: SaveSchedule,
    ) -> Option<TickBatch> {
        if let Some(carry) = self.carry.take() {
            return Some(carry);
        }
        self.now = schedule.now;
        let mut batch = TickBatch {
            edits: std::mem::take(&mut self.edits),
            checkpoints: Vec::new(),
            ..Default::default()
        };
        let mut in_batch = BTreeSet::new();
        for pos in std::mem::take(&mut self.due) {
            match checkpoint_of(messages, pos) {
                Some(checkpoint) => {
                    self.checkpointed(pos);
                    in_batch.insert(pos);
                    batch.checkpoints.push(checkpoint);
                }
                None => {
                    // Never: an edited chunk is loaded with its message. Its rows without a
                    // checkpoint would be quarantined at the next load: stop saving instead.
                    error!(?pos, "an edited chunk has no bytes to save");
                    self.halt("an edited chunk has no bytes to save");
                    return None;
                }
            }
        }
        // Optional checkpoints only while the writer keeps up (at most the previous tick's
        // commit unanswered): they must never delay the journal, which edits wait for.
        if self.commits.len() <= 1 {
            self.schedule(messages, schedule, &mut batch, &mut in_batch);
        }
        (!batch.is_empty()).then_some(batch)
    }

    /// Sends this tick's batch (or the one the full queue refused).
    #[expect(
        clippy::result_large_err,
        reason = "a full queue gives the whole request back (`SendError::Full`) so the tick keeps its batch: boxing it would allocate every tick for nothing"
    )]
    fn send(&mut self, client: &mut DbClient, messages: &ChunkMessages, schedule: SaveSchedule) {
        self.send_with(messages, schedule, |request| client.try_send(request));
    }

    /// [`send`](Self::send) through `try_send` (the world database's `DbClient::try_send`, or a
    /// fake writer in tests).
    pub(crate) fn send_with(
        &mut self,
        messages: &ChunkMessages,
        schedule: SaveSchedule,
        try_send: impl FnOnce(Request) -> Result<RequestId, SendError>,
    ) {
        if self.halted {
            // Edits are refused: only rows recorded before the halt can be here.
            self.edits.clear();
            self.due.clear();
            return;
        }
        let behind = self.carry.is_some();
        let Some(batch) = self.take_batch(messages, schedule) else {
            return;
        };
        let chunks = batch_chunks(&batch);
        match try_send(Request::CommitTick(batch)) {
            Ok(id) => {
                // Their latest save rides on this request: only its confirmation clears them.
                for &pos in &chunks {
                    self.unconfirmed.insert(pos, Some(id));
                }
                self.commits.insert(id, chunks);
                if behind {
                    info!("the world database caught up: edits are accepted again");
                }
            }
            Err(SendError::Full(request)) => {
                // Their entries stay `None` (not sent) until the carried batch goes.
                if let Request::CommitTick(batch) = request {
                    self.carry = Some(batch);
                }
                if !behind {
                    warn!(
                        "the world database is behind (its queue is full): edits are refused \
                         until it catches up"
                    );
                }
            }
            Err(SendError::Closed(_)) => {
                self.halt("the world database has stopped");
            }
        }
    }

    /// Without a world database (tests): nothing is kept, nothing waits for a save.
    fn discard(&mut self) {
        self.edits.clear();
        self.due.clear();
        self.unconfirmed.clear();
        // The journal index, whole (rows, their total and both orders stay in step).
        self.journal_rows.clear();
        self.journal_total = 0;
        self.by_rows.clear();
        self.dirty_since.clear();
        self.age_order.clear();
        self.first_saves.clear();
        self.unload_waiting.clear();
    }

    /// Handles `reply` if it answers one of this resource's commits; `false` otherwise.
    pub fn on_reply(&mut self, reply: &Reply) -> bool {
        let Some(chunks) = self.commits.remove(&reply.id) else {
            return false;
        };
        match &reply.result {
            Ok(Outcome::TickCommitted(_)) => {
                for pos in chunks {
                    // A later request may carry a newer save of the chunk: only the
                    // confirmation of the last one clears it.
                    if self.unconfirmed.get(&pos) == Some(&Some(reply.id)) {
                        self.unconfirmed.remove(&pos);
                    }
                }
            }
            Ok(other) => {
                self.halt(&format!(
                    "the world database answered {other:?} to a tick commit"
                ));
            }
            Err(e) => self.halt(&e.to_string()),
        }
        true
    }

    /// Stops every later save (one operator alert): edits are refused from now on. The
    /// unconfirmed chunks stay so (never unloaded); the explored ones waiting for a first save
    /// are released (generated again identical: they may be unloaded).
    pub(crate) fn halt(&mut self, why: &str) {
        if !self.halted {
            error!(
                why,
                "operator alert: chunk saves failed; edits are refused for the rest of this \
                 run (everything committed before is safe; restart the server)"
            );
        }
        self.halted = true;
        self.carry = None;
        self.first_saves.clear();
        self.unload_waiting.clear();
    }
}

/// Every chunk `batch` holds a row or a checkpoint of, once each.
fn batch_chunks(batch: &TickBatch) -> Vec<ChunkPos> {
    let mut chunks: Vec<ChunkPos> = batch
        .edits
        .iter()
        .map(|edit| edit.chunk.pos())
        .chain(
            batch
                .checkpoints
                .iter()
                .map(|checkpoint| checkpoint.chunk.pos()),
        )
        .collect();
    chunks.sort_unstable();
    chunks.dedup();
    chunks
}

/// The checkpoint of chunk `pos` as `messages` holds it now.
fn checkpoint_of(messages: &ChunkMessages, pos: ChunkPos) -> Option<Checkpoint> {
    let WorldToClient::ChunkData {
        revision, payload, ..
    } = messages.0.get(&pos)?
    else {
        return None;
    };
    Some(Checkpoint {
        chunk: ChunkKey::of(pos)?,
        revision: *revision,
        blob: ChunkBlob::from_payload(payload)?,
    })
}

/// Sends the tick's chunk saves, in `PostUpdate`, after every edit of the tick. Also in
/// [`FinalSave`], which runs until its batch is queued; while the server stops, the scheduler
/// gives no first saves. Without a world database (tests), nothing is kept.
pub(crate) fn commit_chunk_saves(
    mut saves: ResMut<'_, ChunkSaves>,
    database: Option<ResMut<'_, WorldDatabase>>,
    messages: Res<'_, ChunkMessages>,
    (limits, tick, stopping): (
        Option<Res<'_, WorldLimits>>,
        Option<Res<'_, Tick>>,
        Option<Res<'_, Stopping>>,
    ),
) {
    let limits = limits.map_or_else(WorldLimits::default, |limits| *limits);
    let schedule = SaveSchedule::of(
        &limits,
        tick.map_or(Tick(0), |tick| *tick),
        stopping.is_some(),
    );
    match database {
        Some(mut database) => saves.send(&mut database.0, &messages, schedule),
        None => saves.discard(),
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ChunkSaves>()
        .add_systems(PostUpdate, commit_chunk_saves)
        .add_systems(FinalSave, commit_chunk_saves);
}

#[cfg(test)]
mod tests;
