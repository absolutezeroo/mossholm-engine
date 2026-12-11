//! Chunk saves, tick side (step S4b-4 of `reports/Chunk persistence S4b.md`; ADR 0006
//! amendment of 2026-12-10 "chunk persistence design"; ADR 0024's ordered stream).
//!
//! Every accepted edit is journaled: [`ChunkSaves`] collects the tick's rows, and
//! [`commit_chunk_saves`] (in `PostUpdate`, after every edit of the tick) sends them as one
//! `Request::CommitTick`, with the checkpoints due: a chunk with no checkpoint on disk yet
//! gets one **in the same transaction as its first edit**, so the journal never holds rows
//! of a chunk the database has no bytes for (those would be quarantined at load).
//!
//! The pending-save map holds, per chunk, the revision of its last queued checkpoint; only
//! the writer's confirmation of **that exact revision** clears it (revisions wrap: never
//! compared by order). A chunk must not be unloaded while pending (step S4b-6).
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
    SavedChunk, SendError, TickBatch,
};
use game_protocol::WorldToClient;
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision};

use super::{ChunkMessages, WorldDatabase};
use crate::shutdown::FinalSave;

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
    /// Chunk → revision of its last queued checkpoint, until the writer confirms it.
    pending: BTreeMap<ChunkPos, ChunkRevision>,
    /// Journal rows of each loaded chunk since its last checkpoint (read back at load, then
    /// counted): past `chunk_checkpoint_edits`, its next edit carries a checkpoint, which
    /// deletes them. Without it a chunk loaded from disk never got a checkpoint again, and
    /// its journal grew across sessions until the loader quarantined it.
    journal_rows: BTreeMap<ChunkPos, usize>,
    /// `CommitTick` requests not answered yet.
    commits: BTreeSet<RequestId>,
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

    /// Rows or checkpoints not handed to the writer yet (the final save runs [`FinalSave`]
    /// again while a full queue keeps them here).
    pub fn has_unsent(&self) -> bool {
        !self.halted && (self.carry.is_some() || !self.edits.is_empty() || !self.due.is_empty())
    }

    /// `pos` was read back from the database with `journal_rows` rows after its checkpoint:
    /// its checkpoint is on disk, its next edit needs none until the journal reaches
    /// `chunk_checkpoint_edits`.
    pub(crate) fn mark_on_disk(&mut self, pos: ChunkPos, journal_rows: usize) {
        self.on_disk.insert(pos);
        self.journal_rows.insert(pos, journal_rows);
    }

    /// `pos` was unloaded (never modified, so nothing of it is queued): forget what was known
    /// of it, so these maps stay the size of the chunks in memory; a later load marks it again
    /// with the journal it reads back.
    pub(crate) fn forget(&mut self, pos: ChunkPos) {
        self.on_disk.remove(&pos);
        self.journal_rows.remove(&pos);
    }

    /// A checkpoint of `pos` is queued and not confirmed yet.
    pub fn is_pending(&self, pos: ChunkPos) -> bool {
        self.pending.contains_key(&pos)
    }

    /// The journal rows waiting for this tick's commit.
    pub fn queued_edits(&self) -> usize {
        self.edits.len()
    }

    /// Journals `edits`, in order. The first edit of a chunk with nothing on disk, or the
    /// edit that brings its journal to `checkpoint_edits` rows, makes its checkpoint due this
    /// tick: a chunk's journal stays bounded whatever the edits and the sessions.
    pub fn record(&mut self, edits: impl IntoIterator<Item = EditRecord>, checkpoint_edits: usize) {
        for EditRecord {
            pos,
            revision,
            block,
        } in edits
        {
            let (chunk, local) = pos.split();
            let Some(key) = ChunkKey::of(chunk) else {
                // An accepted edit is always in the world (`check_and_apply`).
                error!(?pos, "an edit outside the world cannot be saved");
                continue;
            };
            let rows = self.journal_rows.entry(chunk).or_insert(0);
            *rows += 1;
            if !self.on_disk.contains(&chunk) || *rows >= checkpoint_edits {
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

    /// The batch to send: a refused one first, else the tick's rows and its due checkpoints
    /// (each at the chunk's revision and bytes at the end of the tick, from `messages`).
    fn take_batch(&mut self, messages: &ChunkMessages) -> Option<TickBatch> {
        if let Some(carry) = self.carry.take() {
            return Some(carry);
        }
        let mut batch = TickBatch {
            edits: std::mem::take(&mut self.edits),
            checkpoints: Vec::new(),
        };
        for pos in std::mem::take(&mut self.due) {
            match checkpoint_of(messages, pos) {
                Some(checkpoint) => {
                    self.pending.insert(pos, checkpoint.revision);
                    // The checkpoint deletes every journal row of the chunk.
                    self.journal_rows.insert(pos, 0);
                    self.on_disk.insert(pos);
                    batch.checkpoints.push(checkpoint);
                }
                None => {
                    // Never: an edited chunk is loaded with its message. Its rows without a
                    // checkpoint would be quarantined at the next load: stop saving instead.
                    error!(
                        ?pos,
                        "an edited chunk has no bytes to save: chunk saves halted"
                    );
                    self.halted = true;
                    return None;
                }
            }
        }
        (!batch.is_empty()).then_some(batch)
    }

    /// Sends this tick's batch (or the one the full queue refused).
    fn send(&mut self, client: &mut DbClient, messages: &ChunkMessages) {
        if self.halted {
            // Edits are refused: only rows recorded before the halt can be here.
            self.edits.clear();
            self.due.clear();
            return;
        }
        let behind = self.carry.is_some();
        let Some(batch) = self.take_batch(messages) else {
            return;
        };
        match client.try_send(Request::CommitTick(batch)) {
            Ok(id) => {
                self.commits.insert(id);
                if behind {
                    info!("the world database caught up: edits are accepted again");
                }
            }
            Err(SendError::Full(request)) => {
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

    /// Handles `reply` if it answers one of this resource's commits; `false` otherwise.
    pub fn on_reply(&mut self, reply: &Reply) -> bool {
        if !self.commits.remove(&reply.id) {
            return false;
        }
        match &reply.result {
            Ok(Outcome::TickCommitted(saved)) => {
                for &SavedChunk { chunk, revision } in saved {
                    let pos = chunk.pos();
                    // A later checkpoint of the chunk may be queued: only this revision's
                    // confirmation clears it.
                    if self.pending.get(&pos) == Some(&revision) {
                        self.pending.remove(&pos);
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

    /// Stops every later save (one operator alert): edits are refused from now on.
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
    }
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

/// Sends the tick's chunk saves, after every edit of the tick (`Update`). Also in
/// [`FinalSave`], which runs until its batch is queued. Without a world database (tests),
/// nothing is kept.
pub(crate) fn commit_chunk_saves(
    mut saves: ResMut<'_, ChunkSaves>,
    database: Option<ResMut<'_, WorldDatabase>>,
    messages: Res<'_, ChunkMessages>,
) {
    match database {
        Some(mut database) => saves.send(&mut database.0, &messages),
        None => {
            saves.edits.clear();
            saves.due.clear();
        }
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ChunkSaves>()
        .add_systems(PostUpdate, commit_chunk_saves)
        .add_systems(FinalSave, commit_chunk_saves);
}

#[cfg(test)]
mod tests;
