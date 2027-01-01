//! A blocking, read-only look at a world database that is not open in this process (ADR 0031's
//! world list, ADR 0037's missing content): [`WorldProbe`]. Outside the writer thread, on the
//! caller's thread (blocking: never in a system, INV-09, nor inside an async runtime), through
//! one read-only connection that never creates the file, runs no migration and writes nothing
//! to the world. The world may be closed or open in another process (WAL readers never block
//! its writer).
//!
//! A closed world (no `-wal` file) is read `immutable`: a read-only connection to a WAL
//! database creates its `-wal` and `-shm` files and cannot remove them, which would leave
//! files in a closed world's folder at every listing. A world closed cleanly has every commit
//! in its main file (the last connection to close checkpoints the WAL into it and deletes it);
//! one that crashed, or that is open, has a `-wal` and is read through it like any reader. A
//! world opened by another process between the check and a read is read again through its WAL
//! (its `-wal` appeared meanwhile).
//!
//! The probe also takes a world's verified backup (`probe/backup.rs`, ADR 0037): on its own
//! connection, before the world is opened or while its writer has nothing to do, so before
//! anything the backup is made for is written to it.

mod backup;
mod stacks;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use game_voxel::registry::BlockNameRow;
use sqlx::Connection as _;
use sqlx::sqlite::SqliteConnection;

use crate::database::rewrite::chunk_key_page;
use crate::database::{MIGRATOR, block_id_from_db, clock, common_options, reader_options};
use crate::writer::load_chunk;
use crate::{ChunkKey, ChunkKeyPage, DbError, DbSettings, LoadAnswer, MetaKey};

pub use backup::{
    BACKUP_DATABASE, Backup, BackupCounts, BackupError, TMP_SUFFIX, remove_stale_backups,
    retry_refused,
};
pub use stacks::{AlikeStacks, LargestStack};

/// How long a probe waits for a lock: a list never waits for a busy world.
const PROBE_BUSY_TIMEOUT: Duration = Duration::from_millis(200);

/// A read-only connection to a world database (module doc). Closed by [`WorldProbe::close`],
/// or when dropped (its file handles go before the caller moves on: a world's deletion follows
/// a listing on Windows).
pub struct WorldProbe {
    runtime: tokio::runtime::Runtime,
    path: PathBuf,
    connection: Option<SqliteConnection>,
    /// Read without its WAL: the world had no `-wal` file when it was last connected.
    immutable: bool,
}

impl WorldProbe {
    /// Connects to the world database at `path`, or `None` when it holds no world: the file
    /// does not exist or is empty (a world never started), or it has no table yet (its
    /// creation was interrupted, the next open goes on with it). An empty file is never
    /// connected to: SQLite deletes a `-wal` left beside it, which may be all that is left of a
    /// world. Nothing is ever created. Any other failure (not a database, a file that cannot be
    /// looked at, a call from inside an async runtime) is an error.
    pub fn open(path: &Path) -> Result<Option<Self>, DbError> {
        match std::fs::metadata(path) {
            Ok(file) if file.is_file() && file.len() > 0 => {}
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(DbError::Sql(sqlx::Error::Io(e))),
        }
        // `block_on` inside a runtime would panic (INV-03): refused instead.
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(DbError::Sql(sqlx::Error::Configuration(
                "a world probe is blocking: use it outside an async runtime".into(),
            )));
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|e| DbError::Sql(sqlx::Error::Io(e)))?;
        let immutable = !wal_of(path).exists();
        let connection = runtime.block_on(connect(path, immutable))?;
        let mut probe = Self {
            runtime,
            path: path.to_owned(),
            connection: Some(connection),
            immutable,
        };
        Ok(probe.holds_a_table()?.then_some(probe))
    }

    /// Whether the file has a table besides the migrations' own list, which is written before
    /// the first migration is applied.
    fn holds_a_table(&mut self) -> Result<bool, DbError> {
        self.read(async |connection| {
            let tables = sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM sqlite_master \
                 WHERE type = 'table' AND name <> '_sqlx_migrations'",
            )
            .fetch_one(&mut *connection)
            .await?;
            Ok(tables > 0)
        })
    }

    /// The value of `key` in `world_meta`, `None` when it has none.
    pub fn meta(&mut self, key: MetaKey) -> Result<Option<String>, DbError> {
        self.read(async |connection| {
            Ok(
                sqlx::query_scalar::<_, String>("SELECT value FROM world_meta WHERE key = ?1")
                    .bind(key.as_str())
                    .fetch_optional(&mut *connection)
                    .await?,
            )
        })
    }

    /// The world's clock as it was last saved, in game ticks (0: none yet; `Corrupt` for a value
    /// no server writes).
    pub fn world_clock(&mut self) -> Result<u64, DbError> {
        clock::from_db(self.meta(MetaKey::WorldClock)?.as_deref())
    }

    /// The whole block name table, by id (a stored id past a `u16` is `Corrupt`).
    pub fn block_names(&mut self) -> Result<Vec<BlockNameRow>, DbError> {
        self.read(async |connection| {
            let rows =
                sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM block_names ORDER BY id")
                    .fetch_all(&mut *connection)
                    .await?;
            rows.into_iter()
                .map(|(id, name)| {
                    block_id_from_db("block_names", id).map(|id| BlockNameRow { id, name })
                })
                .collect()
        })
    }

    /// The highest migration applied to the world (0 for a database without any): a world
    /// below [`latest_schema_version`] is migrated at its next open, and its chunks cannot be
    /// read with this build's statements until then.
    pub fn schema_version(&mut self) -> Result<i64, DbError> {
        self.read(async |connection| {
            Ok(sqlx::query_scalar::<_, i64>(
                "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations",
            )
            .fetch_one(&mut *connection)
            .await?)
        })
    }

    /// One page of the saved chunks' keys after the stored value `after`
    /// ([`Request::ChunkKeys`](crate::Request::ChunkKeys)'s walk, read-only).
    pub fn chunk_keys(&mut self, after: Option<i64>, limit: u32) -> Result<ChunkKeyPage, DbError> {
        self.read(async |connection| chunk_key_page(&mut *connection, after, limit).await)
    }

    /// One saved chunk, read as a chunk load reads it (checkpoint and journal in one read
    /// transaction, the same checks): `world-check`'s full scan.
    pub fn chunk(&mut self, chunk: ChunkKey) -> LoadAnswer {
        self.read(async |connection| load_chunk(connection, chunk).await)
    }

    /// Closes the connection, reporting a failure to close.
    pub fn close(mut self) -> Result<(), DbError> {
        match self.connection.take() {
            Some(connection) => Ok(self.runtime.block_on(connection.close())?),
            None => Ok(()),
        }
    }

    /// Runs `query`, then again through the WAL when the world was read without it and a
    /// `-wal` appeared meanwhile (module doc).
    fn read<T>(
        &mut self,
        query: impl AsyncFn(&mut SqliteConnection) -> Result<T, DbError>,
    ) -> Result<T, DbError> {
        let Self {
            runtime,
            path,
            connection,
            immutable,
        } = self;
        runtime.block_on(async {
            let value = query(connection.as_mut().ok_or(DbError::Closed)?).await?;
            if !*immutable || !wal_of(path).exists() {
                return Ok(value);
            }
            reconnect(path, connection, immutable).await?;
            query(connection.as_mut().ok_or(DbError::Closed)?).await
        })
    }

    /// Before an action that must not run twice (a backup): connects through the WAL if one
    /// appeared since the probe connected without it.
    fn refresh(&mut self) -> Result<(), DbError> {
        let Self {
            runtime,
            path,
            connection,
            immutable,
        } = self;
        if !*immutable || !wal_of(path).exists() {
            return Ok(());
        }
        runtime.block_on(reconnect(path, connection, immutable))
    }

    /// Whether the world gained a `-wal` while it was read without one: another process
    /// opened it, so what was read may be stale.
    fn opened_meanwhile(&self) -> bool {
        self.immutable && wal_of(&self.path).exists()
    }
}

