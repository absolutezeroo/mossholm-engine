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
mod players;
#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64};

use game_voxel::{BlockId, BlockNameRow};
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::sqlite::{
    SqliteAutoVacuum, SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions,
    SqliteSynchronous,
};
use sqlx::{Sqlite, Transaction};

use crate::{DbError, DbSettings, Durability, MetaKey, OpenError, Outcome, Request};

/// The schema migrations of `migrations/`, embedded at compile time (`build.rs` rebuilds the
/// crate when a file there changes).
pub(crate) static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Page size of a new world file. A format decision rather than a tunable (ADR 0006 amendment:
/// SQLite's recommended default; it cannot change once the file is in WAL mode): to revisit
/// only with the chunk blob bench of step S4b.
pub const PAGE_SIZE: u32 = 4_096;

/// The SQLite this build runs must be newer than this one (WAL-reset bug fixed after it, ADR
/// 0006 amendment of 2026-12-10). Checked by a test on the bundled library.
pub const MIN_SQLITE_VERSION: (u32, u32, u32) = (3, 51, 3);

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
    pub next_player: Option<game_protocol::PlayerId>,
}

/// An open world database: its writer connection (the readers of chunk loads own their own
/// connections, `writer/load.rs`).
pub(crate) struct Database {
    writer: SqlitePool,
    /// The `chunk_edits.seq` of the next journal row (`chunks::next_seq` at open).
    next_seq: AtomicI64,
    /// Set by a failed `CommitTick`: later ones are refused (`DbError::JournalHalted`).
    journal_halted: AtomicBool,
}

impl Database {
    /// Opens (or creates) the database at `path`: writer pool with its PRAGMAs, integrity
    /// check, migrations, the journal's next `seq`.
    pub(crate) async fn open(
        path: &Path,
        settings: &DbSettings,
    ) -> Result<(Self, OpenInfo), OpenError> {
        let created = !matches!(path.try_exists(), Ok(true));
        let connect = |source| OpenError::Connect {
            path: path.to_owned(),
            source,
        };
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            // Never recycled: its PRAGMAs and statement cache stay for the whole run.
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(writer_options(path, settings))
            .await
            .map_err(connect)?;
        if let Err(e) = check_and_migrate(&writer, path, settings).await {
            writer.close().await;
            return Err(e);
        }
        let next_seq = match chunks::next_seq(&writer).await {
            Ok(Some(next_seq)) => next_seq,
            failed => {
                writer.close().await;
                return Err(match failed {
                    Err(e) => connect(e),
                    Ok(_) => OpenError::Corrupt {
                        path: path.to_owned(),
                        problems: vec!["chunk_edits.seq is at its largest value".to_owned()],
                    },
                });
            }
        };
        let next_player = match players::largest_player_id(&writer).await {
            Ok(largest) => match u32::try_from(largest) {
                Ok(largest) => game_protocol::PlayerId::new(largest).map_or(
                    Some(game_protocol::PlayerId::FIRST),
                    game_protocol::PlayerId::next,
                ),
                Err(_) => {
                    writer.close().await;
                    return Err(OpenError::Corrupt {
                        path: path.to_owned(),
                        problems: vec![format!("player id {largest} is not a u32")],
                    });
                }
            },
            Err(e) => {
                writer.close().await;
                return Err(connect(e));
            }
        };
        let database = Self {
            writer,
            next_seq: AtomicI64::new(next_seq),
            journal_halted: AtomicBool::new(false),
        };
        match sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
            .fetch_one(&database.writer)
            .await
        {
            Ok(sqlite_version) => Ok((
                database,
                OpenInfo {
                    sqlite_version,
                    created,
                    next_player,
                },
            )),
            Err(e) => {
                database.close_pools().await;
                Err(connect(e))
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
        }
    }

    async fn block_names(&self) -> Result<Vec<BlockNameRow>, DbError> {
        let rows =
            sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM block_names ORDER BY id")
                .fetch_all(&self.writer)
                .await?;
        rows.into_iter()
            .map(|(id, name)| match u16::try_from(id) {
                Ok(id) => Ok(BlockNameRow {
                    id: BlockId(id),
                    name,
                }),
                Err(_) => Err(DbError::Corrupt {
                    table: "block_names",
                    detail: format!("id {id} of `{name}` is not a block id"),
                }),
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

    async fn close_pools(self) {
        self.writer.close().await;
    }

    /// The writer pool, for tests that look at its connection's PRAGMAs and schema.
    #[cfg(test)]
    pub(crate) fn writer(&self) -> &SqlitePool {
        &self.writer
    }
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
        .bind(row.name.clone())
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
fn common_options(path: &Path, settings: &DbSettings) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .foreign_keys(true)
        .busy_timeout(settings.busy_timeout)
        .pragma("mmap_size", "0")
}
