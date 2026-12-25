//! The world the server simulates and sends. Only the spawn area is made ready at startup
//! ([`ServerWorld::open`] in `spawn.rs`: loaded from the world database, else generated);
//! the rest is acquired on demand around the players, off the tick (`generation.rs`: loaded,
//! else generated), dropped from memory once no player has wanted it for a while and
//! everything about it is on disk (`unload.rs`), and streamed to each client around its
//! player (`crate::streaming`). Their bounds are the [`WorldLimits`] (`limits.rs`).
//!
//! The loaded world is two resources kept in step: [`VoxelWorld`](game_sim::VoxelWorld)
//! (the blocks, read by the simulation and the edit rules) and [`ChunkMessages`] (each chunk
//! as the `ChunkData` message sent to clients, at its latest revision). A chunk enters both
//! at once (startup or a finished generation task) and leaves both at once (unload).
//!
//! Before any of that, the world's folder is opened or created (`folder.rs`): its
//! `world.ron`, written once, gives the seed and the generator settings, and its `world.lock`
//! keeps a second process out (`store.rs` lists, creates and deletes world folders for the
//! menus, step M0-5). Then its database (`database.rs`, `world.sqlite`): the
//! world's block ids and content hash, its clock ([`WorldClock`], `clock.rs`), its writer thread
//! closed with the lock after the app.

mod acquire;
mod check;
mod clock;
mod database;
mod folder;
mod generation;
mod limits;
mod missing_content;
mod prefill;
mod save;
#[cfg(any(test, feature = "load_test"))]
mod scatter;
mod sky;
mod spawn;
mod spawn_repair;
mod stale;
mod started;
mod store;
mod unload;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use bevy::prelude::*;
use game_protocol::{ChunkPayload, EncodedChunk, PayloadTooLarge, WorldToClient};
use game_sim::Tick;
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, CompressError};

use crate::streaming::{ChunkStream, Interest};

