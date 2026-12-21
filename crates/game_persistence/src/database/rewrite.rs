//! Chunks rewritten outside the game's history (ADR 0037's content removal, at start-up): the
//! saved chunks' keys walked page by page, and a [`Rewrite`] (checkpoints, the stored surfaces
//! of their chunk columns deleted, then `world_meta` changes) committed in one transaction,
//! with its kill points.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use sqlx::{Sqlite, Transaction};

use super::{Database, chunks, rollback};
use crate::chunk::{Checkpoint, ChunkKey, ColumnKey, SavedChunk};
use crate::request::{ChunkKeyPage, MAX_CHUNK_KEYS_PAGE, MetaChange};
use crate::{DbError, Rewrite, failpoints};

#[cfg(test)]
mod tests;

impl Database {
    /// The saved chunks' keys after the stored value `after`, in key order, at most `limit`
    /// rows (capped): a row that is no chunk key is listed apart, never an error for the page.
    pub(crate) async fn chunk_keys(
        &self,
        after: Option<i64>,
        limit: u32,
    ) -> Result<ChunkKeyPage, DbError> {
        chunk_key_page(&self.writer, after, limit).await
    }

    /// Commits `rewrite` in one `BEGIN IMMEDIATE` transaction: its checkpoints (each row
    /// replaced, its journal deleted), the stored surfaces of their chunk columns deleted,
    /// then its `world_meta` changes. Checked first
    /// ([`DbError::InvalidBatch`]); refused while the journal is halted (the ECS and the
    /// database diverged: nothing more is written); a failure writes nothing.
    pub(crate) async fn rewrite(&self, rewrite: &Rewrite) -> Result<Vec<SavedChunk>, DbError> {
        if self.journal_halted.load(Ordering::Relaxed) {
            return Err(DbError::JournalHalted);
        }
        check(rewrite)?;
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match write(&mut tx, rewrite).await {
            Ok(()) => {
                failpoints::point(failpoints::REWRITE_BEFORE_COMMIT);
                tx.commit().await?;
                failpoints::point(failpoints::REWRITE_COMMITTED);
            }
            Err(e) => {
                rollback(tx).await;
                return Err(e);
            }
        }
        Ok(rewrite
            .checkpoints
            .iter()
            .map(|checkpoint| SavedChunk {
                chunk: checkpoint.chunk,
                revision: checkpoint.revision,
            })
            .collect())
    }
}

/// One page of the key walk on `executor` (the writer, or a probe's connection).
pub(crate) async fn chunk_key_page<'e, E>(
    executor: E,
    after: Option<i64>,
    limit: u32,
) -> Result<ChunkKeyPage, DbError>
where
    E: sqlx::Executor<'e, Database = Sqlite>,
{
    let limit = i64::from(limit.min(MAX_CHUNK_KEYS_PAGE));
    let raw = sqlx::query_scalar::<_, i64>(
        "SELECT key FROM chunk WHERE ?1 IS NULL OR key > ?1 ORDER BY key LIMIT ?2",
    )
    .bind(after)
    .bind(limit)
    .fetch_all(executor)
    .await?;
    let mut page = ChunkKeyPage {
        last: raw.last().copied(),
        rows: raw.len(),
        ..ChunkKeyPage::default()
    };
    for value in raw {
        match ChunkKey::from_raw(value) {
            Some(key) => page.keys.push(key),
            None => page.invalid.push(value),
        }
    }
    Ok(page)
}

/// At most one checkpoint per chunk and one change per key: two would leave the outcome to
/// their order, which no caller means.
fn check(rewrite: &Rewrite) -> Result<(), DbError> {
    let mut chunks = BTreeSet::new();
    for checkpoint in &rewrite.checkpoints {
        if !chunks.insert(checkpoint.chunk) {
            return Err(DbError::InvalidBatch(format!(
                "two checkpoints of chunk {:?} in one rewrite",
                checkpoint.chunk.pos()
            )));
        }
    }
    let mut keys = BTreeSet::new();
    for change in &rewrite.meta {
        if !keys.insert(change.key.as_str()) {
            return Err(DbError::InvalidBatch(format!(
                "two changes of world_meta key {} in one rewrite",
                change.key.as_str()
            )));
        }
    }
    Ok(())
}

/// Deletes the stored surface (ADR 0046 step L3) of every chunk column a checkpoint of the
/// rewrite is in: the rewrite changed blocks (removed ones became air), so a stored top may
/// name a block that is gone or a height that is no longer the top. The server finds the
/// surface again from the chunks when they load; until then the column reads as generated.
async fn delete_surfaces(
    tx: &mut Transaction<'static, Sqlite>,
    checkpoints: &[Checkpoint],
) -> Result<(), DbError> {
    let columns: BTreeSet<ColumnKey> = checkpoints
        .iter()
        .map(|checkpoint| ColumnKey::of_chunk(checkpoint.chunk))
        .collect();
    for column in columns {
        sqlx::query("DELETE FROM column_surface WHERE key = ?1")
            .bind(column.get())
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn write(tx: &mut Transaction<'static, Sqlite>, rewrite: &Rewrite) -> Result<(), DbError> {
    chunks::write_checkpoints(tx, &rewrite.checkpoints).await?;
    delete_surfaces(tx, &rewrite.checkpoints).await?;
    failpoints::point(failpoints::REWRITE_CHUNKS_WRITTEN);
    for MetaChange { key, value } in &rewrite.meta {
        match value {
            Some(value) => {
                sqlx::query(
                    "INSERT INTO world_meta (key, value) VALUES (?1, ?2) \
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                )
                .bind(key.as_str())
                .bind(value.as_str())
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM world_meta WHERE key = ?1")
                    .bind(key.as_str())
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}
