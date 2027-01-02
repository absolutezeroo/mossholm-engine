//! The world database itself (`<world folder>/world.sqlite`, ADR 0006 amendment of
//! 2026-12-10): async, owned and driven by the writer thread only (`writer.rs`), never by the
//! tick.
//!
//! - One **writer pool of one connection**: every write is a `BEGIN IMMEDIATE` transaction on
//!   it (the write lock taken at the start, so a transaction never fails half-way on an upgrade
//!   from read to write), so writes are serialized by construction.
//! - Start-up reads (block names, `world_meta`) go through the writer connection; chunk loads
//!   through readers that own read-only connections (`writer/load.rs`): WAL readers never wait
//!   for the writer and see the last commit.
//! - PRAGMAs: on every connection `foreign_keys`, `busy_timeout` and no memory map; on the
//!   writer also WAL (persistent, set when the file is created, with `page_size` and
//!   `auto_vacuum` before the first table), `synchronous` from [`Durability`] and
//!   `journal_size_limit`.
//! - Opening runs `PRAGMA quick_check` (a setting) and the embedded migrations.

mod chunks;
pub(crate) mod clock;
mod creatures;
mod endings;
mod items;
mod mod_data;
mod permissions;
mod players;
mod realms;
mod rename;
pub(crate) mod rewrite;
mod shares;
mod tick;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use game_protocol::PlayerId;
use game_voxel::{BlockId, registry::BlockNameRow};
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::sqlite::{
    SqliteAutoVacuum, SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions,
    SqliteSynchronous,
};
use sqlx::{Sqlite, Transaction};

use crate::{DbError, DbSettings, Durability, MetaKey, OpenError, Outcome, Request};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod upgrade_tests;

/// The schema migrations of `migrations/`, embedded at compile time (`build.rs` rebuilds the
/// crate when a file there changes).
pub(crate) static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Page size of a new world file. A format decision rather than a tunable (ADR 0006 amendment:
/// SQLite's recommended default; it cannot change once the file is in WAL mode): to revisit
/// only with the chunk blob bench.
pub(crate) const PAGE_SIZE: u32 = 4_096;

/// The SQLite this build runs must be newer than this one (WAL-reset bug fixed after it, ADR
/// 0006 amendment of 2026-12-10). Checked by a test on the bundled library.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "checked by the test `the_bundled_sqlite_is_recent_enough` only"
    )
)]
pub(crate) const MIN_SQLITE_VERSION: (u32, u32, u32) = (3, 51, 3);

/// What opening found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OpenInfo {
    /// `sqlite_version()` of the bundled library.
    pub sqlite_version: String,
    /// The file did not exist: this open created it.
    pub created: bool,
    /// The first `PlayerId` never written (above every `player.id` and its `AUTOINCREMENT`
    /// ledger: ids are never reused, INV-29), where the tick's allocator starts; `None` once
    /// every `u32` id was given.
    pub next_player: Option<PlayerId>,
}

/// An open world database: its writer connection (the readers of chunk loads own their own
/// connections, `writer/load.rs`).
pub(crate) struct Database {
    writer: SqlitePool,
    /// Set by a failed `CommitTick`: later ones are refused (`DbError::JournalHalted`).
    journal_halted: AtomicBool,
    /// [`DbSettings::commit_retry`].
    commit_retry: Duration,
}

impl Database {
    /// Opens (or creates) the database at `path`: writer pool with its PRAGMAs, integrity
    /// check, migrations.
    pub(crate) async fn open(
        path: &Path,
        settings: &DbSettings,
    ) -> Result<(Self, OpenInfo), OpenError> {
        let created = !matches!(path.try_exists(), Ok(true));
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            // Never recycled: its PRAGMAs and statement cache stay for the whole run.
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(writer_options(path, settings))
            .await
            .map_err(|source| OpenError::Connect {
                path: path.to_owned(),
                source,
            })?;
        let initialized = init(&writer, path, settings).await;
        match initialized {
            Ok(Initialized {
                next_player,
                sqlite_version,
            }) => Ok((
                Self {
                    writer,
                    journal_halted: AtomicBool::new(false),
                    commit_retry: settings.commit_retry,
                },
                OpenInfo {
                    sqlite_version,
                    created,
                    next_player,
                },
            )),
            Err(e) => {
                writer.close().await;
                Err(e)
            }
        }
    }

