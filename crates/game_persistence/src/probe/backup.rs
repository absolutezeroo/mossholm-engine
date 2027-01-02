//! A world's verified backup (ADR 0037): `VACUUM INTO` on the probe's read-only connection
//! (pure SQL: the online backup API would need `unsafe` FFI, and a file copy of a live WAL
//! database may be corrupt), into `<backups>/<name>.tmp/`, with the caller's files beside it,
//! checked by reading the copy back (`quick_check`, the row count of every table, the schema
//! version), then renamed without `.tmp`. **A backup folder without `.tmp` is always complete and
//! verified**; a stale `.tmp` folder (a crash mid-backup) is deleted by [`remove_stale_backups`].
//! Any failure removes the `.tmp` folder and writes nothing to the world.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::Connection as _;
use sqlx::sqlite::SqliteConnection;

use super::{WorldProbe, connect};
use crate::{DbError, failpoints};

/// The database's file name inside a backup folder.
pub const BACKUP_DATABASE: &str = "world.sqlite";

/// The suffix of a backup folder still being written.
pub const TMP_SUFFIX: &str = ".tmp";

/// Attempts of a rename or removal Windows refuses for a moment (an antivirus or an indexer
/// holding a file), each waiting [`RETRY_STEP`] longer than the last: SQLite's own policy.
const RETRIES: u32 = 10;
const RETRY_STEP: Duration = Duration::from_millis(25);

/// One table and the statement counting its rows (SQL is never formatted at run time).
macro_rules! counted {
    ($($table:literal),+ $(,)?) => {
        [$(($table, concat!("SELECT count(*) FROM ", $table))),+]
    };
}

/// Every table a backup is compared on: all those of the newest schema but the migrations' own
/// list, whose highest version is compared instead. A migration that adds a table adds it here
/// (a test holds this list against the schema).
const COUNTED_TABLES: [(&str, &str); 44] = counted![
    "block_fluid",
    "block_names",
    "block_work",
    "cell_data",
    "chunk",
    "chunk_edits",
    "chunk_sky",
    "column_surface",
    "creature",
    "creature_gauge",
    "creature_lack",
    "creature_land",
    "creature_status",
    "creature_trait",
    "creature_trust",
    "id_blocks",
    "item",
    "item_events",
    "lying",
    "mod_data",
    "owed",
    "permission_audit",
    "player",
    "player_capability",
    "player_cooldown",
    "player_gauge",
    "player_identity",
    "player_inventory",
    "player_mode",
    "player_role",
    "player_state",
    "player_status",
    "player_way",
    "realm",
    "realm_bearer",
    "realm_land",
    "realm_member",
    "realm_meta",
    "realm_share",
    "sqlite_sequence",
    "timed_cell",
    "timed_chunk",
    "waiting",
    "world_meta",
];

/// What a database holds, compared between a world and its backup. Read in one transaction, so
/// from one snapshot.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BackupCounts {
    /// Rows of each table, by its name. A world of an older schema lacks some tables.
    pub rows: BTreeMap<&'static str, i64>,
    /// The highest migration applied (`_sqlx_migrations`).
    pub schema_version: i64,
}

/// A verified backup.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Backup {
    /// Its folder (renamed: complete and verified).
    pub folder: PathBuf,
    pub counts: BackupCounts,
}

/// Why a backup was not made. The world is untouched, and no `.tmp` folder is left (unless
/// removing it failed too, which is logged; the next [`remove_stale_backups`] takes it).
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("backup name {0:?}: letters, digits, '-' and '_' only")]
    BadName(String),
    #[error("{}: already exists", .0.display())]
    Exists(PathBuf),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{}: the path is not valid UTF-8, which SQLite needs", .0.display())]
    NotUtf8(PathBuf),
    #[error("backing up the world database: {0}")]
    Db(#[from] DbError),
    #[error("the world changed while it was backed up (opened by another process?)")]
    Changed,
    #[error("backup {}: {what}", path.display())]
    Unverified { path: PathBuf, what: String },
}

