//! The world the server simulates and sends. Only the spawn area is made ready at startup
//! ([`ServerWorld::open`]: loaded from the world database, else generated); the rest is
//! acquired on demand around the players, off the tick (`generation.rs`: loaded, else
//! generated), dropped from memory once no player has wanted it for a while and everything
//! about it is on disk (`unload.rs`), and streamed to each client around its player
//! (`crate::streaming`).
//!
//! The loaded world is two resources kept in step: [`VoxelWorld`] (the blocks, read by the
//! simulation and the edit rules) and [`ChunkMessages`] (each chunk as the `ChunkData`
//! message sent to clients, at its latest revision). A chunk enters both at once (startup or
//! a finished generation task) and leaves both at once (unload).
//!
//! Before any of that, the world's folder is opened or created (`folder.rs`): its
//! `world.ron`, written once, gives the seed and the generator settings, and its `world.lock`
//! keeps a second process out. Then its database (`database.rs`, `world.sqlite`): the
//! world's block ids and content hash, its writer thread closed with the lock after the app.

mod acquire;
mod database;
mod folder;
mod generation;
mod prefill;
mod save;
mod unload;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use bevy::prelude::*;
use game_protocol::{ChunkPayload, EncodedChunk, PayloadTooLarge, WorldToClient};
use game_sim::VoxelWorld;
use game_voxel::CompressError;
use game_voxel::{BlockPos, ChunkPos, ChunkRevision, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};
use game_worldgen::WorldGenerator;

use crate::streaming::{ChunkStream, Interest};

pub(crate) use database::log_database;
pub use database::{
    ContentChange, DATABASE_FILE, DatabaseReport, LoadedWorld, OpenedStore, WorldCloser,
    WorldDatabase, WorldDatabaseError, WorldLoads, open_world_database,
};
pub use folder::{
    DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR, LOCK_FILE, MAX_WORLD_NAME_LEN, Mismatch, OpenedWorld,
    PackWorldgen, WORLD_FILE, WORLD_FORMAT_VERSION, WorldFolderError, WorldLock, WorldMeta,
    open_world, snapshot_hash, validate_world_name,
};
use game_persistence::ChunkLoads;
pub(crate) use generation::spawn_generation;
pub use generation::{
    ACQUIRE_UPDATE_BUCKETS, AUTO_GENERATION_THREADS, ChunkGeneration, ChunkGenerator,
    DEFAULT_GENERATION_MAX_TASKS, DEFAULT_GENERATION_RESULTS_PER_TICK,
    DEFAULT_GENERATION_TASKS_PER_TICK, DEFAULT_LOAD_RETRY_TICKS, GENERATION_THREAD_NAME,
    LOOKUP_WAIT_BOUNDS_MS, LOOKUP_WAIT_BUCKETS, MAX_GENERATION_MAX_TASKS,
    MAX_GENERATION_RESULTS_PER_TICK, MAX_GENERATION_TASKS_PER_TICK, MAX_GENERATION_THREADS,
    MAX_LOAD_RETRY_TICKS, auto_generation_threads,
};
pub use prefill::{Prefilled, cylinder, prefill_world};
pub use save::{
    ChunkSaves, DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINT_EDITS,
    DEFAULT_CHECKPOINTS_PER_TICK, DEFAULT_MAX_JOURNAL_ROWS, DEFAULT_MAX_UNLOAD_WAITS, EditRecord,
    MAX_CHECKPOINT_AGE_TICKS, MAX_CHECKPOINT_EDITS, MAX_CHECKPOINTS_PER_TICK,
    MAX_JOURNAL_ROWS_TOTAL, MAX_UNLOAD_WAITS, MIN_JOURNAL_ROWS,
};
pub use unload::{
    ChunkResidency, DEFAULT_MAX_MODIFIED_CHUNKS, DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
    DEFAULT_UNLOAD_DELAY_TICKS, MAX_MODIFIED_CHUNKS, MAX_UNLOAD_DELAY_TICKS, ModifiedCaps,
};

/// Block column players spawn on: the world origin.
// ponytail: a constant, computed again at every start (same seed and settings, same spot);
// `world.ron` (step C2 of `docs/specs/0020-configuration.md`) may record it once spawn
// points can be chosen.
const SPAWN_COLUMN: (i32, i32) = (0, 0);

