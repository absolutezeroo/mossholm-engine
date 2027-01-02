//! The tick commit: one [`TickBatch`] in one `BEGIN IMMEDIATE`
//! transaction, in the order new players, joins, journal rows, checkpoints, stored sky
//! columns, stored surfaces, records of the cells time changes, item operations, creatures, player saves,
//! their gauges and statuses, permission changes, the world's clock; the commit tried again while its failure may pass (a lock, a full disk), the journal halted by any
//! other one; the kill points between the steps; the rows' timestamps.
//! What each step writes is in `chunks.rs`, `items.rs`, `creatures.rs`, `players.rs`, `permissions.rs` and
//! `clock.rs`.

use std::sync::atomic::Ordering;
use std::time::Duration;

use sqlx::{Sqlite, Transaction};
use tokio::time::{Instant, sleep};

use super::{Database, chunks, clock, creatures, items, mod_data, permissions, players, rollback};
use crate::chunk::SavedChunk;
use crate::{DbError, TickBatch, failpoints};

#[cfg(test)]
mod tests;

/// Wait before the second attempt of a tick commit; each one after waits twice as long, up to
/// [`LONGEST_RETRY_WAIT`].
const FIRST_RETRY_WAIT: Duration = Duration::from_millis(50);
const LONGEST_RETRY_WAIT: Duration = Duration::from_secs(1);

impl Database {
    /// Commits `batch` in one `BEGIN IMMEDIATE` transaction: the journal rows first, each after
    /// the last of its chunk, then each checkpoint (upsert of the chunk's row, then deletion of
    /// all its journal rows), with the batch's players around them, its permission changes (each
    /// with its audit row) and the world's clock last. An empty batch writes nothing.
    ///
    /// The batch is checked before anything is written ([`DbError::InvalidBatch`]). Any
    /// failure rolls the whole tick back. One that may pass ([`may_pass`]) is tried again, the
    /// same batch, for `commit_retry`; any other, or one that lasted, **halts the journal**: every
    /// later `CommitTick`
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
        let result = self.commit_retrying(batch).await;
        if result.is_err() {
            self.journal_halted.store(true, Ordering::Relaxed);
        }
        result
    }

    /// Tries `batch` again while its failure may pass, for `commit_retry` at most (the last
    /// attempt may itself wait `busy_timeout` for a lock). The attempts write the same tick once:
    /// a failed one is rolled back whole, `COMMIT` included (SQLite reports an error only for a
    /// transaction it did not commit). Nothing is reordered: the writer serves one request at a
    /// time, and the ticks after this one wait in its queue.
    async fn commit_retrying(&self, batch: &TickBatch) -> Result<Vec<SavedChunk>, DbError> {
        let started = Instant::now();
        let mut wait = FIRST_RETRY_WAIT;
        let mut retried = false;
        loop {
            let error = match self.try_commit_tick(batch).await {
                Ok(saved) => {
                    if retried {
                        tracing::info!(
                            after_ms = started.elapsed().as_millis(),
                            "world database: the tick commit went through"
                        );
                    }
                    return Ok(saved);
                }
                Err(error) => error,
            };
            if !may_pass(&error) || started.elapsed().saturating_add(wait) > self.commit_retry {
                return Err(error);
            }
            if !retried {
                tracing::warn!(%error, "world database: a tick commit failed, trying it again");
            }
            retried = true;
            sleep(wait).await;
            wait = wait.saturating_mul(2).min(LONGEST_RETRY_WAIT);
        }
    }

    async fn try_commit_tick(&self, batch: &TickBatch) -> Result<Vec<SavedChunk>, DbError> {
        chunks::check(batch)?;
        players::check(batch)?;
        items::check(batch)?;
        creatures::check(batch)?;
        permissions::check(batch)?;
        clock::check(batch)?;
        mod_data::check(batch)?;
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
        chunks::write_edits(tx, &batch.edits).await?;
        failpoints::point(failpoints::TICK_EDITS_WRITTEN);
        chunks::write_checkpoints(tx, &batch.checkpoints).await?;
        chunks::write_sky(tx, &batch.sky).await?;
        chunks::write_surface(tx, &batch.surface).await?;
        chunks::write_timed(tx, &batch.timed).await?;
        chunks::write_released(tx, &batch.released).await?;
        chunks::write_data(tx, &batch.data).await?;
        chunks::write_work(tx, &batch.work).await?;
        chunks::write_fluids(tx, &batch.fluids).await?;
        failpoints::point(failpoints::TICK_CHUNKS_WRITTEN);
        // In the transaction of the blocks they came from (INV-24), their owners already there.
        items::write(tx, &batch.items, now_ms).await?;
        items::write_lying(tx, &batch.lying).await?;
        items::write_owed(tx, &batch.owed).await?;
        // What one that is gone gives is among the items above: both or neither.
        creatures::write(tx, batch).await?;
        failpoints::point(failpoints::TICK_ITEMS_WRITTEN);
        // What the scripts noted of the same events: kept or lost with them.
        mod_data::write(tx, batch).await?;
        // The players at the end of the tick, in the world state this transaction holds.
        players::write_saves(tx, &batch.player_saves, now_ms).await?;
        players::write_gauges(tx, &batch.gauge_saves).await?;
        players::write_statuses(tx, &batch.status_saves).await?;
        players::write_cooldowns(tx, &batch.cooldown_saves).await?;
        players::write_modes(tx, &batch.mode_saves).await?;
        players::write_ways(tx, &batch.way_saves).await?;
        // Roles and grants after them: each cites a player whose row exists by now.
        permissions::write(tx, &batch.permissions, now_ms).await?;
        // With the rows of the tick, so no time they hold is ever ahead of the stored clock.
        clock::write_meta(tx, &batch.meta).await?;
        clock::write_realm_meta(tx, &batch.realm_meta).await?;
        clock::write(tx, batch.clock).await?;
        Ok(())
    }
}

/// Whether the batch that failed with `error` may commit a moment later, unchanged: the disk or
/// another program refused it, not the database's content.
fn may_pass(error: &DbError) -> bool {
    let DbError::Sql(sqlx::Error::Database(error)) = error else {
        return false;
    };
    error
        .code()
        .and_then(|code| code.parse().ok())
        .is_some_and(code_may_pass)
}

/// [`may_pass`] on an extended SQLite result code (`SQLITE_BUSY`, `SQLITE_IOERR` and `SQLITE_FULL`
/// are the primary ones, in its low byte). Never after a failed sync (`SQLITE_IOERR_FSYNC`,
/// `SQLITE_IOERR_DIR_FSYNC`): the system may have dropped pages of earlier commits it reported
/// written, and a second sync that succeeds would hide it.
fn code_may_pass(code: i32) -> bool {
    const BUSY: i32 = 5;
    const IOERR: i32 = 10;
    const FULL: i32 = 13;
    const IOERR_FSYNC: i32 = IOERR | (4 << 8);
    const IOERR_DIR_FSYNC: i32 = IOERR | (5 << 8);
    !matches!(code, IOERR_FSYNC | IOERR_DIR_FSYNC) && matches!(code & 0xff, BUSY | IOERR | FULL)
}

/// Now, in Unix milliseconds (the rows' timestamps, bound by the writer).
pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}
