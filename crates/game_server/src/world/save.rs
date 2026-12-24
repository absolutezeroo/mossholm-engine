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
//! (an operator alert, and the players are told: `told.rs`): the database stays a prefix of the
//! game's history. The writer itself tries a commit again first when the disk or a lock refused
//! it (`db_commit_retry_ms`): only what lasted comes here.
//!
//! The tick's player rows (step S4c-5a: players created and joined) ride the same batch
//! (`players.rs`), with their own confirmations: a player's row is loaded back only once
//! every save of it is confirmed (INV-28), and a halt stops them with the chunks.
//!
//! The world's clock rides every batch, and goes alone when nothing else is saved for a while
//! (`clock.rs`, step K7).
//!
//! [`ChunkSaves`] is made of four parts with their own invariants: the journal index
//! (`journal.rs`), the confirmations (`confirm.rs`, one map for chunks, one for players), the
//! first saves (`first_save.rs`) and the player rows (`players.rs`), beside the clock.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, ColumnKey, DbClient, JournalEdit, NewPlayer, Outcome,
    PermissionChange, PlayerJoin, PlayerSave, Reply, Request, RequestId, SendError, SkyRow,
    SkyWrite, SurfaceWrite, TickBatch, TimedRelease, TimedWrite,
};
use game_protocol::{ChunkPayload, PlayerId, WorldToClient};
use game_sim::{Tick, VoxelWorld};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision};

use super::{
    ChunkBytes, ChunkMessages, CurrentBytes, StaleChunks, WorldClock, WorldDatabase, WorldLimits,
};
use crate::edit::TimedRows;
use crate::schedule::ServerSet;
use crate::shutdown::{FinalSave, Stopping};

mod clock;
mod confirm;
mod first_save;
mod journal;
mod players;
mod schedule;
mod told;

use clock::ClockSaves;
pub use clock::{
    DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS, MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
    MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
};
use confirm::Confirmations;
use first_save::FirstSaves;
use journal::JournalIndex;
use players::{PlayerRows, batch_players};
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
    /// The cell's second part (step M4, ADR 0036 amendment: a mixed cell), air for a
    /// single block; journaled with the block (step M5).
    pub second: BlockId,
    /// The cell's fluid once the edit is applied (ADR 0047), air for none; journaled with the
    /// block.
    pub fluid: BlockId,
}

/// The tick's side of world persistence: chunk rows and, in the same batch, the player rows.
#[derive(Resource, Debug, Default)]
pub struct ChunkSaves {
    /// The tick's journal rows, in the order the edits were applied.
    edits: Vec<JournalEdit>,
    /// The tick's stored sky rows (ADR 0042 step L5): each chunk's latest, `None` to delete.
    /// Each comes from an edit of its chunk in the same tick, so it is confirmed with it.
    sky: BTreeMap<ChunkPos, Option<SkyRow>>,
    /// The tick's stored surface rows (ADR 0046 step L4): each chunk column's latest. Derived
    /// data like the sky rows: a lost row only makes the far view show the generated land
    /// there, so it keeps no chunk unconfirmed.
    surface: BTreeMap<ColumnKey, SurfaceWrite>,
    /// Chunk columns with a surface row the writer has not confirmed (the far view keeps
    /// their entries in memory until then: `ServerSurface::release_written`).
    surface_unconfirmed: Confirmations<ColumnKey>,
    /// The tick's rows of cells that change with time (ADR 0053, step K16): each cell's latest,
    /// `None` to delete.
    timed: TimedRows,
    /// When chunks with such cells left the loaded world, `None` for one that is back: each one's
    /// latest.
    released: BTreeMap<ChunkPos, Option<u64>>,
    /// The chunks out of the loaded world whose release is not confirmed: all else of them is.
    leaving: BTreeSet<ChunkPos>,
    /// Those that may be loaded again since the last [`Self::take_gone`].
    gone: Vec<ChunkPos>,
    /// Chunks whose checkpoint the tick's batch must carry.
    due: BTreeSet<ChunkPos>,
    /// Loaded chunks with a checkpoint committed or queued (FIFO writer: a queued checkpoint
    /// commits before any later edit). Updated when queued, never when confirmed.
    on_disk: BTreeSet<ChunkPos>,
    /// What the writer has not confirmed yet.
    confirmations: Confirmations<ChunkPos>,
    /// The tick's player rows and the players not confirmed yet.
    players: PlayerRows,
    /// Each loaded chunk's journal rows since its last checkpoint, and the scheduler's orders.
    journal: JournalIndex,
    /// Explored chunks waiting for their first save.
    first_saves: FirstSaves,
    /// What of the world's clock is not saved.
    clock: ClockSaves,
    /// The latest tick the resource was told of (the age of rows read back at load).
    now: Tick,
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