impl WorldProbe {
    /// Backs the world up into `<backups>/<name>/` (module doc): the database as
    /// [`BACKUP_DATABASE`], then the files `files` gives from the verified counts (a manifest,
    /// `world.ron`: plain file names, never [`BACKUP_DATABASE`]), each synced to disk, then the
    /// folder renamed. `name` is letters, digits, `-` and `_`; a folder of that name, finished
    /// or not, is refused (remove stale ones first).
    pub fn back_up(
        &mut self,
        backups: &Path,
        name: &str,
        files: impl FnOnce(&BackupCounts) -> Vec<(String, Vec<u8>)>,
    ) -> Result<Backup, BackupError> {
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(BackupError::BadName(name.to_owned()));
        }
        let folder = backups.join(name);
        let tmp = backups.join(format!("{name}{TMP_SUFFIX}"));
        for taken in [&folder, &tmp] {
            if taken.exists() {
                return Err(BackupError::Exists(taken.clone()));
            }
        }
        fs::create_dir_all(backups).map_err(io_at(backups))?;
        fs::create_dir(&tmp).map_err(io_at(&tmp))?;
        let written = self
            .write_backup(&tmp, files)
            // Its entries durable before the rename makes the folder count as complete.
            .and_then(|counts| sync_dir(&tmp).map(|()| counts));
        match written {
            // The rename made durable before anything is written to the world.
            Ok(counts) => {
                failpoints::point(failpoints::BACKUP_WRITTEN);
                match retry_refused(|| fs::rename(&tmp, &folder)) {
                    Ok(()) => {
                        failpoints::point(failpoints::BACKUP_RENAMED);
                        sync_dir(backups).map(|()| Backup { folder, counts })
                    }
                    Err(source) => Err(discard(
                        &tmp,
                        BackupError::Io {
                            path: tmp.clone(),
                            source,
                        },
                    )),
                }
            }
            Err(e) => Err(discard(&tmp, e)),
        }
    }

    /// Copies the database into `folder`, which has none, as [`BACKUP_DATABASE`]: verified and flushed to the disk as a backup's,
    /// its entry in the folder too. What a failure left there is the caller's to remove.
    pub fn copy_into(&mut self, folder: &Path) -> Result<BackupCounts, BackupError> {
        let counts = self.write_backup(folder, |_| Vec::new())?;
        sync_dir(folder)?;
        Ok(counts)
    }

    /// Writes and verifies the backup in `tmp`.
    fn write_backup(
        &mut self,
        tmp: &Path,
        files: impl FnOnce(&BackupCounts) -> Vec<(String, Vec<u8>)>,
    ) -> Result<BackupCounts, BackupError> {
        let database = tmp.join(BACKUP_DATABASE);
        let target = database
            .to_str()
            .ok_or_else(|| BackupError::NotUtf8(database.clone()))?
            .to_owned();
        self.refresh()?;
        let before = self.read(async |connection| counts(connection).await)?;
        self.read(async |connection| {
            // The path is bound, never formatted into the SQL (a folder may hold a quote).
            sqlx::query("VACUUM INTO ?1")
                .bind(target.as_str())
                .execute(&mut *connection)
                .await?;
            Ok(())
        })?;
        failpoints::point(failpoints::BACKUP_COPIED);
        let after = self.read(async |connection| counts(connection).await)?;
        if before != after || self.opened_meanwhile() {
            return Err(BackupError::Changed);
        }
        sync(&database)?;
        let copy = self.runtime.block_on(verify(&database))?;
        if copy != before {
            return Err(BackupError::Unverified {
                path: database,
                what: format!("holds {copy:?}, the world {before:?}"),
            });
        }
        for (file, bytes) in files(&before) {
            if file == BACKUP_DATABASE || Path::new(&file).file_name() != Some(file.as_ref()) {
                return Err(BackupError::Unverified {
                    path: tmp.to_owned(),
                    what: format!("{file:?} is no plain file name for a backup"),
                });
            }
            let path = tmp.join(&file);
            let mut out = File::create_new(&path).map_err(io_at(&path))?;
            out.write_all(&bytes).map_err(io_at(&path))?;
            out.sync_all().map_err(io_at(&path))?;
        }
        Ok(before)
    }
}

/// Deletes every stale backup folder in `backups` (a name ending in [`TMP_SUFFIX`], holding
/// files only: a crash mid-backup), returning them, except the `.tmp` folders of the backups
/// named in `keep` (a removal under way names its backup: if a crash left it unrenamed, it is
/// the only one there is). A `.tmp` folder holding a folder is not one of ours: left alone. No
/// `backups` folder: nothing to do.
pub fn remove_stale_backups(backups: &Path, keep: &[&str]) -> Result<Vec<PathBuf>, BackupError> {
    let entries = match fs::read_dir(backups) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(io_at(backups)(source)),
    };
    let mut removed = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_at(backups))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kept = name
            .strip_suffix(TMP_SUFFIX)
            .is_some_and(|base| keep.contains(&base));
        let stale = name.ends_with(TMP_SUFFIX)
            && !kept
            && entry.file_type().map_err(io_at(&path))?.is_dir();
        if !stale || !holds_files_only(&path)? {
            continue;
        }
        retry_refused(|| fs::remove_dir_all(&path)).map_err(io_at(&path))?;
        removed.push(path);
    }
    removed.sort();
    Ok(removed)
}