impl Drop for WorldProbe {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take()
            && let Err(e) = self.runtime.block_on(connection.close())
        {
            tracing::debug!(error = %e, "world probe: closing its connection failed");
        }
    }
}

/// Sets `key` to `value` in the `world_meta` of the closed world database at `path`, before
/// it is opened (no migration: `world_meta` exists since the first one), in one
/// `BEGIN IMMEDIATE` transaction with `synchronous = FULL`. ADR 0037's removal marker only:
/// written right after the world's backup, so an open that fails later (a migration, a full
/// disk) resumes the removal next time instead of backing the world up again. Blocking, never
/// in a system; never creates the file; another writer holding the lock past the busy
/// timeout is an error.
pub fn set_meta_before_open(path: &Path, key: MetaKey, value: &str) -> Result<(), DbError> {
    if !path.is_file() {
        return Err(DbError::Sql(sqlx::Error::Configuration(
            "set_meta_before_open: the world database does not exist".into(),
        )));
    }
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(DbError::Sql(sqlx::Error::Configuration(
            "set_meta_before_open is blocking: call it outside an async runtime".into(),
        )));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| DbError::Sql(sqlx::Error::Io(e)))?;
    runtime.block_on(async {
        let options = common_options(path, &DbSettings::default())
            .synchronous(sqlx::sqlite::SqliteSynchronous::Full);
        let mut connection = SqliteConnection::connect_with(&options).await?;
        let written = async {
            let mut tx = connection.begin_with("BEGIN IMMEDIATE").await?;
            sqlx::query(
                "INSERT INTO world_meta (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )
            .bind(key.as_str())
            .bind(value)
            .execute(&mut *tx)
            .await?;
            tx.commit().await
        }
        .await;
        let closed = connection.close().await;
        written?;
        closed?;
        Ok(())
    })
}

/// The highest migration this build knows: the schema it reads and writes.
#[must_use]
pub fn latest_schema_version() -> i64 {
    MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .max()
        .unwrap_or(0)
}

/// One read-only connection, `immutable` for a world without a `-wal`.
async fn connect(path: &Path, immutable: bool) -> Result<SqliteConnection, DbError> {
    let settings = DbSettings {
        busy_timeout: PROBE_BUSY_TIMEOUT,
        ..DbSettings::default()
    };
    let options = reader_options(path, &settings).immutable(immutable);
    Ok(SqliteConnection::connect_with(&options).await?)
}

/// Replaces an immutable connection with one that reads through the WAL.
async fn reconnect(
    path: &Path,
    connection: &mut Option<SqliteConnection>,
    immutable: &mut bool,
) -> Result<(), DbError> {
    if let Some(old) = connection.take()
        && let Err(e) = old.close().await
    {
        tracing::debug!(error = %e, "world probe: closing its immutable connection failed");
    }
    *connection = Some(connect(path, false).await?);
    *immutable = false;
    Ok(())
}

/// The `-wal` file of the database at `path`.
fn wal_of(path: &Path) -> PathBuf {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    PathBuf::from(wal)
}

#[cfg(test)]
mod tests;