    /// Rows, due checkpoints or a due clock not handed to the writer yet (the final save runs
    /// [`FinalSave`] again while a full queue keeps them here). The scheduler's optional
    /// checkpoints never count: they must not hold the final save back.
    pub fn has_unsent(&self) -> bool {
        !self.halted
            && (self.carry.is_some()
                || !self.edits.is_empty()
                || !self.sky.is_empty()
                || !self.surface.is_empty()
                || !self.timed.is_empty()
                || !self.released.is_empty()
                || !self.due.is_empty()
                || self.players.has_pending()
                || self.clock.is_due())
    }

    /// `row`'s player was created this tick (its first login): its rows ride the tick's
    /// batch. Refused (`false`, nothing recorded) while halted, for a player id already
    /// waiting for its confirmation, or an identity already created in a batch not sent: the
    /// writer would refuse the batch (`InvalidBatch`, or the identity's key), which halts the
    /// saves for everyone. The caller refuses the login then.
    #[must_use]
    pub fn record_new_player(&mut self, row: NewPlayer) -> bool {
        if self.halted || self.is_player_unconfirmed(row.player) || !self.players.may_create(&row) {
            return false;
        }
        self.players.new_player(row);
        true
    }

    /// A player saved before joined this tick: its session bump rides the tick's batch.
    /// Refused (`false`, nothing recorded) while halted, or while something of the player is
    /// not confirmed (its row would be older than what the server holds, INV-28, and a second
    /// join from the same session would fail the commit as stale). The caller waits or
    /// refuses the login then.
    #[must_use]
    pub fn record_join(&mut self, join: PlayerJoin) -> bool {
        if self.halted || self.is_player_unconfirmed(join.player()) {
            return false;
        }
        self.players.join(join);
        true
    }

    /// `change` (a player's role or grant, step D5-5b2) rides the tick's batch, after the
    /// player rows, with its audit row; its target is unconfirmed until the request carrying
    /// it is confirmed (a join never loads grants older than the server's). Refused (`false`,
    /// nothing recorded) while halted: the change must then not be applied either.
    #[must_use]
    pub fn record_permission_change(&mut self, change: PermissionChange) -> bool {
        if self.halted {
            return false;
        }
        self.players.permission(change);
        true
    }

    /// `save` (a player's state at the end of the tick, in its current session) rides the
    /// tick's batch, replacing any save of that player not sent yet (step S4c-7). Refused
    /// (`false`, nothing recorded) while halted.
    #[must_use]
    pub fn record_player_save(&mut self, save: PlayerSave) -> bool {
        if self.halted {
            return false;
        }
        self.players.save(save);
        true
    }

    /// The player saves not sent yet (tests).
    #[cfg(test)]
    pub(crate) fn pending_player_saves(&self) -> Vec<PlayerSave> {
        self.players.pending_saves()
    }

    /// The count of player row events so far: date a player load with it when it starts
    /// ([`Self::player_changed_since`]).
    pub fn player_events(&self) -> u64 {
        self.players.events()
    }