/// Default radius, in chunks, of the area made ready at startup around the spawn chunk
/// ([`spawn_area`]): wide enough that the client can draw the 3 x 3 chunk columns around a
/// new player (each needs its 26 neighbours) without waiting for generation. Server setting
/// `spawn_pregen_radius`.
pub const DEFAULT_SPAWN_PREGEN_RADIUS: i32 = 3;
/// Code ceiling of `spawn_pregen_radius`: the spawn area is loaded or generated synchronously
/// at startup (201 columns of 17 layers at 8).
pub const MAX_SPAWN_PREGEN_RADIUS: i32 = 8;

/// Every loaded chunk as its `ChunkData` message (at its latest revision), keyed by its
/// position, built once and cloned for each client (AGENTS.md: serialize each chunk once per
/// revision). A position without an entry is a chunk the server has not loaded.
#[derive(Resource, Clone, Debug, Default)]
pub struct ChunkMessages(pub BTreeMap<ChunkPos, WorldToClient>);

impl ChunkMessages {
    /// The revision of the cached chunk `pos`, if the server has it.
    pub fn revision(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        match self.0.get(&pos)? {
            WorldToClient::ChunkData { revision, .. } => Some(*revision),
            _ => None,
        }
    }
}

/// Feet position of a newly spawned player.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpawnPoint(pub SubBlockPos);

/// The bounds of on-demand generation and unloading, from the server configuration
/// (`ServerConfig::world_limits`). Each value is clamped to `1..=` its code ceiling when read.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorldLimits {
    /// Generation tasks started per server tick (`generation_tasks_per_tick`).
    pub generation_tasks_per_tick: usize,
    /// Generation tasks running or finished and not integrated yet, at most
    /// (`generation_max_tasks`).
    pub generation_max_tasks: usize,
    /// Finished generation tasks integrated into the world per tick
    /// (`generation_results_per_tick`).
    pub generation_results_per_tick: usize,
    /// Threads of the server's generation pool; [`AUTO_GENERATION_THREADS`] (0) sizes it
    /// from the machine (`generation_threads`).
    pub generation_threads: usize,
    /// Ticks a chunk stays loaded once no player wants it, before it may unload (once
    /// everything about it is on disk, `unload.rs`) (`chunk_unload_delay_ticks`).
    pub unload_delay_ticks: u32,
    /// Modified chunks kept in memory at most; an edit that would modify one more is refused
    /// (`max_modified_chunks`).
    pub max_modified_chunks: usize,
    /// New chunks one connection may modify (`max_modified_chunks_per_client`).
    pub max_modified_chunks_per_client: usize,
    /// Ticks before a chunk whose load failed for a passing reason is tried again
    /// (`chunk_load_retry_ticks`).
    pub load_retry_ticks: u32,
    /// Journal rows after which a chunk's next edit carries a checkpoint
    /// (`chunk_checkpoint_edits`).
    pub checkpoint_edits: usize,
    /// Checkpoints the scheduler adds to a tick, beyond the ones edits make due
    /// (`chunk_checkpoints_per_tick`).
    pub checkpoints_per_tick: usize,
    /// Ticks a chunk's journal may grow, from its first row, before the scheduler gives it a
    /// checkpoint (`chunk_checkpoint_age_ticks`).
    pub checkpoint_age_ticks: u32,
    /// Journal rows of all the loaded chunks past which the longest journals get checkpoints
    /// first (`max_journal_rows`).
    pub max_journal_rows: usize,
    /// Explored chunks held past their unload delay for their first save, at most
    /// (`max_unload_waits`).
    pub max_unload_waits: usize,
}