/// The counts of the database behind `connection` (one transaction: one snapshot).
async fn counts(connection: &mut SqliteConnection) -> Result<BackupCounts, DbError> {
    let mut tx = connection.begin().await?;
    let present: BTreeSet<String> =
        sqlx::query_scalar::<_, String>("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    let mut rows = BTreeMap::new();
    for (table, count) in COUNTED_TABLES {
        if present.contains(table) {
            let counted = sqlx::query_scalar::<_, i64>(count)
                .fetch_one(&mut *tx)
                .await?;
            rows.insert(table, counted);
        }
    }
    let schema_version =
        sqlx::query_scalar::<_, i64>("SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations")
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok(BackupCounts {
        rows,
        schema_version,
    })
}

/// Reads the copy back on its own read-only connection: a rollback-journal file (so reading
/// it creates nothing beside it), `quick_check` ok, and its counts.
async fn verify(database: &Path) -> Result<BackupCounts, BackupError> {
    let unverified = |what: String| BackupError::Unverified {
        path: database.to_owned(),
        what,
    };
    let mut connection: SqliteConnection = connect(database, false).await?;
    let checked = async {
        let mode = sqlx::query_scalar::<_, String>("PRAGMA journal_mode")
            .fetch_one(&mut connection)
            .await
            .map_err(DbError::from)?;
        if mode != "delete" {
            return Err(unverified(format!(
                "journal mode {mode:?}, expected \"delete\""
            )));
        }
        let check = sqlx::query_scalar::<_, String>("PRAGMA quick_check")
            .fetch_all(&mut connection)
            .await
            .map_err(DbError::from)?;
        if check != ["ok"] {
            return Err(unverified(format!("quick_check: {}", check.join("; "))));
        }
        Ok(counts(&mut connection).await?)
    }
    .await;
    let closed = connection.close().await.map_err(DbError::from);
    let counts = checked?;
    closed?;
    Ok(counts)
}

/// Syncs a file `VACUUM INTO` wrote (SQLite syncs it only with the source's `synchronous` at
/// NORMAL or above: done here whatever it was).
fn sync(path: &Path) -> Result<(), BackupError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(io_at(path))
}

/// Makes a folder's entries (files created, a folder renamed) durable: on Unix a new
/// directory entry reaches the disk only when the directory is flushed, as SQLite does for its
/// journal. Windows has no such call (NTFS journals its metadata).
fn sync_dir(dir: &Path) -> Result<(), BackupError> {
    #[cfg(unix)]
    File::open(dir)
        .and_then(|folder| folder.sync_all())
        .map_err(io_at(dir))?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Whether `folder` holds plain files only.
fn holds_files_only(folder: &Path) -> Result<bool, BackupError> {
    for entry in fs::read_dir(folder).map_err(io_at(folder))? {
        let entry = entry.map_err(io_at(folder))?;
        if !entry.file_type().map_err(io_at(folder))?.is_file() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Removes a failed backup's `.tmp` folder and gives back the failure.
fn discard(tmp: &Path, error: BackupError) -> BackupError {
    if let Err(e) = retry_refused(|| fs::remove_dir_all(tmp)) {
        tracing::warn!(folder = %tmp.display(), error = %e,
            "could not remove a failed backup's folder: removed at the next open");
    }
    error
}

/// `op` on a file, tried again while it is refused for a reason a moment may clear (Windows: an
/// antivirus or an indexer holding the file), about a second in all. Blocking: never in a system.
/// Not for a missing or an existing file, nor an invalid path.
pub fn retry_refused<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempt = 1;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(e)
                if attempt < RETRIES
                    && !matches!(
                        e.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::AlreadyExists
                            | io::ErrorKind::InvalidInput
                    ) =>
            {
                std::thread::sleep(RETRY_STEP * attempt);
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn io_at(path: &Path) -> impl Fn(io::Error) -> BackupError + '_ {
    move |source| BackupError::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests;