    /// Serves one request.
    pub(crate) async fn handle(&self, request: Request) -> Result<Outcome, DbError> {
        match request {
            Request::BlockNames => self.block_names().await.map(Outcome::BlockNames),
            Request::RecordBlockNames(rows) => self
                .record_block_names(&rows)
                .await
                .map(|()| Outcome::Recorded),
            Request::GetMeta(key) => self.meta(key).await.map(Outcome::Meta),
            Request::SetMeta { key, value } => {
                self.set_meta(key, value).await.map(|()| Outcome::MetaSet)
            }
            Request::Flush => self.checkpoint().await.map(|()| Outcome::Flushed),
            Request::CommitTick(batch) => {
                self.commit_tick(&batch).await.map(Outcome::TickCommitted)
            }
            Request::ChunkKeys { after, limit } => {
                self.chunk_keys(after, limit).await.map(Outcome::ChunkKeys)
            }
            Request::Rewrite(rewrite) => self.rewrite(&rewrite).await.map(Outcome::Rewritten),
            Request::Carrying(all) => self.carrying(&all).await.map(Outcome::Carrying),
            Request::Rename(renaming) => self.rename(&renaming).await.map(Outcome::Renamed),
            Request::ModData => mod_data::load(&self.writer).await.map(Outcome::ModData),
            Request::ReserveItemIds { count } => items::reserve(&self.writer, count)
                .await
                .map(Outcome::ItemIds),
            Request::OpenRealm(asked) => (self.open_realm(asked).await)
                .map(|(realm, made)| Outcome::RealmOpened { realm, made }),
            Request::LeaveRealms {
                which,
                now,
                at_once,
            } => {
                let left = self.leave_realms(&which, now, at_once).await;
                left.map(|()| Outcome::RealmsLeft)
            }
            Request::LetIn { realm, players } => {
                let written = self.let_in(realm, &players).await;
                written.map(|()| Outcome::RealmsLeft)
            }
            Request::EndRealms { now } => self.end_realms(now).await.map(Outcome::RealmEnding),
            Request::Waiting(player) => {
                let waits = self.waiting(player).await;
                waits.map(|stacks| Outcome::Waiting { player, stacks })
            }
            Request::ReleaseTimed { at } => {
                let released = self.release_timed(at).await;
                released.map(|()| Outcome::ReleasedTimed)
            }
        }
    }

    async fn block_names(&self) -> Result<Vec<BlockNameRow>, DbError> {
        let rows =
            sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM block_names ORDER BY id")
                .fetch_all(&self.writer)
                .await?;
        rows.into_iter()
            .map(|(id, name)| {
                block_id_from_db("block_names", id).map(|id| BlockNameRow { id, name })
            })
            .collect()
    }

    async fn record_block_names(&self, rows: &[BlockNameRow]) -> Result<(), DbError> {
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match append_block_names(&mut tx, rows).await {
            Ok(()) => Ok(tx.commit().await?),
            Err(e) => {
                rollback(tx).await;
                Err(e)
            }
        }
    }

    /// One search of the cells' key for each chunk that has some, not a walk over the cells.
    async fn release_timed(&self, at: u64) -> Result<(), DbError> {
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        let written = sqlx::query(
            "WITH RECURSIVE with_cells (chunk) AS ( \
                 SELECT MIN(chunk) FROM timed_cell \
                 UNION ALL \
                 SELECT (SELECT MIN(chunk) FROM timed_cell \
                         WHERE timed_cell.chunk > with_cells.chunk) \
                 FROM with_cells WHERE with_cells.chunk IS NOT NULL \
             ) \
             INSERT INTO timed_chunk (chunk, released) \
             SELECT chunk, ?1 FROM with_cells \
             WHERE chunk IS NOT NULL AND chunk NOT IN (SELECT chunk FROM timed_chunk)",
        )
        .bind(crate::chunk::time_to_db(at))
        .execute(&mut *tx)
        .await;
        match written {
            Ok(_) => Ok(tx.commit().await?),
            Err(e) => {
                rollback(tx).await;
                Err(e.into())
            }
        }
    }

    async fn meta(&self, key: MetaKey) -> Result<Option<String>, DbError> {
        Ok(
            sqlx::query_scalar::<_, String>("SELECT value FROM world_meta WHERE key = ?1")
                .bind(key.as_str())
                .fetch_optional(&self.writer)
                .await?,
        )
    }

    async fn set_meta(&self, key: MetaKey, value: String) -> Result<(), DbError> {
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        let written = sqlx::query(
            "INSERT INTO world_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(key.as_str())
        .bind(value)
        .execute(&mut *tx)
        .await;
        match written {
            Ok(_) => Ok(tx.commit().await?),
            Err(e) => {
                rollback(tx).await;
                Err(e.into())
            }
        }
    }

    /// A passive checkpoint: copies what it can of the WAL into the database file and syncs
    /// it, without waiting for readers or blocking the next write.
    pub(crate) async fn checkpoint(&self) -> Result<(), DbError> {
        sqlx::query("PRAGMA wal_checkpoint(PASSIVE)")
            .execute(&self.writer)
            .await?;
        Ok(())
    }

    /// The last checkpoint (`TRUNCATE`: the WAL folded into the file and emptied) and
    /// `PRAGMA optimize`, then the writer closed. The chunk readers are joined before (they
    /// would hold the WAL).
    pub(crate) async fn close(self) -> Result<(), DbError> {
        let truncated = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.writer)
            .await;
        let optimized = sqlx::query("PRAGMA optimize").execute(&self.writer).await;
        self.writer.close().await;
        truncated?;
        optimized?;
        Ok(())
    }

