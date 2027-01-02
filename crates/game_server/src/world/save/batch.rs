//! A tick's batch: made with the checkpoints due, sent to the writer, and its answer.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, ColumnKey, DbClient, Outcome, RealmId, Reply, Request,
    RequestId, SendError, SurfaceWrite, TickBatch,
};
use game_protocol::{ChunkPayload, PlayerId, WorldToClient};

use super::ChunkSaves;
use super::players::batch_players;
use super::record::{creature_chunks, item_chunks};
use super::rows::TickRows;
use super::schedule::SaveSchedule;
use crate::realm::RealmChunk;
use crate::streaming::ChunkBytes;

/// Where the bytes of the chunks of any realm are read.
pub(crate) trait RealmBytes {
    /// Those of `realm`; `None` if it is not open: none of its chunks is loaded.
    fn of(&mut self, realm: RealmId) -> Option<impl ChunkBytes + '_>;
}

/// The chunks of a world with the main realm alone.
#[cfg(test)]
impl RealmBytes for &crate::world::ChunkMessages {
    fn of(&mut self, realm: RealmId) -> Option<impl ChunkBytes + '_> {
        realm.is_main().then_some(*self)
    }
}

#[cfg(test)]
impl RealmBytes for crate::world::CurrentBytes<'_> {
    fn of(&mut self, realm: RealmId) -> Option<impl ChunkBytes + '_> {
        realm.is_main().then_some(self)
    }
}

impl ChunkSaves {
    /// The bookkeeping of a checkpoint of `chunk` put in the tick's batch: it deletes every
    /// journal row of the chunk, and commits before any later edit (FIFO writer).
    pub(super) fn checkpointed(&mut self, chunk: RealmChunk) {
        self.confirmations.recorded(chunk);
        self.journal.set_rows(chunk, Some(0));
        self.journal.clear_dirty(chunk);
        self.first_saves.remove(chunk);
        self.on_disk.insert(chunk);
    }

    /// The batch to send: a refused one first, else the tick's rows, its due checkpoints and
    /// the scheduler's optional ones (each at the chunk's revision and bytes at the end of the
    /// tick, from `bytes`: a due one is encoded if need be, an optional one waits for room), with
    /// the world's clock at the end of that same tick.
    pub(crate) fn take_batch(
        &mut self,
        mut bytes: impl RealmBytes,
        schedule: SaveSchedule,
    ) -> Option<TickBatch> {
        self.clock.set_turn(schedule.clock);
        if let Some(carry) = self.carry.take() {
            return Some(carry);
        }
        self.now = schedule.now;
        self.turns.take();
        let mut batch = std::mem::take(&mut self.rows).into_batch();
        self.players.take_into(&mut batch);
        let mut in_batch = BTreeSet::new();
        for chunk in std::mem::take(&mut self.due) {
            let checkpoint = bytes.of(chunk.realm).and_then(|mut bytes| {
                let message = bytes.current(chunk.pos)?;
                checkpoint_from(chunk.realm, message)
            });
            match checkpoint {
                Some(checkpoint) => {
                    self.checkpointed(chunk);
                    in_batch.insert(chunk);
                    batch.checkpoints.push(checkpoint);
                }
                None => {
                    // An edited chunk is loaded with its message: its bytes could not be made.
                    // Its rows without a checkpoint would be quarantined at the next load: stop
                    // saving instead.
                    error!(?chunk, "an edited chunk has no bytes to save");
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
        bytes: impl RealmBytes,
        schedule: SaveSchedule,
    ) {
        self.send_with(bytes, schedule, |request| client.try_send(request));
    }

    /// [`send`](Self::send) through `try_send` (the world database's `DbClient::try_send`, or a
    /// fake writer in tests).
    pub(crate) fn send_with(
        &mut self,
        bytes: impl RealmBytes,
        schedule: SaveSchedule,
        try_send: impl FnOnce(Request) -> Result<RequestId, SendError>,
    ) {
        if self.halted {
            // Edits and joins are refused: only rows recorded before the halt can be here.
            self.rows = TickRows::default();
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
                self.turns.sent(id);
                self.confirmations.sent(id, chunks);
                self.players.sent(id, players);
                self.surface_unconfirmed.sent(id, columns);
                // A carried batch went: a chunk with a later row of its cells or stacks recorded meanwhile,
                // still pending, is not confirmed by this request (as the columns below).
                for chunk in self.rows.chunks_behind() {
                    self.confirmations.recorded(chunk);
                }
                // A carried batch went: a column with a later row recorded meanwhile, still
                // pending, is not confirmed by this request (as the players below).
                let pending: Vec<ColumnKey> = self.rows.surface.keys().copied().collect();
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
        self.turns.take();
        self.rows = TickRows::default();
        self.surface_unconfirmed.clear_unconfirmed();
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
        self.turns.answered(reply.id);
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
                    .extract_if(.., |&chunk| !confirmations.contains(chunk));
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
        for chunk in std::mem::take(&mut self.leaving) {
            self.confirmations.forget(chunk);
            self.gone.push(chunk);
        }
        self.first_saves.clear();
    }
}

/// Every chunk `batch` holds a row or a checkpoint of, once each. Without `..`: a kind of row more
/// says here whether a chunk waits for it.
fn batch_chunks(batch: &TickBatch) -> Vec<RealmChunk> {
    let TickBatch {
        edits,
        checkpoints,
        sky,
        timed,
        released,
        data,
        work,
        fluids,
        items,
        lying,
        creatures,
        // Confirmed by column.
        surface: _,
        // Read as their realm opens, never with a chunk.
        owed: _,
        land_given: _,
        land_lacks: _,
        // Of players (`batch_players`) and of the world.
        new_players: _,
        joins: _,
        player_saves: _,
        gauge_saves: _,
        status_saves: _,
        cooldown_saves: _,
        mode_saves: _,
        way_saves: _,
        permissions: _,
        meta: _,
        realm_meta: _,
        mod_data: _,
        clock: _,
    } = batch;
    let mut chunks: Vec<RealmChunk> = (edits.iter().map(|edit| edit.chunk.into()))
        .chain(checkpoints.iter().map(|checkpoint| checkpoint.chunk.into()))
        .chain(sky.iter().map(|write| write.chunk.into()))
        .chain(timed.iter().map(|write| write.chunk.into()))
        .chain(released.iter().map(|release| release.chunk.into()))
        .chain(items.iter().flat_map(item_chunks))
        .chain(lying.iter().map(|write| write.chunk.into()))
        .chain(creatures.iter().flat_map(creature_chunks))
        .chain(data.iter().map(|write| write.chunk.into()))
        .chain(work.iter().map(|write| write.chunk.into()))
        .chain(fluids.iter().map(|write| write.chunk.into()))
        .collect();
    chunks.sort_unstable();
    chunks.dedup();
    chunks
}

/// The checkpoint of a `ChunkData` message of `realm`: its chunk, at its revision, with its payload's
/// bytes. `None` for another message, a chunk outside the saved world or bytes too large for
/// the database. Its second layer (`parts`) and its
/// fluid layer (`fluids`, ADR 0047) are saved with it, the same way.
pub(crate) fn checkpoint_from(realm: RealmId, message: &WorldToClient) -> Option<Checkpoint> {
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
        chunk: ChunkKey::of(realm, *pos)?,
        revision: *revision,
        blob: ChunkBlob::from_payload(payload)?,
        parts: layer(parts)?,
        fluids: layer(fluids)?,
    })
}