impl Default for WorldLimits {
    fn default() -> Self {
        Self {
            generation_tasks_per_tick: DEFAULT_GENERATION_TASKS_PER_TICK,
            generation_max_tasks: DEFAULT_GENERATION_MAX_TASKS,
            generation_results_per_tick: DEFAULT_GENERATION_RESULTS_PER_TICK,
            generation_threads: AUTO_GENERATION_THREADS,
            unload_delay_ticks: DEFAULT_UNLOAD_DELAY_TICKS,
            max_modified_chunks: DEFAULT_MAX_MODIFIED_CHUNKS,
            max_modified_chunks_per_client: DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
            load_retry_ticks: DEFAULT_LOAD_RETRY_TICKS,
            checkpoint_edits: DEFAULT_CHECKPOINT_EDITS,
            checkpoints_per_tick: DEFAULT_CHECKPOINTS_PER_TICK,
            checkpoint_age_ticks: DEFAULT_CHECKPOINT_AGE_TICKS,
            max_journal_rows: DEFAULT_MAX_JOURNAL_ROWS,
            max_unload_waits: DEFAULT_MAX_UNLOAD_WAITS,
        }
    }
}

impl WorldLimits {
    fn tasks_per_tick(&self) -> usize {
        self.generation_tasks_per_tick
            .clamp(1, MAX_GENERATION_TASKS_PER_TICK)
    }

    fn max_tasks(&self) -> usize {
        self.generation_max_tasks.clamp(1, MAX_GENERATION_MAX_TASKS)
    }

    fn results_per_tick(&self) -> usize {
        self.generation_results_per_tick
            .clamp(1, MAX_GENERATION_RESULTS_PER_TICK)
    }

    /// The pool size: [`auto_generation_threads`] of this machine's cores when automatic,
    /// else the setting, at most [`MAX_GENERATION_THREADS`].
    fn generation_threads(&self) -> usize {
        match self.generation_threads {
            AUTO_GENERATION_THREADS => {
                auto_generation_threads(bevy::tasks::available_parallelism())
            }
            threads => threads.min(MAX_GENERATION_THREADS),
        }
    }

    fn unload_delay_ticks(&self) -> u32 {
        self.unload_delay_ticks.clamp(1, MAX_UNLOAD_DELAY_TICKS)
    }

    fn load_retry_ticks(&self) -> u32 {
        self.load_retry_ticks.clamp(1, MAX_LOAD_RETRY_TICKS)
    }

    pub(crate) fn checkpoint_edits(&self) -> usize {
        self.checkpoint_edits.clamp(1, MAX_CHECKPOINT_EDITS)
    }

    pub(crate) fn checkpoints_per_tick(&self) -> usize {
        self.checkpoints_per_tick.clamp(1, MAX_CHECKPOINTS_PER_TICK)
    }

    pub(crate) fn checkpoint_age_ticks(&self) -> u32 {
        self.checkpoint_age_ticks.clamp(1, MAX_CHECKPOINT_AGE_TICKS)
    }

    pub(crate) fn max_journal_rows(&self) -> usize {
        self.max_journal_rows
            .clamp(MIN_JOURNAL_ROWS, MAX_JOURNAL_ROWS_TOTAL)
    }

    pub(crate) fn max_unload_waits(&self) -> usize {
        self.max_unload_waits.clamp(1, MAX_UNLOAD_WAITS)
    }

