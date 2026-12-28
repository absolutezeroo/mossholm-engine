//! The name a player gave a world after it was made: [`NAME_FILE`] in its folder. `world.ron`, written once (ADR 0020),
//! keeps the first one, shown where there is no other. A name is a label: a world is its folder, which never changes its own.
//! A file that holds no name a world may have is as if there were none.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::Path;

use game_persistence::{failpoints, retry_refused};

use super::folder::{WorldFolderError, io_error, sync_dir};
use super::store::validate_display_name;

/// The name's file, in the world's folder: the name alone.
pub const NAME_FILE: &str = "world.name";
/// Where it is written before it takes the place of the one before.
pub(super) const TEMP_FILE: &str = "world.name.tmp";
/// More bytes than any name takes.
const MAX_BYTES: u64 = 1024;
/// Kill point (`game_persistence::failpoints`): the new name whole in [`TEMP_FILE`].
pub(super) const NAME_WRITTEN: &str = "world.name_written";

/// The name given to the world in `dir`, if one was. A link is never followed.
pub(super) fn read(dir: &Path) -> Option<String> {
    let path = dir.join(NAME_FILE);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut text = String::new();
    // It may still grow under our hands.
    let mut file = File::open(&path).ok()?.take(MAX_BYTES);
    file.read_to_string(&mut text).ok()?;
    validate_display_name(&text).ok().map(str::to_owned)
}

/// Gives the world in `dir` the name `name`, valid already: written apart, flushed, then put in the place of the one
/// before, which stays whole if anything fails. Only while the world is locked.
pub(super) fn write(dir: &Path, name: &str) -> Result<(), WorldFolderError> {
    let temp = dir.join(TEMP_FILE);
    // What an interrupted write left; and never through a link.
    match fs::remove_file(&temp) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(io_error("removing", &temp)(error));
        }
        _ => {}
    }
    let written = write_whole(&temp, name).and_then(|()| {
        failpoints::point(NAME_WRITTEN);
        retry_refused(|| fs::rename(&temp, dir.join(NAME_FILE)))
    });
    if let Err(error) = written {
        // The first error is the one to tell.
        let _ = fs::remove_file(&temp);
        return Err(io_error("writing", &temp)(error));
    }
    sync_dir(dir)
}

fn write_whole(path: &Path, name: &str) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(name.as_bytes())?;
    file.sync_all()
}