pub(crate) use acquire::ChunkCells;
#[cfg(test)]
pub(crate) use acquire::ChunkOrigin;
pub use acquire::{RestoreError, SavedBlocks, UnreadableChunk};
pub use check::{MixedCell, PendingRemoval, WorldCheck, WorldCheckError, check_world};
pub use clock::{AdvanceWorldClock, WorldClock};
pub(crate) use database::log_database;
pub use database::{
    ContentChange, DATABASE_FILE, DatabaseReport, LoadedWorld, OpenedStore, WorldCloser,
    WorldDatabase, WorldDatabaseError, WorldLoads, WorldPlayerLoads, WorldRules,
    open_world_database,
};
pub(crate) use folder::utc_now;
pub use folder::{
    DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR, LOCK_FILE, MAX_WORLD_NAME_LEN, Mismatch, OpenedWorld,
    PackWorldgen, WORLD_FILE, WORLD_FORMAT_VERSION, WorldFolderError, WorldLock, WorldMeta,
    WorldPacks, WorldgenFragmentText, open_existing_world, open_world, packs_of_world,
    snapshot_hash, validate_world_name,
};
pub(crate) use generation::spawn_generation;
pub use generation::{
    ACQUIRE_UPDATE_BUCKETS, AUTO_GENERATION_THREADS, BlockBiomes, ChunkGeneration, ChunkGenerator,
    DEFAULT_GENERATION_MAX_TASKS, DEFAULT_GENERATION_RESULTS_PER_TICK,
    DEFAULT_GENERATION_TASKS_PER_TICK, DEFAULT_LOAD_RETRY_TICKS, GENERATION_THREAD_NAME,
    GenerationError, LOOKUP_WAIT_BOUNDS_MS, LOOKUP_WAIT_BUCKETS, MAX_GENERATION_MAX_TASKS,
    MAX_GENERATION_RESULTS_PER_TICK, MAX_GENERATION_TASKS_PER_TICK, MAX_GENERATION_THREADS,
    MAX_LOAD_RETRY_TICKS, WorldBlocks, auto_generation_threads, integrated_generation_threads,
};
pub use limits::WorldLimits;
pub use missing_content::{
    BACKUPS_DIR, ContentStatus, MissingContentError, RemovalPlan, RemovalReport, apply_removal,
    check_missing_content, content_status, open_world_store,
};
pub use prefill::{
    MAX_PREFILL_HALF_HEIGHT, MAX_PREFILL_RADIUS, Prefilled, cylinder, prefill_world,
};
/// The checkpoint scheduler's settings, for the join tests that drive the saves by hand.
#[cfg(test)]
pub(crate) use save::SaveSchedule;
#[cfg(test)]
pub(crate) use save::checkpoint_from;
pub(crate) use save::commit_chunk_saves;
pub use save::{
    ChunkSaves, DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINT_EDITS,
    DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_MAX_JOURNAL_ROWS, DEFAULT_MAX_UNLOAD_WAITS,
    DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS, EditRecord, MAX_CHECKPOINT_AGE_TICKS,
    MAX_CHECKPOINT_EDITS, MAX_CHECKPOINTS_PER_TICK, MAX_JOURNAL_ROWS_TOTAL, MAX_UNLOAD_WAITS,
    MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS, MIN_JOURNAL_ROWS, MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
};
#[cfg(any(test, feature = "load_test"))]
pub use scatter::{MAX_SCATTERED, scatter_players};
pub use sky::{ColumnTops, PredictedLayers, ServerSky, SkyFacts, predicted_layers};
pub use spawn::{
    DEFAULT_SPAWN_PREGEN_RADIUS, MAX_SPAWN_PREGEN_RADIUS, ServerWorld, SpawnAreaError, SpawnPoint,
    spawn_area, spawn_feet,
};
pub use spawn_repair::{DamagedSpawn, SpawnRepairError, damaged_spawn};
pub(crate) use spawn_repair::{repair_spawn, spawn_is_readable};
#[cfg(test)]
pub(crate) use stale::MAX_ENCODES_PER_TICK;
pub(crate) use stale::{ChunkBytes, CurrentBytes, StaleChunks};
pub use started::{LostDatabase, STARTED_FILE};
pub use store::{
    DELETING_FILE, MAX_DISPLAY_NAME_CHARS, NewWorld, StoreError, WorldEntry, WorldStatus, create,
    delete, display_name_or, folder_ids, list, slug, validate_display_name,
};
pub(crate) use unload::LoadedChunks;
pub use unload::{
    ChunkResidency, DEFAULT_MAX_MODIFIED_CHUNKS, DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
    DEFAULT_UNLOAD_DELAY_TICKS, MAX_MODIFIED_CHUNKS, MAX_UNLOAD_DELAY_TICKS, ModifiedCaps,
};

/// Every loaded chunk as its `ChunkData` message (at its latest revision), keyed by its
/// position, built once and cloned for each client (AGENTS.md: serialize each chunk once per
/// revision at most). A position without an entry is a chunk the server has not loaded. The
/// revision and the sky are always current; the bytes of a chunk changed since they were encoded
/// are not (`StaleChunks`): the server reads them through `CurrentBytes`.
#[derive(Resource, Clone, Debug, Default)]
pub struct ChunkMessages(pub BTreeMap<ChunkPos, WorldToClient>);

impl ChunkMessages {
    /// Bumps the revision of the cached chunk `pos`, its payload left as it is (the caller
    /// marks it stale before anything is sent, `edit::FrameEdits::mark_stale`); the new
    /// revision, or `None` if the server has no message for it.
    pub(crate) fn bump_revision(&mut self, pos: ChunkPos) -> Option<ChunkRevision> {
        let WorldToClient::ChunkData { revision, .. } = self.0.get_mut(&pos)? else {
            return None;
        };
        revision.0 = revision.0.wrapping_add(1);
        Some(*revision)
    }

