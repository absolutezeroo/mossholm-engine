//! Chunk saves, tick side (steps S4b-4 and S4b-6a of `reports/Chunk persistence S4b.md`;
//! ADR 0006 amendment of 2026-12-10 "chunk persistence design"; ADR 0024's ordered stream).
//!
//! Every accepted edit is journaled: [`ChunkSaves`] collects the tick's rows, and
//! [`commit_chunk_saves`] (in `PostUpdate`, after every edit of the tick) sends them as one
//! `Request::CommitTick`, with the checkpoints due: a chunk with no checkpoint on disk yet
//! gets one **in the same transaction as its first edit**, so the journal never holds rows
//! of a chunk the database has no bytes for (those would be quarantined at load).
//!
//! The **checkpoint scheduler** adds up to `chunk_checkpoints_per_tick`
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
//! The tick's player rows (players created and joined) ride the same batch
//! (`players.rs`), with their own confirmations: a player's row is loaded back only once
//! every save of it is confirmed (INV-28), and a halt stops them with the chunks.
//!
//! The world's clock rides every batch, and goes alone when nothing else is saved for a while
//! (`clock.rs`), with what is counted from it and changed ([`ChunkSaves::record_meta`]).
//!
//! [`ChunkSaves`] is made of four parts with their own invariants: the journal index
//! (`journal.rs`), the confirmations (`confirm.rs`, one map for chunks, one for players), the
//! first saves (`first_save.rs`) and the player rows (`players.rs`), beside the clock.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_persistence::{
    ColumnKey, CreatureKey, CreatureWrite, FluidRecord, JournalEdit, LandGiven, LyingPlace,
    MetaChange, ModSpace, OwedGive, SkyRow, SurfaceWrite, TickBatch, WorkRecord,
};
use game_protocol::{ItemId, PlayerId};
use game_sim::{Tick, VoxelWorld};
use game_voxel::{ChunkPos, LocalPos};

use super::{ChunkMessages, CurrentBytes, StaleChunks, WorldClock, WorldDatabase, WorldLimits};
use crate::mechanisms::TimedRows;
use crate::schedule::ServerSet;
use crate::shutdown::{FinalSave, SavingExplored, Stopping};

mod batch;
mod clock;
mod confirm;
mod first_save;
mod journal;
mod players;
mod record;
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
use players::PlayerRows;
pub(crate) use schedule::SaveSchedule;
pub use schedule::{
    DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_MAX_JOURNAL_ROWS,
    DEFAULT_MAX_UNLOAD_WAITS, MAX_CHECKPOINT_AGE_TICKS, MAX_CHECKPOINTS_PER_TICK,
    MAX_JOURNAL_ROWS_TOTAL, MAX_UNLOAD_WAITS, MIN_JOURNAL_ROWS,
};

pub(crate) use batch::checkpoint_from;

/// Default journal rows after which a chunk's next edit carries a checkpoint (server setting
/// `chunk_checkpoint_edits`): replaying 256 rows costs little, and a checkpoint every 256
/// edits of a chunk is rare.
pub const DEFAULT_CHECKPOINT_EDITS: usize = 256;
/// Code ceiling of `chunk_checkpoint_edits`: far below the loader's `MAX_JOURNAL_ROWS`, so a
/// chunk's journal never reaches it.
pub const MAX_CHECKPOINT_EDITS: usize = 4_096;
const _: () = assert!(MAX_CHECKPOINT_EDITS < game_persistence::MAX_JOURNAL_ROWS);

