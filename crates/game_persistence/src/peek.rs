//! Reading one `world_meta` value of a world without opening it (step D5-5a2, ADR 0031): what
//! a world list shows (whether cheats were used). A [`WorldProbe`] opened, read once and
//! closed: blocking (never in a system, INV-09, nor inside an async runtime), read-only, never
//! creating the file, running no migration, leaving no file behind (see the probe's doc).

use std::path::Path;

use crate::{DbError, MetaKey, WorldProbe};

/// The value of `key` in the world database at `path`: `None` when the file does not exist
/// (a world never started) or has no such value. Any other failure (not a database, a
/// table missing, a lock held past the timeout, a call from inside an async runtime) is an
/// error for the caller to show or ignore; nothing is ever created or repaired.
pub fn peek_meta(path: &Path, key: MetaKey) -> Result<Option<String>, DbError> {
    let Some(mut probe) = WorldProbe::open(path)? else {
        return Ok(None);
    };
    let value = probe.meta(key);
    let closed = probe.close();
    let value = value?;
    closed?;
    Ok(value)
}

#[cfg(test)]
mod tests;