    /// The writer pool, for tests that look at its connection's PRAGMAs and schema.
    #[cfg(test)]
    pub(crate) fn writer(&self) -> &SqlitePool {
        &self.writer
    }
}

/// What opening reads once the file is checked and migrated.
struct Initialized {
    next_player: Option<PlayerId>,
    sqlite_version: String,
}

/// Everything opening does on the new writer connection: integrity check and migrations, then
/// the `PlayerId` floor and the SQLite version. On error the caller closes the writer (one place
/// for every failure).
async fn init(
    writer: &SqlitePool,
    path: &Path,
    settings: &DbSettings,
) -> Result<Initialized, OpenError> {
    let connect = |source| OpenError::Connect {
        path: path.to_owned(),
        source,
    };
    let corrupt = |problem: String| OpenError::Corrupt {
        path: path.to_owned(),
        problems: vec![problem],
    };
    check_and_migrate(writer, path, settings).await?;
    let largest = players::largest_player_id(writer).await.map_err(connect)?;
    let next_player = players::next_player_after(largest).map_err(corrupt)?;
    let sqlite_version = sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
        .fetch_one(writer)
        .await
        .map_err(connect)?;
    Ok(Initialized {
        next_player,
        sqlite_version,
    })
}

/// Integrity check (if enabled) then migrations, on the writer connection.
async fn check_and_migrate(
    writer: &SqlitePool,
    path: &Path,
    settings: &DbSettings,
) -> Result<(), OpenError> {
    let path_buf = || PathBuf::from(path);
    if settings.quick_check {
        let problems = sqlx::query_scalar::<_, String>("PRAGMA quick_check")
            .fetch_all(writer)
            .await
            .map_err(|source| OpenError::Connect {
                path: path_buf(),
                source,
            })?;
        if problems != ["ok"] {
            return Err(OpenError::Corrupt {
                path: path_buf(),
                problems,
            });
        }
    }
    MIGRATOR.run(writer).await.map_err(|e| match e {
        MigrateError::VersionMissing(version) => OpenError::NewerSchema {
            path: path_buf(),
            version,
        },
        source => OpenError::Migrate {
            path: path_buf(),
            source,
        },
    })
}

/// A block id read from `table` (`block_names.id`, `chunk_edits.block`): a `u16`, else
/// [`DbError::Corrupt`].
pub(crate) fn block_id_from_db(table: &'static str, raw: i64) -> Result<BlockId, DbError> {
    u16::try_from(raw)
        .map(BlockId)
        .map_err(|_| DbError::corrupt(table, format!("{raw} is not a block id")))
}

/// Appends each row at the next free id, checking it: `rows_affected` is 0 when the row's id
/// is not one past the largest, so a reused or skipped id fails instead of being written.
async fn append_block_names(
    tx: &mut Transaction<'static, Sqlite>,
    rows: &[BlockNameRow],
) -> Result<(), DbError> {
    for row in rows {
        let written = sqlx::query(
            "INSERT INTO block_names (id, name) SELECT ?1, ?2 \
             WHERE ?1 = (SELECT COALESCE(MAX(id) + 1, 0) FROM block_names)",
        )
        .bind(i64::from(row.id.0))
        .bind(row.name.as_str())
        .execute(&mut **tx)
        .await?;
        if written.rows_affected() != 1 {
            return Err(DbError::NotAppended {
                id: row.id.0,
                name: row.name.clone(),
            });
        }
    }
    Ok(())
}

/// Rolls back explicitly, so the outcome is known now (a dropped transaction only queues its
/// rollback). A failed rollback is logged: the request's own error is the one reported.
async fn rollback(tx: Transaction<'static, Sqlite>) {
    if let Err(e) = tx.rollback().await {
        tracing::error!(error = %e, "world database: rollback failed");
    }
}

/// The writer connection: creates the file, sets its persistent format (page size, no
/// auto-vacuum, WAL) and the per-connection PRAGMAs.
fn writer_options(path: &Path, settings: &DbSettings) -> SqliteConnectOptions {
    common_options(path, settings)
        .create_if_missing(true)
        .page_size(PAGE_SIZE)
        .auto_vacuum(SqliteAutoVacuum::None)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(match settings.durability {
            Durability::Normal => SqliteSynchronous::Normal,
            Durability::Full => SqliteSynchronous::Full,
        })
        .pragma(
            "journal_size_limit",
            settings.journal_size_limit.to_string(),
        )
        .thread_name(|id| format!("world-db-writer-{id}"))
}

/// The read-only connections: never create the file nor change its journal mode.
pub(crate) fn reader_options(path: &Path, settings: &DbSettings) -> SqliteConnectOptions {
    common_options(path, settings)
        .read_only(true)
        .thread_name(|id| format!("world-db-reader-{id}"))
}

/// What both kinds of connection set: the file, foreign keys, the busy timeout, no memory map
/// (a stray write through a mapping corrupts the file, SQLite's "how to corrupt").
pub(crate) fn common_options(path: &Path, settings: &DbSettings) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .foreign_keys(true)
        .busy_timeout(settings.busy_timeout)
        .pragma("mmap_size", "0")
}
