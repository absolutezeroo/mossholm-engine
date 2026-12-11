//! Chunk writes (step S4b-2): one tick's journal rows and checkpoints in one transaction.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;

use game_voxel::ChunkRevision;
use sqlx::{Sqlite, SqlitePool, Transaction};

use super::{Database, players, rollback};
use crate::TickBatch;
use crate::chunk::{ChunkKey, SavedChunk};
use crate::{DbError, failpoints};

impl Database {
    /// Commits `batch` in one `BEGIN IMMEDIATE` transaction: the journal rows first, numbered
    /// from the next `seq`, then each checkpoint (upsert of the chunk's row, then deletion of
    /// all its journal rows). An empty batch writes nothing.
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
        check(batch)?;
        players::check(batch)?;
        let now_ms = players::now_ms();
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
        for edit in &batch.edits {
            // A failed tick leaves a gap in `seq`: harmless, only the order counts. The
            // journal halts on failure, so the counter never wraps past `i64::MAX`.
            let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
            if seq == i64::MAX {
                return Err(DbError::InvalidBatch(
                    "the chunk journal's sequence is exhausted".to_owned(),
                ));
            }
            sqlx::query(
                "INSERT INTO chunk_edits (chunk, seq, revision, local, block) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .bind(edit.chunk.get())
            .bind(seq)
            .bind(i64::from(edit.revision.0))
            .bind(edit.local.index() as i64)
            .bind(i64::from(edit.block.0))
            .execute(&mut **tx)
            .await?;
        }
        failpoints::point(failpoints::TICK_EDITS_WRITTEN);
        for checkpoint in &batch.checkpoints {
            sqlx::query(
                "INSERT INTO chunk (key, format, codec, dict_id, revision, data) \
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5) \
                 ON CONFLICT (key) DO UPDATE SET format = excluded.format, \
                 codec = excluded.codec, dict_id = excluded.dict_id, \
                 revision = excluded.revision, data = excluded.data",
            )
            .bind(checkpoint.chunk.get())
            .bind(i64::from(checkpoint.blob.format()))
            .bind(checkpoint.blob.codec().to_db())
            .bind(i64::from(checkpoint.revision.0))
            .bind(checkpoint.blob.bytes())
            .execute(&mut **tx)
            .await?;
            // The checkpoint's bytes contain every edit of the chunk so far (checked by
            // `check` for the edits of this batch).
            sqlx::query("DELETE FROM chunk_edits WHERE chunk = ?1")
                .bind(checkpoint.chunk.get())
                .execute(&mut **tx)
                .await?;
        }
        failpoints::point(failpoints::TICK_CHUNKS_WRITTEN);
        // The players at the end of the tick, in the world state this transaction holds.
        players::write_saves(tx, &batch.player_saves, now_ms).await?;
        Ok(())
    }
}

/// What the server promises about a batch, checked before anything is written: a chunk has
/// at most one checkpoint, and a checkpoint of a chunk edited in this batch is at the revision
/// of its last edit (its bytes are the chunk at the end of the tick). Otherwise the checkpoint
/// would delete journal rows its bytes do not contain, or report a revision that is not the
/// one on disk.
fn check(batch: &TickBatch) -> Result<(), DbError> {
    let mut last_edit = BTreeMap::<ChunkKey, ChunkRevision>::new();
    for edit in &batch.edits {
        last_edit.insert(edit.chunk, edit.revision);
    }
    let mut checkpointed = BTreeSet::new();
    for checkpoint in &batch.checkpoints {
        if !checkpointed.insert(checkpoint.chunk) {
            return Err(DbError::InvalidBatch(format!(
                "two checkpoints of chunk {:?} in one tick",
                checkpoint.chunk.pos()
            )));
        }
        if let Some(&revision) = last_edit.get(&checkpoint.chunk)
            && revision != checkpoint.revision
        {
            return Err(DbError::InvalidBatch(format!(
                "checkpoint of chunk {:?} at revision {} while the tick's last edit made {}",
                checkpoint.chunk.pos(),
                checkpoint.revision.0,
                revision.0
            )));
        }
    }
    Ok(())
}

/// The first `seq` of this run: one past the largest in the journal (`None` when that is
/// already `i64::MAX`: a damaged file). A checkpoint deletes all of its chunk's rows, so every
/// surviving row of a chunk sorts before any new one, even when `max(seq)` went down.
pub(super) async fn next_seq(writer: &SqlitePool) -> Result<Option<i64>, sqlx::Error> {
    let max = sqlx::query_scalar::<_, Option<i64>>("SELECT MAX(seq) FROM chunk_edits")
        .fetch_one(writer)
        .await?;
    Ok(max.unwrap_or(0).checked_add(1))
}
