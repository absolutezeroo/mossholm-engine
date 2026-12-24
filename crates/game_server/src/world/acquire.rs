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

mod restore;
mod saved_blocks;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use game_persistence::{
    ChunkKey, ChunkLoads, DbError, LoadAnswer, SkyAnswer, SkyRow, StoredChunk, StoredTimed,
};
use game_protocol::WorldToClient;
use game_voxel::{ChunkPos, ChunkRevision, ChunkStorage, LocalPos, SupportScan};
use game_worldgen::Generated;

use super::generation::{GenerationError, generate};
use super::sky::SkyFacts;
use super::{ChunkGenerator, EditRecord};
use crate::edit::TimedArrival;

use restore::compacted;
pub(crate) use restore::{Replayed, replay, restore};
pub use restore::{RestoreError, UnreadableChunk};
pub use saved_blocks::SavedBlocks;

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

/// A chunk as the world holds it: its blocks, its second layer when it has mixed cells, and its
/// fluid layer when a cell holds a fluid (ADR 0047).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ChunkCells {
    pub blocks: ChunkStorage,
    pub parts: Option<ChunkStorage>,
    pub fluids: Option<ChunkStorage>,
}

/// Blocks alone.
impl From<ChunkStorage> for ChunkCells {
    fn from(blocks: ChunkStorage) -> Self {
        Self {
            blocks,
            parts: None,
            fluids: None,
        }
    }
}

/// A generated chunk (it has no mixed cell).
impl From<Generated> for ChunkCells {
    fn from(Generated { blocks, fluids }: Generated) -> Self {
        Self {
            blocks,
            parts: None,
            fluids,
        }
    }
}

impl ChunkCells {
    /// Writes what `edits`, all of this chunk, say of its cells.
    fn write(&mut self, edits: &[EditRecord]) {
        for edit in edits {
            let (_, local) = edit.pos.split();
            self.blocks.set(local, edit.block);
            // No layer is made: they give a cell no second block, nor a fluid it did not have.
            for (layer, value) in [
                (&mut self.parts, edit.second),
                (&mut self.fluids, edit.fluid),
            ] {
                if let Some(layer) = layer {
                    layer.set(local, value);
                }
            }
        }
        self.blocks.compact();
        self.parts = self.parts.take().and_then(compacted);
        self.fluids = self.fluids.take().and_then(compacted);
    }

    /// Loads the chunk into `world`, with the layers it has.
    pub(crate) fn insert_into(self, world: &mut game_sim::VoxelWorld, pos: ChunkPos) {
        match self.parts {
            Some(parts) => world.insert_chunk_with_parts(pos, self.blocks, parts),
            None => world.insert_chunk(pos, self.blocks),
        };
        if let Some(fluids) = self.fluids {
            world.insert_fluid_layer(pos, fluids);
        }
    }
}

/// What an acquire task gives back.
pub(crate) enum Acquired {
    /// Fresh terrain, revision 0.
    Generated {
        chunk: ChunkCells,
        message: WorldToClient,
        /// The support checks it owes across its borders (ADR 0038).
        supports: SupportScan,
        /// The cells it owes a change back (ADR 0041, [`SavedBlocks::owed_reverts`]).
        reverts: Vec<LocalPos>,
        /// The cells that answer its coming (ADR 0058, [`SavedBlocks::answers`]).
        answers: Vec<LocalPos>,
        /// Its cells that change as time passes (ADR 0053): all begin.
        timed: TimedArrival,
        /// What it tells the sky (ADR 0042 step L5).
        sky: SkyFacts,
    },
    /// Read from the database: its `ChunkData` carries the saved revision, or a later one when time
    /// changed its cells meanwhile.
    Loaded {
        chunk: ChunkCells,
        message: WorldToClient,
        /// The journal rows replayed after its checkpoint.
        journal_rows: usize,
        /// The support checks it owes: its interior cells already unsupported and its
        /// borders (ADR 0038).
        supports: SupportScan,
        /// The fluid cells it owes a turn (ADR 0047, [`SavedBlocks::owed_flow`]).
        flow: Vec<LocalPos>,
        /// The cells it owes a change back (ADR 0041, [`SavedBlocks::owed_reverts`]).
        reverts: Vec<LocalPos>,
        /// The cells that answer its coming (ADR 0058, [`SavedBlocks::answers`]).
        answers: Vec<LocalPos>,
        /// Its cells that change as time passes (ADR 0053), and what it did of them before it came.
        timed: TimedArrival,
        /// Its cells that may wait to be taken by those around them (ADR 0060,
        /// [`SavedBlocks::bare`]).
        bare: Vec<LocalPos>,
        /// What it tells the sky (ADR 0042 step L5).
        sky: SkyFacts,
    },
    /// The generator panicked or the chunk could not be encoded (bugs): never loaded.
    Failed(GenerationError),
    /// Unreadable in the database: never loaded this run.
    Quarantined(UnreadableChunk),
    /// Not answered: tried again after `chunk_load_retry_ticks`.
    Retry(DbError),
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
    saved: SavedBlocks,
) -> Acquire {
    let started = Instant::now();
    let lookup = match (&loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => Some(loads.load(key).await),
        // No database, or a chunk outside the world (never saved, never generated anyway).
        _ => None,
    };
    // Answered lookups only (found or not): a failure is counted as a failed load.
    let lookup_wait = matches!(lookup, Some(Ok(_))).then(|| started.elapsed());
    let sky = match (loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => Some(loads.load_sky(key).await),
        _ => None,
    };
    let outcome = finish(pos, decide(lookup), &generator, &saved, sky_rows(pos, sky));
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
    saved: &SavedBlocks,
) -> Acquired {
    let (lookup, sky) = match (loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => (
            Some(loads.load_blocking(key)),
            Some(loads.load_sky_blocking(key)),
        ),
        _ => (None, None),
    };
    finish(pos, decide(lookup), generator, saved, sky_rows(pos, sky))
}

