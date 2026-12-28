//! A world copied beside itself, under a free folder name: its `world.ron` as it is, its database by the verified copy of the
//! backups (a file copy of a database another program left open may be damaged), the mark that it was started, its picture, and
//! a name of its own. Not its backups, which are of the other world, nor a file the game does not know.
//!
//! **A copy is a world all at once**: `world.ron` is written last, and until then [`COPYING_FILE`] says what the folder is. One stopped
//! half way lists nowhere and opens nowhere; [`remove_stale_copies`] takes it away. The world copied is locked meanwhile,
//! and only read.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;

use bevy::log::{info, warn};
use game_persistence::{MetaKey, WorldProbe, failpoints, retry_refused};

use super::{
    MAX_DISPLAY_NAME_CHARS, MAX_SUFFIX, StoreError, WORLD_FILE, empty, folder_ids, io_error,
    shown_name, slug, world_folder,
};
use crate::world::folder::{self, WorldFolderError, sync_dir};
use crate::world::{DATABASE_FILE, STARTED_FILE, label, preview, started};

/// What the folder of a copy holds until it is a world.
pub const COPYING_FILE: &str = "world.copying";

/// Kill points (`game_persistence::failpoints`) of [`copy`], with those of the backup's database, of the name and of
/// `folder::write_atomic` between them: the folder claimed and marked; the copy whole, its marker gone.
pub(super) const COPY_MARKED: &str = "store.copy_marked";
pub(super) const COPY_DONE: &str = "store.copy_done";

/// The copy of a world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedWorld {
    pub id: String,
    pub name: String,
}

/// Copies the world `id` of `worlds_dir`. Refused for a world another process holds, one this build cannot read, one whose database is
/// lost, and one whose removal of content was interrupted (its database names a backup the copy would not have).
/// When it fails, what was made of the copy is removed.
pub fn copy(worlds_dir: &Path, id: &str) -> Result<CopiedWorld, StoreError> {
    let dir = world_folder(worlds_dir, id)?;
    let world_file = dir.join(WORLD_FILE);
    if !world_file.is_file() {
        return Err(StoreError::NotFound(id.to_owned()));
    }
    let _held = folder::lock(&dir, id)?;
    let meta = folder::read_meta(&dir).map_err(StoreError::Unreadable)?;
    let settings = fs::read_to_string(&world_file).map_err(io_error("reading", &world_file))?;
    started::refuse_lost_database(&dir)?;
    // `None`: a world never started.
    let mut database = WorldProbe::open(&dir.join(DATABASE_FILE))?;
    if let Some(database) = &mut database
        && database.meta(MetaKey::ContentRemoval)?.is_some()
    {
        return Err(StoreError::RemovalInterrupted);
    }
    let name = name_of_a_copy(&shown_name(&dir, &meta.name, id), &names(worlds_dir)?);
    let slug = slug(&name);
    for new_id in folder_ids(&slug) {
        let new_dir = worlds_dir.join(&new_id);
        // `create_dir` fails when the folder exists: claiming it is atomic.
        match fs::create_dir(&new_dir) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io_error("creating", &new_dir)(e)),
        }
        let source = Source {
            worlds_dir,
            id,
            dir: &dir,
            settings: &settings,
            database: database.as_mut(),
        };
        return match fill(source, &new_dir, &new_id, &name) {
            Ok(()) => Ok(CopiedWorld { id: new_id, name }),
            Err(error) => {
                if let Err(left) = discard(&new_dir, &new_id) {
                    warn!(folder = %new_dir.display(), error = %left,
                        "could not remove what a copy left: tried again when the worlds are read");
                }
                Err(error)
            }
        };
    }
    Err(StoreError::NoFreeId(slug))
}

/// The world copied, held.
struct Source<'a> {
    worlds_dir: &'a Path,
    id: &'a str,
    dir: &'a Path,
    settings: &'a str,
    database: Option<&'a mut WorldProbe>,
}