    /// Whether a load of `player` started at event count `since` may be stale (review of
    /// D5-5b2, INV-28): something of it is unconfirmed, or a row of it was recorded or
    /// confirmed since (a row committed after the reader read would be missing from the
    /// answer: a permission change for a target joining, or offline, would be lost).
    pub fn player_changed_since(&self, player: PlayerId, since: u64) -> bool {
        self.is_player_unconfirmed(player) || self.players.touched_since(player, since)
    }

    /// Something of `player` is not confirmed by the writer yet: never load its row now (it
    /// would be older than what the server holds, INV-28). Stays true after a halt.
    pub fn is_player_unconfirmed(&self, player: PlayerId) -> bool {
        self.players.confirmations.contains(player)
    }

    /// `pos` was read back from the database with `journal_rows` rows after its checkpoint:
    /// its checkpoint is on disk, its next edit needs none until the journal reaches
    /// `chunk_checkpoint_edits`.
    pub(crate) fn mark_on_disk(&mut self, pos: ChunkPos, journal_rows: usize) {
        self.on_disk.insert(pos);
        self.first_saves.saved(pos);
        self.journal.set_rows(pos, Some(journal_rows));
        if journal_rows > 0 {
            // The rows are older, but their age counts from the load: a restart does not make
            // every journal due at once.
            self.journal.mark_dirty(pos, self.now);
        }
    }

    /// `pos` was generated and integrated with nothing on disk (explored): the scheduler
    /// gives it its first save. Nothing to do for a chunk already on disk, or once halted
    /// (nothing more is saved: a chunk never edited is generated again identical).
    pub(crate) fn mark_explored(&mut self, pos: ChunkPos) {
        if !self.halted && !self.on_disk.contains(&pos) {
            self.first_saves.explored(pos);
        }
    }

    /// `pos` was unloaded: forget what was known of it, so these maps stay the size of the
    /// chunks in memory; a later load marks it again with the journal it reads back. Its
    /// unconfirmed entry stays until confirmed (the unload sweep never drops an unconfirmed
    /// chunk anyway).
    pub(crate) fn forget(&mut self, pos: ChunkPos) {
        self.on_disk.remove(&pos);
        self.journal.set_rows(pos, None);
        self.journal.clear_dirty(pos);
        self.first_saves.remove(pos);
    }

    /// Something of `pos` (a journal row or a checkpoint) is recorded and not confirmed by
    /// the writer yet: its bytes on disk are older than in memory.
    pub fn is_unconfirmed(&self, pos: ChunkPos) -> bool {
        self.confirmations.contains(pos)
    }

    /// `pos` has a checkpoint committed or queued (FIFO writer): with
    /// [`is_unconfirmed`](Self::is_unconfirmed) false, every edit of it is on disk.
    pub fn is_on_disk(&self, pos: ChunkPos) -> bool {
        self.on_disk.contains(&pos)
    }

    /// `pos` was explored and is not saved yet.
    pub fn needs_first_save(&self, pos: ChunkPos) -> bool {
        self.first_saves.needs(pos)
    }

    /// Explored chunks unloaded without their first save because `max_unload_waits` chunks
    /// were already held for theirs (generated again identical when needed; a sign the saves
    /// fall behind the players' moves).
    pub fn first_saves_dropped(&self) -> u64 {
        self.first_saves.dropped()
    }

    /// `pos` is wanted again (a stream holds it, or it is pinned): it no longer waits to be
    /// unloaded, so it leaves the unload class and frees its place under `max_unload_waits`
    /// (it keeps its first save, served later by its own class).
    pub(crate) fn cancel_unload_wait(&mut self, pos: ChunkPos) {
        self.first_saves.cancel_unload_wait(pos);
    }

    /// The current tick: rows read back by the next `mark_on_disk` count their age from it.
    pub(crate) fn set_now(&mut self, now: Tick) {
        self.now = now;
    }

