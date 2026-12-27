//! A tick's batch: made with the checkpoints due, sent to the writer, and its answer.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_persistence::{
    CellWrite, Checkpoint, ChunkBlob, ChunkKey, ColumnKey, DbClient, FluidWrite, LyingWrite,
    ModWrite, Outcome, OwedChunk, Reply, Request, RequestId, SendError, SkyWrite, SurfaceWrite,
    TickBatch, TimedRelease, TimedWrite, WorkWrite,
};
use game_protocol::{ChunkPayload, PlayerId, WorldToClient};
use game_voxel::ChunkPos;

use super::ChunkSaves;
use super::players::batch_players;
use super::record::{creature_chunks, item_chunks};
use super::schedule::SaveSchedule;
use crate::world::ChunkBytes;

impl ChunkSaves {
    /// The bookkeeping of a checkpoint of `pos` put in the tick's batch: it deletes every
    /// journal row of the chunk, and commits before any later edit (FIFO writer).
    pub(super) fn checkpointed(&mut self, pos: ChunkPos) {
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
        batch.data = std::mem::take(&mut self.data)
            .into_iter()
            .filter_map(|((pos, local), data)| {
                Some(CellWrite {
                    chunk: ChunkKey::of(pos)?,
                    local,
                    data,
                })
            })
            .collect();
        batch.work = std::mem::take(&mut self.work)
            .into_iter()
            .filter_map(|((pos, local), work)| {
                Some(WorkWrite {
                    chunk: ChunkKey::of(pos)?,
                    local,
                    work,
                })
            })
            .collect();
        batch.fluids = std::mem::take(&mut self.fluids)
            .into_iter()
            .filter_map(|((pos, local), held)| {
                Some(FluidWrite {
                    chunk: ChunkKey::of(pos)?,
                    local,
                    held,
                })
            })
            .collect();
        batch.meta = std::mem::take(&mut self.meta);
        batch.mod_data = std::mem::take(&mut self.mod_data)
            .into_iter()
            .map(|((pack, space, key), value)| ModWrite {
                pack,
                space,
                key,
                value,
            })
            .collect();
        self.players.take_into(&mut batch);
        batch.lying = std::mem::take(&mut self.lying)
            .into_iter()
            .filter_map(|(item, (pos, place))| {
                Some(LyingWrite {
                    chunk: ChunkKey::of(pos)?,
                    item,
                    place,
                })
            })
            .collect();
        batch.owed = std::mem::take(&mut self.owed)
            .into_iter()
            .filter_map(|(pos, list)| {
                Some(OwedChunk {
                    chunk: ChunkKey::of(pos)?,
                    list,
                })
            })
            .collect();
        batch.creatures = std::mem::take(&mut self.creatures).into_values().collect();
        batch.land_given = std::mem::take(&mut self.land_given);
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
    pub(super) fn send(
        &mut self,
        client: &mut DbClient,
        bytes: impl ChunkBytes,
        schedule: SaveSchedule,
    ) {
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
            self.lying.clear();
            self.owed.clear();
            self.creatures.clear();
            self.land_given.clear();
            self.data.clear();
            self.work.clear();
            self.fluids.clear();
            self.due.clear();
            self.meta.clear();
            self.mod_data.clear();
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
                // A carried batch went: a chunk with a later row of its cells or stacks recorded meanwhile,
                // still pending, is not confirmed by this request (as the columns below).
                let timed = self.timed.keys().map(|&(pos, _)| pos);
                let pending: BTreeSet<ChunkPos> = timed
                    .chain(self.released.keys().copied())
                    .chain(self.lying.values().map(|&(pos, _)| pos))
                    .chain(self.creatures.values().flat_map(creature_chunks))
                    .chain(self.data.keys().map(|&(pos, _)| pos))
                    .chain(self.work.keys().map(|&(pos, _)| pos))
                    .chain(self.fluids.keys().map(|&(pos, _)| pos))
                    .collect();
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
    pub(super) fn discard(&mut self) {
        self.edits.clear();
        self.sky.clear();
        self.surface.clear();
        self.surface_unconfirmed.clear_unconfirmed();
        self.timed.clear();
        self.released.clear();
        self.lying.clear();
        self.owed.clear();
        self.creatures.clear();
        self.land_given.clear();
        self.data.clear();
        self.work.clear();
        self.fluids.clear();
        self.gone.extend(std::mem::take(&mut self.leaving));
        self.due.clear();
        self.meta.clear();
        self.mod_data.clear();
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
        .chain(batch.items.iter().flat_map(item_chunks))
        .chain(batch.lying.iter().map(|write| write.chunk.pos()))
        .chain(batch.creatures.iter().flat_map(creature_chunks))
        .chain(batch.data.iter().map(|write| write.chunk.pos()))
        .chain(batch.work.iter().map(|write| write.chunk.pos()))
        .chain(batch.fluids.iter().map(|write| write.chunk.pos()))
        .collect();
    chunks.sort_unstable();
    chunks.dedup();
    chunks
}

/// The checkpoint of a `ChunkData` message: its chunk, at its revision, with its payload's
/// bytes. `None` for another message, a chunk outside the saved world or bytes too large for
/// the database. Its second layer (`parts`) and its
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
