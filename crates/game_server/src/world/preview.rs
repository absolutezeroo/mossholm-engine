//! The picture of a world, [`PREVIEW_FILE`] in its folder: what the world list shows of it. A
//! decoration: nothing of a world depends on it, and one that is not as expected is as if there
//! were none. Its bytes are judged by who shows them; here, only that they are those of a plain file
//! of a bounded size.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;
use std::time::SystemTime;

use super::folder::validate_world_name;

/// The picture's file, in the world's folder.
pub const PREVIEW_FILE: &str = "preview.png";
/// The most bytes it may have, checked before it is read.
pub const MAX_PREVIEW_BYTES: u64 = 1024 * 1024;

/// What tells a world's picture from the one it had before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewStamp {
    pub modified: Option<SystemTime>,
    pub bytes: u64,
}

/// Why a world's picture is not read.
#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error("{0}")]
    InvalidName(String),
    #[error("it is not a file")]
    NotAFile,
    #[error("{0} bytes, at most {MAX_PREVIEW_BYTES}")]
    TooLarge(u64),
    #[error("it changed since the worlds were listed")]
    Changed,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The stamp of the picture of the world in `dir`; `None` without one, or where it is no plain file (a link is
/// never followed). Nothing of it is read.
pub(super) fn stamp(dir: &Path) -> Option<PreviewStamp> {
    let meta = fs::symlink_metadata(dir.join(PREVIEW_FILE)).ok()?;
    meta.is_file().then(|| PreviewStamp {
        modified: meta.modified().ok(),
        bytes: meta.len(),
    })
}

/// The bytes of the picture of the world `id` of `worlds_dir`, if it is still the one of `listed`.
/// The world itself is neither opened nor locked.
///
/// # Errors
///
/// A name no world has, a picture that is not a plain file, is too large or is no longer the one listed,
/// and what the disk says.
pub fn read_preview(
    worlds_dir: &Path,
    id: &str,
    listed: PreviewStamp,
) -> Result<Vec<u8>, PreviewError> {
    validate_world_name(id).map_err(PreviewError::InvalidName)?;
    let dir = worlds_dir.join(id);
    let now = stamp(&dir).ok_or(PreviewError::NotAFile)?;
    if now.bytes > MAX_PREVIEW_BYTES {
        return Err(PreviewError::TooLarge(now.bytes));
    }
    if now != listed {
        return Err(PreviewError::Changed);
    }
    let mut bytes = Vec::new();
    // It may still grow under our hands.
    File::open(dir.join(PREVIEW_FILE))?
        .take(MAX_PREVIEW_BYTES + 1)
        .read_to_end(&mut bytes)?;
    let read = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if read > MAX_PREVIEW_BYTES {
        return Err(PreviewError::TooLarge(read));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