/// The tick's side of world persistence: chunk rows and, in the same batch, the player rows.
#[derive(Resource, Debug, Default)]
pub struct ChunkSaves {
    /// The tick's journal rows, in the order the edits were applied.
    edits: Vec<JournalEdit>,
    /// The tick's stored sky rows (ADR 0042): each chunk's latest, `None` to delete.
    /// Each comes from an edit of its chunk in the same tick, so it is confirmed with it.
    sky: BTreeMap<ChunkPos, Option<SkyRow>>,
    /// The tick's stored surface rows (ADR 0046): each chunk column's latest. Derived
    /// data like the sky rows: a lost row only makes the far view show the generated land
    /// there, so it keeps no chunk unconfirmed.
    surface: BTreeMap<ColumnKey, SurfaceWrite>,
    /// Chunk columns with a surface row the writer has not confirmed (the far view keeps
    /// their entries in memory until then: `ServerSurface::release_written`).
    surface_unconfirmed: Confirmations<ColumnKey>,
    /// The tick's rows of cells that change with time (ADR 0053): each cell's latest,
    /// `None` to delete.
    timed: TimedRows,
    /// When chunks with such cells left the loaded world, `None` for one that is back: each one's
    /// latest.
    released: BTreeMap<ChunkPos, Option<u64>>,
    /// Where the stacks that lie in the world came to be (ADR 0091): each one's chunk and latest place.
    lying: BTreeMap<ItemId, (ChunkPos, LyingPlace)>,
    /// What the blocks gone from a chunk are to leave still (ADR 0092): each chunk's latest list. It is read at
    /// start-up alone, never with its chunk, so it keeps none unconfirmed.
    owed: BTreeMap<ChunkPos, Vec<OwedGive>>,
    /// The creatures that came, moved or are no more (ADR 0096): each one's latest.
    creatures: BTreeMap<CreatureKey, CreatureWrite>,
    /// The land that was given its creatures.
    land_given: Vec<LandGiven>,
    /// What mods keep on blocks, set or gone: each cell's latest.
    data: BTreeMap<(ChunkPos, LocalPos), Option<Vec<u8>>>,
    /// What the blocks that work alone are at (ADR 0092), set or gone: each cell's latest.
    work: BTreeMap<(ChunkPos, LocalPos), Option<WorkRecord>>,
    /// The fluids blocks hold (ADR 0098), set or gone: each cell's latest.
    fluids: BTreeMap<(ChunkPos, LocalPos), Option<FluidRecord>>,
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
    /// What the world keeps beside its clock, changed and not sent yet: each key's latest.
    meta: Vec<MetaChange>,
    /// What mods changed of what they keep (ADR 0050), not sent yet: each key's latest.
    mod_data: BTreeMap<(String, ModSpace, String), Option<Vec<u8>>>,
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
                || !self.lying.is_empty()
                || !self.owed.is_empty()
                || !self.creatures.is_empty()
                || !self.land_given.is_empty()
                || !self.data.is_empty()
                || !self.work.is_empty()
                || !self.fluids.is_empty()
                || !self.due.is_empty()
                || !self.meta.is_empty()
                || !self.mod_data.is_empty()
                || self.players.has_pending()
                || self.clock.is_due())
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

    /// Explored chunks that wait for their first save.
    pub(crate) fn explored_waiting(&self) -> usize {
        self.first_saves.waiting()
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

    /// The chunks that left, and may be loaded again since the last call. A stream that came back
    /// to one before that passed it, as if it were being loaded.
    pub(crate) fn take_gone(&mut self) -> Vec<ChunkPos> {
        std::mem::take(&mut self.gone)
    }

    /// Chunk column `column` has a surface row recorded and not confirmed yet: a read starting
    /// now may not see it (after a halt, never confirmed). Per column, so a busy server, which
    /// always has a batch in flight, still learns which columns are on disk (security review
    /// of L4/L5: a global "everything confirmed" never came while players kept editing).
    pub fn is_surface_unconfirmed(&self, column: ColumnKey) -> bool {
        self.surface_unconfirmed.contains(column)
    }
}

/// Sends the tick's chunk saves, in `PostUpdate`, after every edit of the tick: the changed
/// chunks they hold are encoded here if no client needed them before. Also in
/// [`FinalSave`], which runs until its batch is queued; while the server stops, the scheduler
/// gives no first saves until the world's own changes are in
/// ([`SavingExplored`]). Without a world database (tests), nothing is kept.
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
    exploring: Option<Res<'_, SavingExplored>>,
) {
    let clock = clock.map(|clock| *clock);
    let mut schedule = SaveSchedule::of(&limits, *tick, clock, stopping.is_some());
    if exploring.is_some() {
        schedule.budget = limits.checkpoints_per_tick();
    }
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
