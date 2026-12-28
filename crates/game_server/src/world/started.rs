//! Whether a world was started before ([`STARTED_FILE`]), so that a world whose database is gone
//! is refused instead of opening empty.
//!
//! `world.sqlite` is made by a world's first start, not with its `world.ron`: a folder without
//! it is a world never started, or a world that lost everything it held (an antivirus moved the
//! file away, a copy stopped half way), and SQLite would make a new, empty file for both. The
//! mark is a file of its own because `world.ron` is written once, at creation (ADR 0020), and
//! because the database is what may be missing. It is written once, by the first start that
//! opened the database, after a WAL checkpoint: the database file is then whole on the disk, so
//! no power cut leaves the mark beside an empty database. A world started by an older build gets
//! it at its next start. Until then a `-wal` or `-shm` file left without its database says the
//! same: SQLite makes them only once the database file has a page.
//!
//! A creation interrupted before the mark leaves none of these, and the next start goes on with
//! it. Start-up and the world list only: blocking file I/O (INV-09).

use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use bevy::log::warn;
use game_persistence::{DbClient, HOW_TO_RESTORE, Request};

use super::DATABASE_FILE;
use super::folder::{WorldFolderError, io_error, sync_dir};

#[cfg(test)]
mod tests;

/// In a world's folder once its database was made. Only its presence is read.
pub const STARTED_FILE: &str = "world.started";

/// What it says to a person who opens it.
const STARTED_TEXT: &str = "This world was started: its world.sqlite holds what was built and its \
                            players. While this file is here, the game refuses to open the world \
                            without world.sqlite instead of starting it again empty.\n";

/// The database of a world started before is missing or empty: opening the world would make a
/// new one, without anything that was built and without its players.
#[derive(Debug, thiserror::Error)]
#[error(
    "{} is missing or empty, but this world was started before: what was built in it and its \
     players were in that file. Put that same file back if you can (an antivirus may have moved \
     it to its quarantine), leaving the files beside it where they are. The world's `backups` \
     folder may hold an older copy: {HOW_TO_RESTORE}. To start the world again from its seed, \
     without what it held, delete {} in its folder",
    .path.display(),
    .traces.join(" and ")
)]
pub struct LostDatabase {
    pub path: PathBuf,
    /// The files beside it that say the world was started.
    pub traces: Vec<String>,
}

/// Refuses the world in folder `dir` when it was started before and its database is gone.
/// Looks at the files only: a connection would make the database, and delete its `-wal`.
pub(super) fn refuse_lost_database(dir: &Path) -> Result<(), LostDatabase> {
    let path = dir.join(DATABASE_FILE);
    let gone = match fs::metadata(&path) {
        Ok(file) => file.len() == 0,
        Err(e) => e.kind() == ErrorKind::NotFound,
    };
    if !gone {
        return Ok(());
    }
    let traces: Vec<String> = [
        STARTED_FILE.to_owned(),
        format!("{DATABASE_FILE}-wal"),
        format!("{DATABASE_FILE}-shm"),
    ]
    .into_iter()
    .filter(|name| dir.join(name).exists())
    .collect();
    if traces.is_empty() {
        Ok(())
    } else {
        Err(LostDatabase { path, traces })
    }
}

/// Marks the world in folder `dir`, whose database `client` just opened, as started; nothing to
/// do once marked. A failure is logged and tried again at the next start: the world is whole, it
/// only is not protected yet.
pub(super) fn mark_started(dir: &Path, client: &mut DbClient) {
    let path = dir.join(STARTED_FILE);
    if path.exists() {
        return;
    }
    // The checkpoint first: the mark never reaches the disk before the database.
    let marked = client
        .call_blocking(Request::Flush)
        .map_err(|e| e.to_string())
        .and_then(|_| write_mark(dir, &path).map_err(|e| e.to_string()));
    if let Err(error) = marked {
        warn!(
            %error,
            "the world could not be marked as started: if its database went missing, it would \
             start again empty"
        );
    }
}

pub(super) fn write_mark(dir: &Path, path: &Path) -> Result<(), WorldFolderError> {
    File::create(path)
        .and_then(|mut file| {
            file.write_all(STARTED_TEXT.as_bytes())?;
            file.sync_all()
        })
        .map_err(io_error("writing", path))?;
    sync_dir(dir)
}
