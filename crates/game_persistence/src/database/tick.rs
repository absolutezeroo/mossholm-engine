//! The tick commit (steps S4b-2, S4c-2 and D5-5b): one [`TickBatch`] in one `BEGIN IMMEDIATE`
//! transaction, in the order new players, joins, journal rows, checkpoints, stored sky
//! columns, stored surfaces, player saves, permission changes; the
//! journal halted by any failure; the kill points between the steps; the rows' timestamps.
//! What each step writes is in `chunks.rs`, `players.rs` and `permissions.rs`.

use std::sync::atomic::Ordering;

use sqlx::{Sqlite, Transaction};

use super::{Database, chunks, permissions, players, rollback};
use crate::chunk::SavedChunk;
use crate::{DbError, TickBatch, failpoints};

impl Database {
    /// Commits `batch` in one `BEGIN IMMEDIATE` transaction: the journal rows first, numbered
    /// from the next `seq`, then each checkpoint (upsert of the chunk's row, then deletion of
    /// all its journal rows), with the batch's players around them and its permission changes
    /// last (each with its audit row). An empty batch writes nothing.
    ///
    /// The batch is checked before anything is written ([`DbError::InvalidBatch`]). Any
    /// failure rolls the whole tick back **and halts the journal**: every later `CommitTick`
    /// is refused with [`DbError::JournalHalted`], because the ticks the server queued after
    /// this one assume it committed, and writing them would leave a hole in the history (ADR
    /// 0024: the database is always a prefix of the game's history).
    pub(crate) async fn commit_tick(&self, batch: &TickBatch) -> Result<Vec<SavedChunk>, DbError> {
        if self.journal_halted.load(Ordering::Relaxed) {
            return Err(DbError::JournalHalted);
        }
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let result = self.try_commit_tick(batch).await;
        if result.is_err() {
            self.journal_halted.store(true, Ordering::Relaxed);
        }
        result
    }

    async fn try_commit_tick(&self, batch: &TickBatch) -> Result<Vec<SavedChunk>, DbError> {
        chunks::check(batch)?;
        players::check(batch)?;
        permissions::check(batch)?;
        let now_ms = now_ms();
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match self.write_tick(&mut tx, batch, now_ms).await {
            Ok(()) => {
                failpoints::point(failpoints::TICK_BEFORE_COMMIT);
                tx.commit().await?;
                failpoints::point(failpoints::TICK_COMMITTED);
            }
            Err(e) => {
                rollback(tx).await;
                return Err(e);
            }
        }
        Ok(batch
            .checkpoints
            .iter()
            .map(|checkpoint| SavedChunk {
                chunk: checkpoint.chunk,
                revision: checkpoint.revision,
            })
            .collect())
    }

    async fn write_tick(
        &self,
        tx: &mut Transaction<'static, Sqlite>,
        batch: &TickBatch,
        now_ms: i64,
    ) -> Result<(), DbError> {
        // New players first: anything citing a player comes after its row.
        players::write_new_players(tx, &batch.new_players, now_ms).await?;
        players::write_joins(tx, &batch.joins, now_ms).await?;
        chunks::write_edits(tx, &batch.edits, &self.next_seq).await?;
        failpoints::point(failpoints::TICK_EDITS_WRITTEN);
        chunks::write_checkpoints(tx, &batch.checkpoints).await?;
        chunks::write_sky(tx, &batch.sky).await?;
        chunks::write_surface(tx, &batch.surface).await?;
        failpoints::point(failpoints::TICK_CHUNKS_WRITTEN);
        // The players at the end of the tick, in the world state this transaction holds.
        players::write_saves(tx, &batch.player_saves, now_ms).await?;
        // Roles and grants last: each cites a player whose row exists by now.
        permissions::write(tx, &batch.permissions, now_ms).await?;
        Ok(())
    }
}

/// Now, in Unix milliseconds (the rows' timestamps, bound by the writer).
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}
