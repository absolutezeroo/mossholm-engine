//! Chunks rewritten outside the game's history (ADR 0037's content removal and repair of
//! unreadable chunks, at start-up): the saved chunks' keys walked page by page, and a
//! [`Rewrite`] (checkpoints, chunks forgotten, sky rows, the stored surfaces of their chunk
//! columns deleted, then `world_meta` changes) committed in one transaction, with its kill
//! points.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use sqlx::{Sqlite, Transaction};

use super::{Database, chunks, rollback};
use crate::chunk::{ChunkKey, ColumnKey, SavedChunk};
use crate::meta::MetaChange;
use crate::request::{ChunkKeyPage, MAX_CHUNK_KEYS_PAGE};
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
    /// replaced, its journal deleted), its forgotten chunks deleted, its sky rows, the stored
    /// surfaces of their chunk columns deleted, then its `world_meta` changes. Checked first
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

/// A page of the key walk: the rows after `?1`, found by the key. With a condition that also
/// answers "from the first" (`?1 IS NULL OR key > ?1`) SQLite reads the table from its start at
/// every page: the walk's cost grew with the square of the world.
const CHUNK_KEY_PAGE: &str = "SELECT key FROM chunk WHERE key > ?1 ORDER BY key LIMIT ?2";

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
    let raw = sqlx::query_scalar::<_, i64>(CHUNK_KEY_PAGE)
        // From the first row: below any value one holds, a damaged one included.
        .bind(after.unwrap_or(i64::MIN))
        .bind(limit)
        .fetch_all(executor)
        .await?;
    let mut page = ChunkKeyPage {
        last: raw.last().copied(),
        rows: raw.len(),
        ..ChunkKeyPage::default()
    };
    for value in raw {
        match ChunkKey::main_from_raw(value) {
            Some(key) => page.keys.push(key),
            None => page.invalid.push(value),
        }
    }
    Ok(page)
}

/// Every chunk the rewrite writes or forgets.
fn chunks_of(rewrite: &Rewrite) -> impl Iterator<Item = ChunkKey> {
    let written = rewrite
        .checkpoints
        .iter()
        .map(|checkpoint| checkpoint.chunk);
    written.chain(rewrite.forgotten.iter().copied())
}

/// Each chunk named once, at most one sky write per chunk and one change per key: two would
/// leave the outcome to their order, which no caller means.
fn check(rewrite: &Rewrite) -> Result<(), DbError> {
    let mut chunks = BTreeSet::new();
    for chunk in chunks_of(rewrite) {
        if !chunks.insert(chunk) {
            return Err(DbError::InvalidBatch(format!(
                "chunk {:?} named twice in one rewrite",
                chunk.pos()
            )));
        }
    }
    let mut skies = BTreeSet::new();
    for write in &rewrite.sky {
        if !skies.insert(write.chunk) {
            return Err(DbError::InvalidBatch(format!(
                "two sky writes of chunk {:?} in one rewrite",
                write.chunk.pos()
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

/// Deletes the chunks the rewrite forgets, with everything stored about them: their journal
/// (a row left would be replayed over the generated chunk, or read as damage), their sky, and what
/// time was making of their blocks (the generated ones begin again).
async fn delete_forgotten(
    tx: &mut Transaction<'static, Sqlite>,
    forgotten: &[ChunkKey],
) -> Result<(), DbError> {
    for chunk in forgotten {
        for delete in [
            "DELETE FROM chunk WHERE key = ?1",
            "DELETE FROM chunk_edits WHERE chunk = ?1",
            "DELETE FROM chunk_sky WHERE key = ?1",
            "DELETE FROM timed_cell WHERE chunk = ?1",
            "DELETE FROM timed_chunk WHERE chunk = ?1",
            "DELETE FROM cell_data WHERE chunk = ?1",
            "DELETE FROM block_work WHERE chunk = ?1",
            "DELETE FROM block_fluid WHERE chunk = ?1",
        ] {
            sqlx::query(delete)
                .bind(chunk.get())
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}

/// Deletes the stored surface (ADR 0046) of every chunk column the rewrite changes a
/// chunk of: a stored top may name a block that is gone or a height that is no longer the top.
/// The server finds the surface again from the chunks when they load; until then the column
/// reads as generated.
async fn delete_surfaces(
    tx: &mut Transaction<'static, Sqlite>,
    rewrite: &Rewrite,
) -> Result<(), DbError> {
    let columns: BTreeSet<ColumnKey> = chunks_of(rewrite).map(ColumnKey::of_chunk).collect();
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
    delete_forgotten(tx, &rewrite.forgotten).await?;
    chunks::write_sky(tx, &rewrite.sky).await?;
    delete_surfaces(tx, rewrite).await?;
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