    /// The revision of the cached chunk `pos`, if the server has it.
    pub fn revision(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        match self.0.get(&pos)? {
            WorldToClient::ChunkData { revision, .. } => Some(*revision),
            _ => None,
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<WorldLimits>()
        .init_resource::<StaleChunks>()
        .add_plugins((
            generation::plugin,
            unload::plugin,
            clock::plugin,
            database::plugin,
            save::plugin,
            sky::plugin,
        ));
}

/// The chunks the players want kept: the pinned ones (the spawn area) and those in the
/// retained cylinder (`Interest::retained`, the interest grown by the hysteresis) of some
/// stream. One rule for unloading (a loaded chunk it wants stays) and for generation (a task
/// for a chunk it wants goes on): a task is cancelled exactly when its result would be due
/// for unloading.
struct Retained<'a> {
    /// Each centred stream's centre and retained cylinder.
    cylinders: Vec<(ChunkPos, Interest)>,
    /// `ChunkResidency`'s pinned chunks.
    pinned: &'a BTreeSet<ChunkPos>,
}

impl<'a> Retained<'a> {
    /// The rule for `streams` and the `pinned` chunks.
    fn of<'s>(
        streams: impl IntoIterator<Item = &'s ChunkStream>,
        pinned: &'a BTreeSet<ChunkPos>,
    ) -> Self {
        let cylinders = streams
            .into_iter()
            .filter_map(|stream| {
                let chunks = stream.chunks();
                Some((chunks.centre()?, chunks.interest().retained()))
            })
            .collect();
        Self { cylinders, pinned }
    }

    /// Whether `pos` is wanted: pinned, or in some stream's retained cylinder.
    fn wants(&self, pos: ChunkPos) -> bool {
        self.pinned.contains(&pos)
            || self
                .cylinders
                .iter()
                .any(|&(centre, cylinder)| cylinder.contains(centre, pos))
    }
}

/// Keys kept sorted, walked by [`round_robin`]: a `BTreeMap`'s keys, a `BTreeSet`'s elements.
pub(crate) trait SortedKeys {
    type Key: Ord + Copy;

    /// How many keys there are.
    fn key_count(&self) -> usize;

    /// The keys in `range`, in order.
    fn keys_in(
        &self,
        range: (Bound<Self::Key>, Bound<Self::Key>),
    ) -> impl Iterator<Item = Self::Key> + '_;
}

impl<K: Ord + Copy, V> SortedKeys for BTreeMap<K, V> {
    type Key = K;

    fn key_count(&self) -> usize {
        self.len()
    }

    fn keys_in(&self, range: (Bound<K>, Bound<K>)) -> impl Iterator<Item = K> + '_ {
        self.range(range).map(|(&key, _)| key)
    }
}

impl<K: Ord + Copy> SortedKeys for BTreeSet<K> {
    type Key = K;

    fn key_count(&self) -> usize {
        self.len()
    }

    fn keys_in(&self, range: (Bound<K>, Bound<K>)) -> impl Iterator<Item = K> + '_ {
        self.range(range).copied()
    }
}

/// The keys of `keys` from the one after `cursor` to the last, then from the first: each key
/// once, even when `cursor` is not one of them. Successive calls that move the cursor to the
/// last key handled go round robin, so no key waits for good behind a per-tick cap.
pub(crate) fn round_robin<C: SortedKeys>(
    keys: &C,
    cursor: Option<C::Key>,
) -> impl Iterator<Item = C::Key> + '_ {
    let after = cursor.map_or(Bound::Unbounded, Bound::Excluded);
    keys.keys_in((after, Bound::Unbounded))
        .chain(keys.keys_in((Bound::Unbounded, Bound::Unbounded)))
        .take(keys.key_count())
}

/// Ticks from `then` to `now`. Wrapping: the tick counter wraps after years, and the
/// difference across the wrap is still right.
fn ticks_since(now: Tick, then: Tick) -> u32 {
    now.0.wrapping_sub(then.0)
}