/// Whether an unreadable sky row was logged at `warn` this run (later ones at `debug`: one
/// damaged row would otherwise warn at every acquire of its column).
static WARNED_SKY_ROWS: AtomicBool = AtomicBool::new(false);

/// The stored sky rows of `pos`'s column from a sky load's answer: none without a database;
/// an unreadable row is not worth a quarantine (it only darkens or lights the sky): the
/// column's rows are ignored, with one `warn` a run; any other error is transient (acquire
/// again).
fn sky_rows(pos: ChunkPos, answer: Option<SkyAnswer>) -> Result<Vec<(ChunkPos, SkyRow)>, DbError> {
    match answer {
        None => Ok(Vec::new()),
        Some(Ok(rows)) => Ok(rows
            .into_iter()
            .map(|(key, row)| (key.pos(), row))
            .collect()),
        Some(Err(error @ DbError::Corrupt { .. })) => {
            if WARNED_SKY_ROWS.swap(true, Ordering::Relaxed) {
                bevy::log::debug!(?pos, %error, "stored sky rows unreadable");
            } else {
                bevy::log::warn!(
                    ?pos,
                    %error,
                    "stored sky rows unreadable: the generator's sky is used for their columns \
                     (later ones logged at debug)"
                );
            }
            Ok(Vec::new())
        }
        Some(Err(error)) => Err(error),
    }
}

/// Whether an unreadable row of a cell that changes with time was logged at `warn` this run.
static WARNED_TIMED_ROWS: AtomicBool = AtomicBool::new(false);

/// Says that some of what was kept of the cells of `pos` cannot be read: it is not worth a
/// quarantine (each begins the stage it is in again), so one `warn` a run, as for the sky.
fn tell_unreadable_cells(pos: ChunkPos, kept: &StoredTimed) {
    let rows = kept.unreadable;
    if rows == 0 {
        return;
    }
    if WARNED_TIMED_ROWS.swap(true, Ordering::Relaxed) {
        bevy::log::debug!(?pos, rows, "stored timed cells unreadable");
    } else {
        bevy::log::warn!(
            ?pos,
            rows,
            "stored timed cells unreadable: those blocks begin the stage they are in again (later \
             ones logged at debug)"
        );
    }
}

fn finish(
    pos: ChunkPos,
    next: Next,
    generator: &ChunkGenerator,
    saved: &SavedBlocks,
    sky: Result<Vec<(ChunkPos, SkyRow)>, DbError>,
) -> Acquired {
    let rows = match (&next, sky) {
        // A load that failed is retried (or quarantined) whatever the sky's answer.
        (Next::Quarantine(_) | Next::Retry(_), _) => Vec::new(),
        (_, Ok(rows)) => rows,
        (_, Err(error)) => return Acquired::Retry(error),
    };
    match next {
        Next::Generate => match generate(generator, pos) {
            Ok((mut chunk, mut message)) => {
                let begun = saved.age(pos, &mut chunk, &mut message, &StoredTimed::default());
                let (mut timed, was) = match begun {
                    Ok(begun) => begun,
                    Err(error) => return Acquired::Failed(error.into()),
                };
                // It may have come before, and left without its first save: the world database may
                // still say when.
                timed.was_away = !timed.rows.is_empty();
                let supports = saved.scan(&chunk, true);
                let reverts = saved.owed_reverts(&chunk);
                let answers = saved.answers(&chunk);
                let sky = saved.sky(&chunk, was, pos, generator, rows);
                Acquired::Generated {
                    chunk,
                    message,
                    supports,
                    reverts,
                    answers,
                    timed,
                    sky,
                }
            }
            Err(error) => Acquired::Failed(error),
        },
        Next::Decode(mut stored) => {
            let journal_rows = stored.edits.len();
            let kept = std::mem::take(&mut stored.timed);
            tell_unreadable_cells(pos, &kept);
            match restore(pos, stored, saved) {
                Ok((mut chunk, mut message)) => {
                    let (timed, was) = match saved.age(pos, &mut chunk, &mut message, &kept) {
                        Ok(aged) => aged,
                        Err(error) => {
                            let error = RestoreError::Encode(error);
                            return Acquired::Quarantined(UnreadableChunk::Restore(error));
                        }
                    };
                    let edited = matches!(
                        &message,
                        WorldToClient::ChunkData { revision, .. }
                            if *revision != ChunkRevision::default()
                    );
                    let supports = saved.owed_checks(&chunk, edited);
                    let bare = saved.bare(&chunk, edited);
                    let flow = saved.owed_flow(pos, &chunk);
                    let reverts = saved.owed_reverts(&chunk);
                    let answers = saved.answers(&chunk);
                    let sky = saved.sky(&chunk, was, pos, generator, rows);
                    Acquired::Loaded {
                        chunk,
                        message,
                        journal_rows,
                        supports,
                        flow,
                        reverts,
                        answers,
                        timed,
                        bare,
                        sky,
                    }
                }
                Err(error) => Acquired::Quarantined(UnreadableChunk::Restore(error)),
            }
        }
        Next::Quarantine(error) => Acquired::Quarantined(UnreadableChunk::Row(error)),
        Next::Retry(error) => Acquired::Retry(error),
    }
}

#[cfg(test)]
mod tests;