    /// Both caps, clamped to `1..=MAX_MODIFIED_CHUNKS`, the quota at most the global cap.
    pub fn modified_caps(&self) -> ModifiedCaps {
        let global = self.max_modified_chunks.clamp(1, MAX_MODIFIED_CHUNKS);
        ModifiedCaps {
            global,
            per_client: self.max_modified_chunks_per_client.clamp(1, global),
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<WorldLimits>().add_plugins((
        generation::plugin,
        unload::plugin,
        database::plugin,
        save::plugin,
    ));
}

/// The world at startup: the generator, the spawn point and the spawn area, each chunk loaded
/// from the world database or, never saved, generated ([`ServerWorld::open`]).
pub struct ServerWorld {
    pub voxels: VoxelWorld,
    pub messages: ChunkMessages,
    pub spawn: SpawnPoint,
    pub generator: ChunkGenerator,
    /// The chunks made ready at startup, kept loaded for good (pinned) so that every new
    /// player spawns on terrain at once, like Minecraft's spawn chunks.
    pub spawn_area: BTreeSet<ChunkPos>,
    /// The spawn chunks read back from the world database, with their journal rows.
    pub on_disk: Vec<(ChunkPos, usize)>,
}

/// The spawn point: on top of the generated column [`SPAWN_COLUMN`], at the centre of the
/// block, standing on the surface.
pub fn spawn_feet(generator: &WorldGenerator) -> SubBlockPos {
    let (x, z) = SPAWN_COLUMN;
    // ponytail: the spawn point is the generated surface; a player build over the spawn
    // column is not taken into account yet.
    let surface = generator.column(x, z).height;
    let corner = SubBlockPos::from_block(BlockPos::new(x, surface + 1, z));
    let half = SUB_BLOCK_UNITS / 2;
    SubBlockPos::new(corner.x + half, corner.y, corner.z + half)
}

/// Why the spawn area could not be made. A saved spawn chunk that cannot be read stops the
/// start: generating it again would replace the players' work with fresh terrain.
#[derive(Debug, thiserror::Error)]
pub enum SpawnAreaError {
    #[error("spawn chunk {pos:?} could not be generated: {error}")]
    Generation { pos: ChunkPos, error: String },
    #[error("saved spawn chunk {pos:?} is unreadable ({error}): restore a backup of the world")]
    Unreadable { pos: ChunkPos, error: String },
    #[error("saved spawn chunk {pos:?} could not be loaded ({error}): try again")]
    Load { pos: ChunkPos, error: String },
}

impl ServerWorld {
    /// Puts the spawn point on top of the generated column [`SPAWN_COLUMN`], then generates
    /// the [`spawn_area`] of `pregen_radius` around its chunk, synchronously. The rest of the
    /// world is generated on demand. No world database: tests only. Never use it for an app
    /// that has a `WorldDatabase`: it would generate over the saved spawn chunks, and their
    /// next edit's checkpoint would replace what was saved (use [`ServerWorld::open`]).
    pub fn new(generator: WorldGenerator, pregen_radius: i32) -> Result<Self, SpawnAreaError> {
        Self::build(generator, pregen_radius, None, usize::from(u16::MAX) + 1)
    }

    /// [`ServerWorld::new`] for a world with a database (step S4b-5c): each chunk of the
    /// spawn area is loaded first (`load_blocking`, start-up only), at its saved revision, and
    /// generated only when it was never saved, by the acquire rule (`acquire.rs`). A chunk
    /// that cannot be read stops the start: never generated over. `block_count`: the ids of
    /// the world's registry (a saved chunk's ids are checked against it).
    pub fn open(
        generator: WorldGenerator,
        pregen_radius: i32,
        loads: &ChunkLoads,
        block_count: usize,
    ) -> Result<Self, SpawnAreaError> {
        Self::build(generator, pregen_radius, Some(loads), block_count)
    }

    fn build(
        generator: WorldGenerator,
        pregen_radius: i32,
        loads: Option<&ChunkLoads>,
        block_count: usize,
    ) -> Result<Self, SpawnAreaError> {
        let feet = spawn_feet(&generator);
        let generator = ChunkGenerator::new(Arc::new(generator));
        let mut voxels = VoxelWorld::default();
        let mut messages = BTreeMap::new();
        let mut on_disk = Vec::new();
        let area = spawn_area(feet.block().chunk(), pregen_radius);
        for &pos in &area {
            let (chunk, message) =
                match acquire::acquire_blocking(pos, loads, &generator, block_count) {
                    acquire::Acquired::Generated(chunk, message) => (chunk, message),
                    acquire::Acquired::Loaded(chunk, message, journal_rows) => {
                        on_disk.push((pos, journal_rows));
                        (chunk, message)
                    }
                    acquire::Acquired::Failed(error) => {
                        return Err(SpawnAreaError::Generation { pos, error });
                    }
                    acquire::Acquired::Quarantined(error) => {
                        return Err(SpawnAreaError::Unreadable { pos, error });
                    }
                    acquire::Acquired::Retry(error) => {
                        return Err(SpawnAreaError::Load { pos, error });
                    }
                };
            messages.insert(pos, message);
            voxels.insert_chunk(pos, chunk);
        }
        Ok(Self {
            voxels,
            messages: ChunkMessages(messages),
            spawn: SpawnPoint(feet),
            generator,
            spawn_area: area.into_iter().collect(),
            on_disk,
        })
    }

    pub fn insert_into(self, app: &mut App) {
        let mut saves = app.world_mut().get_resource_or_init::<ChunkSaves>();
        // The spawn chunks read back from the database: their next edit needs no checkpoint.
        for &(pos, journal_rows) in &self.on_disk {
            saves.mark_on_disk(pos, journal_rows);
        }
        // The others were generated: explored, each gets its first save from the checkpoint
        // scheduler (a spawn chunk is pinned, so this only guards against generator drift).
        for &pos in &self.spawn_area {
            saves.mark_explored(pos);
        }
        app.insert_resource(self.voxels)
            .insert_resource(self.messages)
            .insert_resource(self.spawn)
            .insert_resource(self.generator)
            .insert_resource(ChunkResidency::pinned(self.spawn_area));
    }
}

/// The chunks made ready at startup around the spawn chunk `centre`: those within `radius`
/// horizontally (`dx² + dz² <= radius²`) and vertically (`|dy| <= radius`), in the world,
/// in `ChunkPos` order. A negative radius is empty; one above [`MAX_SPAWN_PREGEN_RADIUS`]
/// counts as that ceiling.
pub fn spawn_area(centre: ChunkPos, radius: i32) -> Vec<ChunkPos> {
    let radius = radius.min(MAX_SPAWN_PREGEN_RADIUS);
    let mut area = Vec::new();
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            // At most 8² + 8²: no overflow.
            if dx * dx + dz * dz > radius * radius {
                continue;
            }
            for dy in -radius..=radius {
                let pos = ChunkPos::new(
                    centre.x.saturating_add(dx),
                    centre.y.saturating_add(dy),
                    centre.z.saturating_add(dz),
                );
                if pos.is_in_world() {
                    area.push(pos);
                }
            }
        }
    }
    area.sort_unstable();
    area
}