    /// The unload sweep wants to drop `pos`, which is confirmed: returns whether it must wait
    /// for its first save. If so, the scheduler serves it before anything else. With
    /// `max_waits` chunks already held for theirs, it is released instead (counted in
    /// [`first_saves_dropped`](Self::first_saves_dropped), one warning per run) and unloads
    /// like a chunk never explored: chunks left behind faster than the writer saves them
    /// never pile up in memory, and a chunk never edited is generated again identical.
    pub(crate) fn wants_unload(&mut self, pos: ChunkPos, max_waits: usize) -> bool {
        self.first_saves.wants_unload(pos, max_waits)
    }

    /// The journal rows waiting for this tick's commit.
    pub fn queued_edits(&self) -> usize {
        self.edits.len()
    }

    /// Journal rows of loaded chunk `pos` since its last checkpoint (0 if unknown).
    pub fn journal_rows(&self, pos: ChunkPos) -> usize {
        self.journal.rows(pos)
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
            second,
            fluid,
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
            let rows = self.journal.rows(chunk).saturating_add(1);
            self.journal.set_rows(chunk, Some(rows));
            self.journal.mark_dirty(chunk, now);
            self.confirmations.recorded(chunk);
            if !self.on_disk.contains(&chunk) || rows >= checkpoint_edits {
                self.due.insert(chunk);
            }
            self.edits.push(JournalEdit {
                chunk: key,
                revision,
                local,
                block,
                second,
                fluid,
            });
        }
    }

    /// What time changed of the chunk `pos` before it came (step K16), at tick `now`: journaled as
    /// edits are, or the chunk saved whole when they are as many as make its checkpoint due, whose
    /// bytes hold them: a field that comes back is one blob, not a row for each of its cells.
    /// Nothing while halted: what is on disk says as much, and the chunk may leave.
    pub(crate) fn record_arrival(
        &mut self,
        pos: ChunkPos,
        edits: &[EditRecord],
        checkpoint_edits: usize,
        now: Tick,
    ) {
        if self.halted {
            return;
        }
        let rows = self.journal.rows(pos).saturating_add(edits.len());
        if rows < checkpoint_edits && self.on_disk.contains(&pos) {
            self.record(edits.iter().copied(), checkpoint_edits, now);
        } else if !edits.is_empty() {
            self.now = now;
            self.confirmations.recorded(pos);
            self.due.insert(pos);
        }
    }

    /// The tick's rows of cells that change with time (`TimedUpdates::take_writes`): they ride the
    /// tick's batch, each time in them read from the world's clock no later than its own, and keep
    /// their chunk unconfirmed as a journal row does. Nothing while halted.
    pub(crate) fn record_timed(&mut self, rows: TimedRows) {
        if self.halted {
            return;
        }
        for ((pos, local), record) in rows {
            self.confirmations.recorded(pos);
            self.timed.insert((pos, local), record);
        }
    }

    /// The chunk `pos`, with such cells, left the loaded world at the tick `at` of the world's clock,
    /// or is back in it (`None`). It is not loaded again before that is confirmed. Nothing while
    /// halted.
    pub(crate) fn record_release(&mut self, pos: ChunkPos, at: Option<u64>) {
        if self.halted {
            return;
        }
        self.confirmations.recorded(pos);
        self.released.insert(pos, at);
        if at.is_some() {
            self.leaving.insert(pos);
        }
    }

    /// The chunks that left, and may be loaded again since the last call. A stream that came back
    /// to one before that passed it, as if it were being loaded.
    pub(crate) fn take_gone(&mut self) -> Vec<ChunkPos> {
        std::mem::take(&mut self.gone)
    }

    /// The tick's changes of stored sky rows (`ServerSky::take_rows`), after its edits: they
    /// ride the tick's batch, after its checkpoints, and keep their chunk unconfirmed (never
    /// unloaded) until that batch is confirmed, as a journal row does. Nothing while halted
    /// (edits are refused).
    pub fn record_sky(&mut self, rows: impl IntoIterator<Item = (ChunkPos, Option<SkyRow>)>) {
        if self.halted {
            return;
        }
        for (pos, row) in rows {
            self.confirmations.recorded(pos);
            self.sky.insert(pos, row);
        }
    }

    /// The tick's surface rows (`ServerSurface::take_writes`, ADR 0046 step L4): they ride the
    /// tick's batch after its sky rows, one per chunk column (a later one replaces an earlier
    /// one not sent yet). Nothing while halted.
    pub fn record_surface(&mut self, writes: impl IntoIterator<Item = SurfaceWrite>) {
        if self.halted {
            return;
        }
        for write in writes {
            self.surface_unconfirmed.recorded(write.column());
            self.surface.insert(write.column(), write);
        }
    }

    /// Chunk column `column` has a surface row recorded and not confirmed yet: a read starting
    /// now may not see it (after a halt, never confirmed). Per column, so a busy server, which
    /// always has a batch in flight, still learns which columns are on disk (security review
    /// of L4/L5: a global "everything confirmed" never came while players kept editing).
    pub fn is_surface_unconfirmed(&self, column: ColumnKey) -> bool {
        self.surface_unconfirmed.contains(column)
    }

    /// The bookkeeping of a checkpoint of `pos` put in the tick's batch: it deletes every
    /// journal row of the chunk, and commits before any later edit (FIFO writer).
    fn checkpointed(&mut self, pos: ChunkPos) {
        self.confirmations.recorded(pos);
        self.journal.set_rows(pos, Some(0));
        self.journal.clear_dirty(pos);
        self.first_saves.remove(pos);
        self.on_disk.insert(pos);
    }

    /// The batch to send: a refused one first, else the tick's rows, its due checkpoints and
    /// the scheduler's optional ones (each at the chunk's revision and bytes at the end of the
    /// tick, from `bytes`: a due one is encoded if need be, an optional one waits for room), with
    /// the world's clock at the end of that same tick.
    pub(crate) fn take_batch(
        &mut self,
        mut bytes: impl ChunkBytes,
        schedule: SaveSchedule,
    ) -> Option<TickBatch> {
        self.clock.set_turn(schedule.clock);
        if let Some(carry) = self.carry.take() {
            return Some(carry);
        }
        self.now = schedule.now;
        let mut batch = TickBatch {
            edits: std::mem::take(&mut self.edits),
            // In the world: each comes from an edit there (`check_and_apply`).
            sky: std::mem::take(&mut self.sky)
                .into_iter()
                .filter_map(|(pos, row)| {
                    Some(SkyWrite {
                        chunk: ChunkKey::of(pos)?,
                        row,
                    })
                })
                .collect(),
            surface: std::mem::take(&mut self.surface).into_values().collect(),
            timed: std::mem::take(&mut self.timed)
                .into_iter()
                .filter_map(|((pos, local), record)| {
                    Some(TimedWrite {
                        chunk: ChunkKey::of(pos)?,
                        local,
                        record,
                    })
                })
                .collect(),
            released: std::mem::take(&mut self.released)
                .into_iter()
                .filter_map(|(pos, at)| {
                    Some(TimedRelease {
                        chunk: ChunkKey::of(pos)?,
                        at,
                    })
                })
                .collect(),
            ..Default::default()
        };
        self.players.take_into(&mut batch);
        let mut in_batch = BTreeSet::new();
        for pos in std::mem::take(&mut self.due) {
            match bytes.current(pos).and_then(checkpoint_from) {
                Some(checkpoint) => {
                    self.checkpointed(pos);
                    in_batch.insert(pos);
                    batch.checkpoints.push(checkpoint);
                }
                None => {
                    // An edited chunk is loaded with its message: its bytes could not be made.
                    // Its rows without a checkpoint would be quarantined at the next load: stop
                    // saving instead.
                    error!(?pos, "an edited chunk has no bytes to save");
                    self.halt("an edited chunk has no bytes to save");
                    return None;
                }
            }
        }
        // Optional checkpoints only while the writer keeps up (at most the previous tick's
        // commit unanswered): they must never delay the journal, which edits wait for.
        if self.confirmations.in_flight() <= 1 {
            self.schedule(&mut bytes, schedule, &mut batch, &mut in_batch);
        }
        batch.clock = self.clock.give(batch.is_empty());
        (!batch.is_empty()).then_some(batch)
    }

    /// Sends this tick's batch (or the one the full queue refused).
    fn send(&mut self, client: &mut DbClient, bytes: impl ChunkBytes, schedule: SaveSchedule) {
        self.send_with(bytes, schedule, |request| client.try_send(request));
    }

    /// [`send`](Self::send) through `try_send` (the world database's `DbClient::try_send`, or a
    /// fake writer in tests).
    pub(crate) fn send_with(
        &mut self,
        bytes: impl ChunkBytes,
        schedule: SaveSchedule,
        try_send: impl FnOnce(Request) -> Result<RequestId, SendError>,
    ) {
        if self.halted {
            // Edits and joins are refused: only rows recorded before the halt can be here.
            self.edits.clear();
            self.sky.clear();
            self.surface.clear();
            self.timed.clear();
            self.released.clear();
            self.due.clear();
            self.players.clear_pending();
            return;
        }
        let behind = self.carry.is_some();
        let Some(batch) = self.take_batch(bytes, schedule) else {
            return;
        };
        let chunks = batch_chunks(&batch);
        let players = batch_players(&batch);
        let columns: Vec<ColumnKey> = batch.surface.iter().map(SurfaceWrite::column).collect();
        match try_send(Request::CommitTick(batch)) {
            Ok(id) => {
                // Their latest save rides on this request: only its confirmation clears them.
                self.confirmations.sent(id, chunks);
                self.players.confirmations.sent(id, players);
                self.surface_unconfirmed.sent(id, columns);
                // A carried batch went: a chunk with a later row of its cells recorded meanwhile,
                // still pending, is not confirmed by this request (as the columns below).
                let timed = self.timed.keys().map(|&(pos, _)| pos);
                let pending: BTreeSet<ChunkPos> =
                    timed.chain(self.released.keys().copied()).collect();
                for pos in pending {
                    self.confirmations.recorded(pos);
                }
                // A carried batch went: a column with a later row recorded meanwhile, still
                // pending, is not confirmed by this request (as the players below).
                let pending: Vec<ColumnKey> = self.surface.keys().copied().collect();
                for column in pending {
                    self.surface_unconfirmed.recorded(column);
                }
                // A carried batch went: a player with a later row recorded meanwhile, still
                // pending, is not confirmed by this request (review of S4c-5a).
                let pending: Vec<PlayerId> = self.players.pending().collect();
                for player in pending {
                    self.players.confirmations.recorded(player);
                }
                if behind {
                    info!("the world database caught up: edits are accepted again");
                }
            }
            Err(SendError::Full(request)) => {
                // Their entries stay `None` (not sent) until the carried batch goes.
                if let Request::CommitTick(batch) = *request {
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
        self.sky.clear();
        self.surface.clear();
        self.surface_unconfirmed.clear_unconfirmed();
        self.timed.clear();
        self.released.clear();
        self.gone.extend(std::mem::take(&mut self.leaving));
        self.due.clear();
        self.confirmations.clear_unconfirmed();
        self.players.clear_pending();
        self.players.confirmations.clear_unconfirmed();
        self.journal.clear();
        self.first_saves.clear();
    }

    /// Handles `reply` if it answers one of this resource's commits; `false` otherwise.
    pub fn on_reply(&mut self, reply: &Reply) -> bool {
        let Some(chunks) = self.confirmations.answered(reply.id) else {
            return false;
        };
        // Sent with the chunks' entry (`send_with`): answered together.
        let players = self
            .players
            .confirmations
            .answered(reply.id)
            .unwrap_or_default();
        let columns = self
            .surface_unconfirmed
            .answered(reply.id)
            .unwrap_or_default();
        match &reply.result {
            Ok(Outcome::TickCommitted(_)) => {
                self.confirmations.confirmed(reply.id, chunks);
                let confirmations = &self.confirmations;
                let gone = self
                    .leaving
                    .extract_if(.., |&pos| !confirmations.contains(pos));
                self.gone.extend(gone);
                // A confirmation dates the loads too: one started before it may have read the
                // rows before their commit.
                for &player in &players {
                    self.players.touch(player);
                }
                self.players.confirmations.confirmed(reply.id, players);
                self.surface_unconfirmed.confirmed(reply.id, columns);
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
    /// unconfirmed chunks stay so (never unloaded), but for those that left already: their blocks are
    /// on disk, only when they left is not, and they may be loaded again; the explored ones waiting for
    /// a first save are released (generated again identical: they may be unloaded).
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
        for pos in std::mem::take(&mut self.leaving) {
            self.confirmations.forget(pos);
            self.gone.push(pos);
        }
        self.first_saves.clear();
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
        .chain(batch.sky.iter().map(|write| write.chunk.pos()))
        .chain(batch.timed.iter().map(|write| write.chunk.pos()))
        .chain(batch.released.iter().map(|release| release.chunk.pos()))
        .collect();
    chunks.sort_unstable();
    chunks.dedup();
    chunks
}

/// The checkpoint of a `ChunkData` message: its chunk, at its revision, with its payload's
/// bytes. `None` for another message, a chunk outside the saved world or bytes too large for
/// the database. Its second layer (`parts`, step M5) and its
/// fluid layer (`fluids`, ADR 0047) are saved with it, the same way.
pub(crate) fn checkpoint_from(message: &WorldToClient) -> Option<Checkpoint> {
    let WorldToClient::ChunkData {
        pos,
        revision,
        payload,
        parts,
        fluids,
        ..
    } = message
    else {
        return None;
    };
    // The outer `None`: a layer that makes no blob, so no checkpoint.
    let layer = |payload: &Option<ChunkPayload>| match payload {
        Some(payload) => ChunkBlob::from_payload(payload).map(Some),
        None => Some(None),
    };
    Some(Checkpoint {
        chunk: ChunkKey::of(*pos)?,
        revision: *revision,
        blob: ChunkBlob::from_payload(payload)?,
        parts: layer(parts)?,
        fluids: layer(fluids)?,
    })
}

/// Sends the tick's chunk saves, in `PostUpdate`, after every edit of the tick: the changed
/// chunks they hold are encoded here if no client needed them before. Also in
/// [`FinalSave`], which runs until its batch is queued; while the server stops, the scheduler
/// gives no first saves. Without a world database (tests), nothing is kept.
pub(crate) fn commit_chunk_saves(
    mut saves: ResMut<'_, ChunkSaves>,
    database: Option<ResMut<'_, WorldDatabase>>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut stale: ResMut<'_, StaleChunks>,
    world: Res<'_, VoxelWorld>,
    limits: Res<'_, WorldLimits>,
    tick: Res<'_, Tick>,
    clock: Option<Res<'_, WorldClock>>,
    stopping: Option<Res<'_, Stopping>>,
) {
    let clock = clock.map(|clock| *clock);
    let schedule = SaveSchedule::of(&limits, *tick, clock, stopping.is_some());
    match database {
        Some(mut database) => {
            let bytes = CurrentBytes::new(&mut messages, &mut stale, &world);
            saves.send(&mut database.0, bytes, schedule);
        }
        None => saves.discard(),
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ChunkSaves>()
        .add_systems(PostUpdate, commit_chunk_saves)
        .add_systems(FinalSave, commit_chunk_saves)
        .add_systems(
            Update,
            // The senders of this stage on the world channel come one after the other.
            told::tell_saves_stopped
                .in_set(ServerSet::Send)
                .before(super::sky::send_sky_changes)
                .before(crate::streaming::stream_chunks)
                .run_if(told::saves_halted),
        );
}

#[cfg(test)]
mod tests;