/// A chunk that cannot become a `ChunkData` payload. Neither happens without a bug or an
/// allocation failure: `encode_compressed` never exceeds `MAX_CHUNK_PAYLOAD_LEN` (tested in
/// `game_voxel`), and zstd fails only when it cannot allocate.
#[derive(Debug, thiserror::Error)]
pub enum ChunkPayloadError {
    #[error(transparent)]
    TooLarge(#[from] PayloadTooLarge),
    #[error(transparent)]
    Compress(#[from] CompressError),
}

/// `chunk` at revision 0 as sent on the wire: a uniform chunk costs its block id, any other
/// its `encode_compressed()` bytes (protocol v8). `chunk` must be compacted (`generate_chunk`
/// output is), or a uniform chunk stored as a palette would be sent encoded.
pub fn chunk_data(pos: ChunkPos, chunk: &ChunkStorage) -> Result<WorldToClient, ChunkPayloadError> {
    let cells = ChunkCells::from(chunk.clone());
    chunk_data_at(pos, &cells, ChunkRevision(0))
}

/// [`chunk_data`] at revision `revision` (a chunk read back from the world database).
/// Every layer of `cells` compacted (a second one when it holds mixed cells, step M5; a fluid
/// one when a cell holds a fluid, ADR 0047).
pub(crate) fn chunk_data_at(
    pos: ChunkPos,
    cells: &ChunkCells,
    revision: ChunkRevision,
) -> Result<WorldToClient, ChunkPayloadError> {
    Ok(WorldToClient::ChunkData {
        pos,
        revision,
        payload: chunk_payload(&cells.blocks)?,
        parts: cells.parts.as_ref().map(chunk_payload).transpose()?,
        // Open until the server's sky integrates the chunk (`ServerSky::integrate`, ADR 0042
        // step L5): every chunk entering `ChunkMessages` goes through it.
        sky: game_protocol::SkyMask::Open,
        fluids: cells.fluids.as_ref().map(chunk_payload).transpose()?,
    })
}

/// A loaded chunk's layer beside its blocks as `ChunkData` carries it (its second parts, step
/// M4; its fluids, ADR 0047): `None` when it holds nothing but air.
pub(crate) fn layer_payload(
    layer: Option<&Arc<ChunkStorage>>,
) -> Result<Option<ChunkPayload>, ChunkPayloadError> {
    match layer {
        Some(layer) => {
            let mut layer = ChunkStorage::clone(layer);
            layer.compact();
            if matches!(layer, ChunkStorage::Uniform(BlockId::AIR)) {
                Ok(None)
            } else {
                chunk_payload(&layer).map(Some)
            }
        }
        None => Ok(None),
    }
}

/// `chunk` as a `ChunkData` payload: its block id if uniform, else its zstd-compressed
/// `encode()` bytes (ADR 0005, note of 2026-12-10). Compressed once per chunk revision at most:
/// the message is cached in `ChunkMessages` and shared by every client.
pub(crate) fn chunk_payload(chunk: &ChunkStorage) -> Result<ChunkPayload, ChunkPayloadError> {
    Ok(match chunk {
        ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
        other => ChunkPayload::Encoded(EncodedChunk::try_from(other.encode_compressed()?)?),
    })
}

/// [`chunk_payload`] of a chunk changed since it was generated or loaded: compacted first (ADR
/// 0005), on a copy. Edits never shrink a palette, so a block placed then broken in the air would
/// be sent and saved as an encoded chunk; compacted, it is air's id again, and equal chunks give
/// equal bytes whatever happened to them.
pub(crate) fn changed_chunk_payload(
    chunk: &ChunkStorage,
) -> Result<ChunkPayload, ChunkPayloadError> {
    let mut chunk = chunk.clone();
    chunk.compact();
    chunk_payload(&chunk)
}

#[cfg(test)]
mod tests;
