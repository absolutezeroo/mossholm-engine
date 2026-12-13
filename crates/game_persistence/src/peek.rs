//! Reading one `world_meta` value of a world without opening it (step D5-5a2, ADR 0031): what
//! a world list shows (whether cheats were used). Outside the writer thread, on the caller's
//! thread (blocking: never in a system, INV-09, nor inside an async runtime), through one
//! read-only connection that never creates the file, runs no migration and writes nothing.
//! The world may be closed or open in another process (WAL readers never block its writer).
//!
//! A closed world (no `-wal` file) is read `immutable`: a read-only connection to a WAL
//! database creates its `-wal` and `-shm` files and cannot remove them, which would leave
//! files in a closed world's folder at every listing. A world closed cleanly has every
//! commit in its main file (the last connection to close checkpoints the WAL into it and
//! deletes it); one that crashed, or that is open, has a `-wal` and is read through it like
//! any reader. A world opened by another process between the check and the read is read
//! again through its WAL (its `-wal` appeared meanwhile).

use std::path::Path;
use std::time::Duration;

use sqlx::Connection as _;
use sqlx::sqlite::SqliteConnection;

use crate::database::reader_options;
use crate::{DbError, DbSettings, MetaKey};

/// How long a peek waits for a lock: a list never waits for a busy world.
const PEEK_BUSY_TIMEOUT: Duration = Duration::from_millis(200);

/// The value of `key` in the world database at `path`: `None` when the file does not exist
/// (a world never started) or has no such value. Any other failure (not a database, a
/// table missing, a lock held past the timeout, a call from inside an async runtime) is an
/// error for the caller to show or ignore; nothing is ever created or repaired.
pub fn peek_meta(path: &Path, key: MetaKey) -> Result<Option<String>, DbError> {
    if !path.is_file() {
        return Ok(None);
    }
    // `block_on` inside a runtime would panic (INV-03): refused instead.
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(DbError::Sql(sqlx::Error::Configuration(
            "peek_meta is blocking: call it outside an async runtime".into(),
        )));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| DbError::Sql(sqlx::Error::Io(e)))?;
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let wal = Path::new(&wal);
    runtime.block_on(async {
        if !wal.exists() {
            let value = read(path, key, true).await?;
            // Still closed: the main file held everything. Opened meanwhile: read again.
            if !wal.exists() {
                return Ok(value);
            }
        }
        read(path, key, false).await
    })
}

/// One read of `key` on its own connection, closed whatever the answer (its file handles go
/// before the caller moves on: a world's deletion follows a listing on Windows).
async fn read(path: &Path, key: MetaKey, immutable: bool) -> Result<Option<String>, DbError> {
    let settings = DbSettings {
        busy_timeout: PEEK_BUSY_TIMEOUT,
        ..DbSettings::default()
    };
    let options = reader_options(path, &settings).immutable(immutable);
    let mut connection = SqliteConnection::connect_with(&options).await?;
    let value = sqlx::query_scalar::<_, String>("SELECT value FROM world_meta WHERE key = ?1")
        .bind(key.as_str())
        .fetch_optional(&mut connection)
        .await;
    let shut = connection.close().await;
    let value = value?;
    shut?;
    Ok(value)
}

#[cfg(test)]
mod tests;