/// Makes the empty folder `dir`, just claimed, the copy of `source`.
fn fill(source: Source<'_>, dir: &Path, id: &str, name: &str) -> Result<(), StoreError> {
    let Source {
        worlds_dir,
        id: of,
        dir: from,
        settings,
        database,
    } = source;
    let _held = folder::lock(dir, id)?;
    let marker = dir.join(COPYING_FILE);
    File::create_new(&marker)
        .and_then(|file| file.sync_all())
        .map_err(io_error("creating", &marker))?;
    sync_dir(dir)?;
    failpoints::point(COPY_MARKED);
    if let Some(database) = database {
        database.copy_into(dir)?;
        if from.join(STARTED_FILE).exists() {
            started::write_mark(dir, &dir.join(STARTED_FILE))?;
        }
    }
    copy_picture((worlds_dir, of, from), dir);
    label::write(dir, name)?;
    // From here on it is a world.
    folder::write_atomic(dir, settings)?;
    // One left says nothing any more: `remove_stale_copies` takes it alone.
    if let Err(error) = retry_refused(|| fs::remove_file(&marker)) {
        warn!(%error, "could not remove the marker of a finished copy");
    }
    failpoints::point(COPY_DONE);
    Ok(())
}

/// A decoration: without it, the copy is whole.
fn copy_picture((worlds_dir, of, from): (&Path, &str, &Path), dir: &Path) {
    let Some(stamp) = preview::stamp(from) else {
        return;
    };
    let copied =
        preview::read_preview(worlds_dir, of, stamp).and_then(|bytes| preview::write(dir, &bytes));
    if let Err(error) = copied {
        warn!(%error, "a world is copied without its picture");
    }
}

/// Removes the folder of a copy that is no world, or no longer to be one. `world.ron` goes first: what is left if this is stopped
/// never opens; the marker goes last but the lock.
fn discard(dir: &Path, id: &str) -> Result<(), StoreError> {
    let held = folder::lock(dir, id)?;
    let world_file = dir.join(WORLD_FILE);
    match retry_refused(|| fs::remove_file(&world_file)) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            return Err(io_error("deleting", &world_file)(e));
        }
        _ => {}
    }
    empty(dir, COPYING_FILE, held)
}

/// Removes what copies stopped half way left in `worlds_dir`: the folders with [`COPYING_FILE`] and no `world.ron`, that no process
/// holds. Of a copy stopped once it was a world, the marker alone goes. A failure is logged: nothing depends on it.
pub fn remove_stale_copies(worlds_dir: &Path) {
    let Ok(entries) = fs::read_dir(worlds_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(dir) = world_folder(worlds_dir, &id) else {
            continue;
        };
        let marker = dir.join(COPYING_FILE);
        if !fs::symlink_metadata(&marker).is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        let removed = match folder::lock(&dir, &id) {
            // Being copied by another game.
            Err(WorldFolderError::Locked { .. }) => continue,
            Err(error) => Err(error.into()),
            Ok(_held) if dir.join(WORLD_FILE).exists() => {
                retry_refused(|| fs::remove_file(&marker)).map_err(io_error("deleting", &marker))
            }
            Ok(held) => empty(&dir, COPYING_FILE, held),
        };
        match removed {
            Ok(()) => info!(folder = %dir.display(), "removed what a stopped copy left"),
            Err(error) => warn!(%error, "could not remove what a stopped copy left"),
        }
    }
}

/// The names the worlds of `worlds_dir` show.
fn names(worlds_dir: &Path) -> Result<BTreeSet<String>, StoreError> {
    let entries = fs::read_dir(worlds_dir).map_err(io_error("listing", worlds_dir))?;
    let mut names = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(io_error("listing", worlds_dir))?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let dir = entry.path();
        if let Ok(meta) = folder::read_meta(&dir) {
            names.insert(shown_name(&dir, &meta.name, &id));
        }
    }
    Ok(names)
}

/// The name of a copy of the world `name`: "Home (2)", or the first number no other of `names` has. The copy of "Home (2)" is
/// "Home (3)". The words are cut for the number to fit.
pub(super) fn name_of_a_copy(name: &str, names: &BTreeSet<String>) -> String {
    let words = name
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
        .filter(|(words, number)| {
            !words.trim().is_empty()
                && number
                    .parse()
                    .is_ok_and(|number: u32| (2..=MAX_SUFFIX).contains(&number))
        })
        .map_or(name, |(words, _)| words);
    let numbered = |number: u32| {
        let suffix = format!(" ({number})");
        let room = MAX_DISPLAY_NAME_CHARS.saturating_sub(suffix.len());
        let words: String = words.chars().take(room).collect();
        format!("{}{suffix}", words.trim_end())
    };
    // Past the last number, two worlds of one name: allowed.
    (2..=MAX_SUFFIX)
        .map(numbered)
        .find(|name| !names.contains(name))
        .unwrap_or_else(|| numbered(MAX_SUFFIX))
}

#[cfg(test)]
mod tests;