/// The chunks the players want kept: those in the retained cylinder (`Interest::retained`, the
/// interest grown by the hysteresis) of some stream. One rule for unloading (a loaded chunk in
/// it stays) and for generation (a task for a chunk in it goes on): a task is cancelled
/// exactly when its result would be due for unloading.
struct Retained(Vec<(ChunkPos, Interest)>);

impl Retained {
    /// Each centred stream's centre and retained cylinder.
    fn of<'a>(streams: impl IntoIterator<Item = &'a ChunkStream>) -> Self {
        Self(
            streams
                .into_iter()
                .filter_map(|stream| {
                    let chunks = stream.chunks();
                    Some((chunks.centre()?, chunks.interest().retained()))
                })
                .collect(),
        )
    }

    fn contains(&self, pos: ChunkPos) -> bool {
        self.0
            .iter()
            .any(|&(centre, cylinder)| cylinder.contains(centre, pos))
    }
}

/// The keys of `map` from the one after `cursor` to the last, then from the first: each key
/// once. Successive calls that move the cursor to the last key handled go round robin, so no
/// key waits for good behind a per-tick cap.
fn round_robin<V>(
    map: &BTreeMap<ChunkPos, V>,
    cursor: Option<ChunkPos>,
) -> impl Iterator<Item = ChunkPos> + '_ {
    let after = cursor.map_or(Bound::Unbounded, Bound::Excluded);
    map.range((after, Bound::Unbounded))
        .chain(map.iter())
        .map(|(&pos, _)| pos)
        .take(map.len())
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
    Ok(WorldToClient::ChunkData {
        pos,
        revision: ChunkRevision(0),
        payload: chunk_payload(chunk)?,
    })
}

/// `chunk` as a `ChunkData` payload: its block id if uniform, else its zstd-compressed
/// `encode()` bytes (ADR 0005, note of 2026-12-10). Compressed once per chunk revision: the
/// message is cached in `ChunkMessages` and shared by every client.
pub(crate) fn chunk_payload(chunk: &ChunkStorage) -> Result<ChunkPayload, ChunkPayloadError> {
    Ok(match chunk {
        ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
        other => ChunkPayload::Encoded(EncodedChunk::try_from(other.encode_compressed()?)?),
    })
}

#[cfg(test)]
mod tests;
