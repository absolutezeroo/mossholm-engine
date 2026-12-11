//! Acquire a chunk: load it from the world database, else generate it (step S4b-5c of
//! `reports/Chunk existence index.md`; ADR 0006 amendment of 2026-12-10 "chunk persistence
//! design"). The generation task became this: it runs on the server's generation pool, awaits
//! its own load answer there (never the tick), then decodes and replays the saved chunk, or
//! generates it when the database has never seen it.
//!
//! [`decide`] is the whole rule, pure: a chunk the database answered `None` for is generated;
//! a saved one is decoded; **a failed load is never generated over** (that would replace a
//! saved chunk with fresh terrain): a corrupt row is quarantined (the chunk is never loaded
//! this run), any other error is retried later.

use std::time::{Duration, Instant};

use game_persistence::{ChunkKey, ChunkLoads, DbError, LoadAnswer, StoredChunk};
use game_protocol::WorldToClient;
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::{ChunkGenerator, ChunkPayloadError, chunk_data};

/// What to do with a load's answer.
#[derive(Debug)]
pub(crate) enum Next {
    /// Never saved (or no database): generate it.
    Generate,
    /// Saved: decode its checkpoint and replay its journal.
    Decode(StoredChunk),
    /// Unreadable (a row this build cannot read, a broken journal): never loaded this run.
    Quarantine(DbError),
    /// Not answered (a busy lock, an I/O error, the database closing): try again later.
    Retry(DbError),
}

/// The rule. `None`: no world database (tests, a server without one).
pub(crate) fn decide(lookup: Option<LoadAnswer>) -> Next {
    match lookup {
        None | Some(Ok(None)) => Next::Generate,
        Some(Ok(Some(stored))) => Next::Decode(stored),
        Some(Err(error @ DbError::Corrupt { .. })) => Next::Quarantine(error),
        Some(Err(error)) => Next::Retry(error),
    }
}

/// What an acquire task gives back.
pub(crate) enum Acquired {
    /// Fresh terrain, revision 0.
    Generated(ChunkStorage, WorldToClient),
    /// Read from the database: its `ChunkData` carries the saved revision; the journal rows
    /// replayed after its checkpoint.
    Loaded(ChunkStorage, WorldToClient, usize),
    /// The generator panicked or the chunk could not be encoded (bugs): never loaded.
    Failed(String),
    /// Unreadable in the database: never loaded this run.
    Quarantined(String),
    /// Not answered: tried again after `chunk_load_retry_ticks`.
    Retry(String),
}

/// An acquire's outcome and how long it took (logs and metrics only).
pub(crate) struct Acquire {
    pub outcome: Acquired,
    pub elapsed: Duration,
    /// From the task's start to the world database's answer (see
    /// `ChunkGeneration::lookup_waits`); `None` without a lookup (no database) or when it
    /// failed.
    pub lookup_wait: Option<Duration>,
}

/// The acquire task: load (if there is a database), then decode or generate.
pub(crate) async fn acquire(
    pos: ChunkPos,
    loads: Option<ChunkLoads>,
    generator: ChunkGenerator,
    block_count: usize,
) -> Acquire {
    let started = Instant::now();
    let lookup = match (loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => Some(loads.load(key).await),
        // No database, or a chunk outside the world (never saved, never generated anyway).
        _ => None,
    };
    // Answered lookups only (found or not): a failure is counted as a failed load.
    let lookup_wait = matches!(lookup, Some(Ok(_))).then(|| started.elapsed());
    let outcome = finish(pos, decide(lookup), &generator, block_count);
    Acquire {
        outcome,
        elapsed: started.elapsed(),
        lookup_wait,
    }
}

/// The blocking acquire of the start-up spawn area (before the app runs).
pub(crate) fn acquire_blocking(
    pos: ChunkPos,
    loads: Option<&ChunkLoads>,
    generator: &ChunkGenerator,
    block_count: usize,
) -> Acquired {
    let lookup = match (loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => Some(loads.load_blocking(key)),
        _ => None,
    };
    finish(pos, decide(lookup), generator, block_count)
}

fn finish(pos: ChunkPos, next: Next, generator: &ChunkGenerator, block_count: usize) -> Acquired {
    match next {
        Next::Generate => match super::generation::generate(generator, pos) {
            Ok((chunk, message)) => Acquired::Generated(chunk, message),
            Err(error) => Acquired::Failed(error.to_string()),
        },
        Next::Decode(stored) => {
            let rows = stored.edits.len();
            match restore(pos, stored, block_count) {
                Ok((chunk, message)) => Acquired::Loaded(chunk, message, rows),
                Err(error) => Acquired::Quarantined(error),
            }
        }
        Next::Quarantine(error) => Acquired::Quarantined(error.to_string()),
        Next::Retry(error) => Acquired::Retry(error.to_string()),
    }
}

/// The saved chunk: its checkpoint decoded (bounded, like a network chunk), its journal rows
/// replayed in order, compacted, and its `ChunkData` at the revision of the last row (or of
/// the checkpoint). Every block id must be one of the world's `block_count` ids (the file is
/// untrusted): checked here, off the tick (a direct chunk is 32,768 reads).
pub(crate) fn restore(
    pos: ChunkPos,
    stored: StoredChunk,
    block_count: usize,
) -> Result<(ChunkStorage, WorldToClient), String> {
    let mut chunk = stored
        .blob
        .decode()
        .map_err(|error| format!("undecodable checkpoint: {error}"))?;
    let mut revision = stored.revision;
    for edit in &stored.edits {
        chunk.set(edit.local, edit.block);
        revision = edit.revision;
    }
    chunk.compact();
    let known = |block: BlockId| usize::from(block.0) < block_count;
    let unknown = match chunk.palette() {
        Some(palette) => palette.iter().copied().find(|&b| !known(b)),
        None => LocalPos::all().map(|l| chunk.get(l)).find(|&b| !known(b)),
    };
    if let Some(block) = unknown {
        return Err(format!("block id {} is not one of the world's", block.0));
    }
    let message = chunk_data_at(pos, &chunk, revision)
        .map_err(|error| format!("the restored chunk does not encode: {error}"))?;
    Ok((chunk, message))
}

/// [`chunk_data`] at a given revision.
fn chunk_data_at(
    pos: ChunkPos,
    chunk: &ChunkStorage,
    at: ChunkRevision,
) -> Result<WorldToClient, ChunkPayloadError> {
    let mut message = chunk_data(pos, chunk)?;
    if let WorldToClient::ChunkData { revision, .. } = &mut message {
        *revision = at;
    }
    Ok(message)
}

#[cfg(test)]
mod tests;
