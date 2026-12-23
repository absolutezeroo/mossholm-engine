//! On-demand chunk generation, off the tick (ADR 0014, INV-09): the chunks the clients wait
//! for are generated and encoded in tasks on the server's own generation thread pool, and the
//! finished tasks are picked up without waiting, once per tick.
//!
//! The pool is the server's, not Bevy's process-wide `AsyncComputeTaskPool`: in the `game`
//! binary the client meshes chunks on that pool, whose executor is one FIFO without priority,
//! so a mesh task would wait behind every queued generation task. The pool is built at the
//! first task, with `generation_threads` threads named [`GENERATION_THREAD_NAME`], and joins
//! them when [`ChunkGeneration`] is dropped with the server's world (its queued tasks are
//! cancelled first; a running one finishes its chunk).
//!
//! - [`spawn_generation`] (after `stream_chunks`, which recentres each client's stream):
//!   first cancels the tasks of chunks no stream wants any more (outside every stream's
//!   retained cylinder, not pinned: the rule that would unload them, `unload.rs`), which
//!   frees their slots; then takes from each client's send queue, in its order, the chunks
//!   neither loaded nor being generated, merges them by the key of that order (the squared
//!   distance to the interested player, scaled down ahead of it: `ClientChunks::rank`; the
//!   smallest when several clients want a chunk; ties by `ChunkPos`: deterministic), and
//!   starts a task for each, within
//!   [`WorldLimits`]' per-tick and in-flight caps. A client never names a chunk (INV-18): its
//!   queue is the server's interest cylinder around its validated position.
//! - [`collect_generated`] (before `stream_chunks`): polls the tasks with `check_ready`
//!   (never blocks), resuming after the last chunk it loaded so that no finished task waits
//!   forever behind the per-tick cap, and loads at most that cap of results into `VoxelWorld`
//!   and `ChunkMessages`. A result never replaces a loaded chunk, so a stale task can never
//!   undo an edit. A generator that panics fails its chunk, not the server.
//!
//! Since step S4b-5c each task is an **acquire** (`acquire.rs`): it loads the chunk from the
//! world database first and generates it only when the database has never seen it, on the
//! same pool, under the same caps (`generation_*` count acquires). A saved chunk comes back
//! at its saved revision and is marked on disk (`ChunkSaves`); a generated one is marked
//! explored (the checkpoint scheduler gives it its first save, step S4b-6a); an unreadable
//! one is quarantined (never loaded this run, never generated over); a load that failed for
//! another reason is tried again after `chunk_load_retry_ticks`.
//!
//! The generator is a pure function of the seed (ADR 0015): the same chunk comes out
//! identical whatever the order or the thread, which is what makes unloading unmodified
//! chunks safe (`unload.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder};
use game_protocol::WorldToClient;
use game_sim::{Blocks, Tick, VoxelWorld};
use game_voxel::{BlockPos, ChunkPos, ChunkRevision, ChunkStorage};
use game_worldgen::WorldGenerator;

use super::acquire::{Acquire, Acquired, ChunkCells, SavedBlocks, acquire};
use super::sky::{ColumnTops, ServerSky, SkyFacts};
use super::{
    ChunkMessages, ChunkPayloadError, ChunkResidency, ChunkSaves, Retained, WorldClock,
    WorldDatabase, WorldLimits, WorldLoads, chunk_data_at, round_robin, ticks_since,
};
use crate::edit::{BlockUpdates, TimedArrival};
use crate::schedule::ServerSet;
use crate::streaming::ChunkStream;

/// Default generation tasks started per server tick: about 1,900 chunks/s at 30 Hz. A task
/// takes 0.1 to 0.5 ms in a release build (measured with `cargo run --release -p game`, on 4
/// threads), so a few threads absorb it; 16 made the per-tick cap the bottleneck (480
/// chunks/s, a fresh 1,773-chunk cylinder in about 4 s). Server setting
/// `generation_tasks_per_tick`.
pub const DEFAULT_GENERATION_TASKS_PER_TICK: usize = 64;
/// Code ceiling of `generation_tasks_per_tick`.
pub const MAX_GENERATION_TASKS_PER_TICK: usize = 256;
/// Default generation tasks in flight (running, queued in the pool, or finished and waiting
/// to be integrated). A few per generation thread (a quarter of the cores by default): two
/// ticks of starts, enough to keep the pool busy, few enough that a queued task is never far
/// behind the players' moves (and a task whose chunk is left behind is cancelled). Server
/// setting `generation_max_tasks`.
pub const DEFAULT_GENERATION_MAX_TASKS: usize = 128;
/// Code ceiling of `generation_max_tasks`: bounds the memory of finished, not integrated
/// chunks (at most 64 KiB each, twice: storage and encoded bytes).
pub const MAX_GENERATION_MAX_TASKS: usize = 1024;
/// Default finished tasks integrated per tick. Server setting `generation_results_per_tick`.
pub const DEFAULT_GENERATION_RESULTS_PER_TICK: usize = 128;
/// Code ceiling of `generation_results_per_tick`.
pub const MAX_GENERATION_RESULTS_PER_TICK: usize = 1024;
/// `generation_threads` value that sizes the pool from the machine
/// ([`auto_generation_threads`]). The default: a fixed number would be wrong on most machines.
pub const AUTO_GENERATION_THREADS: usize = 0;
/// Default ticks before a chunk whose load failed for a passing reason (a lock held past
/// `busy_timeout`, an I/O error) is tried again: one second. Server setting
/// `chunk_load_retry_ticks`.
pub const DEFAULT_LOAD_RETRY_TICKS: u32 = game_sim::TICK_HZ;
/// Code ceiling of `chunk_load_retry_ticks`: one minute.
pub const MAX_LOAD_RETRY_TICKS: u32 = 60 * game_sim::TICK_HZ;
/// Code ceiling of `generation_threads`.
pub const MAX_GENERATION_THREADS: usize = 32;
/// Name of the generation threads; `TaskPoolBuilder` appends the index: `worldgen (0)`.
pub const GENERATION_THREAD_NAME: &str = "worldgen";
/// Entries of one client's send queue looked at per tick when picking chunks to generate
/// (`ClientChunks::to_generate`): bounded work per tick, whatever the interest radius.
const SCAN_PER_STREAM: usize = 1024;
/// Upper bounds, in milliseconds, of the first three buckets of
/// [`ChunkGeneration::lookup_waits`]: under 1 ms, 1 to 5, 5 to 33 (a tick), then 33 and over.
/// Metric definitions, not tunables.
pub const LOOKUP_WAIT_BOUNDS_MS: [u64; 3] = [1, 5, 33];

/// Buckets of [`ChunkGeneration::lookup_waits`]: one more than the bounds.
pub const LOOKUP_WAIT_BUCKETS: usize = LOOKUP_WAIT_BOUNDS_MS.len() + 1;
/// Buckets of [`ChunkGeneration::acquire_updates`]: 1 update, 2, 3 and more.
pub const ACQUIRE_UPDATE_BUCKETS: usize = 3;

/// The bucket of [`ChunkGeneration::lookup_waits`] a lookup that waited `wait` falls in.
pub(crate) fn lookup_wait_bucket(wait: Duration) -> usize {
    let ms = wait.as_millis();
    LOOKUP_WAIT_BOUNDS_MS
        .iter()
        .position(|&bound| ms < u128::from(bound))
        .unwrap_or(LOOKUP_WAIT_BOUNDS_MS.len())
}

/// A generation burst of at least this many chunks is logged at `info` (the others at
/// `debug`).
const INFO_BURST: u32 = 64;

/// Generation threads for a machine with `cores` logical cores (`generation_threads: 0`): a
/// quarter of them, at least 1, at most [`MAX_GENERATION_THREADS`]. That is what generation
/// had before it got its own pool (Bevy's async compute share: 25 % of the cores, 1 to 4
/// threads), without the cap of 4 so that a large dedicated server serves more players; it
/// leaves three quarters of the cores to the ECS systems (Bevy's compute pool, shared by the
/// client and the server in the `game` binary) and to the client's meshing. Luanti sizes its
/// automatic mesh threads the same way (`min(3, cores / 4)`). Generation is bursty: the
/// threads sleep when no player is moving into new ground.
pub fn auto_generation_threads(cores: usize) -> usize {
    (cores / 4).clamp(1, MAX_GENERATION_THREADS)
}

/// The function that generates a chunk: the world generator in the server, a stand-in in
/// tests (one that blocks, to show that the tick does not). Cheap to clone (an `Arc`).
#[derive(Resource, Clone)]
pub struct ChunkGenerator {
    generate: Arc<dyn Fn(ChunkPos) -> ChunkCells + Send + Sync>,
    /// The top solid block of each column of a chunk column, for the sky (ADR 0042 step L5);
    /// `None`: a stand-in whose chunks never loaded block no sky.
    tops: Option<Arc<TopsFn>>,
    /// The biomes of a block (the debug overlay's lines); `None` for a stand-in.
    biomes: Option<Arc<BiomesFn>>,
    /// The far view's tile builds (ADR 0046), carried to the app by `ServerWorld::insert_into`
    /// (a generator of its own: its caches never evict this one's); `None`: no far view.
    tiles: Option<crate::far::TileGenerator>,
}

/// The biomes of a block, by their indices in the world's settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockBiomes {
    /// Its column's, in `biomes`.
    pub surface: Option<u8>,
    /// Its own, in `caves.biomes`, when it lies deep enough to have one.
    pub cave: Option<u8>,
}

/// See [`ChunkGenerator::biomes_at`].
type BiomesFn = dyn Fn(BlockPos) -> BlockBiomes + Send + Sync;

/// The tops of chunk column `(x, z)`, indexed `x + 32 z` (see [`ChunkGenerator::with_tops`]).
type TopsFn = dyn Fn(i32, i32) -> ColumnTops + Send + Sync;

impl ChunkGenerator {
    /// [`WorldGenerator::generate`]: takes `&self`, safe on any thread; the sky reads
    /// its [`WorldGenerator::column_tops`].
    pub fn new(generator: Arc<WorldGenerator>) -> Self {
        let tops = Arc::clone(&generator);
        let biomes = Arc::clone(&generator);
        Self {
            generate: Arc::new(move |pos| generator.generate(pos).into()),
            tops: Some(Arc::new(move |x, z| tops.column_tops(x, z).into())),
            biomes: Some(Arc::new(move |BlockPos { x, y, z }| BlockBiomes {
                surface: Some(biomes.estimate(x, z).biome.0),
                cave: biomes
                    .cave_biome_at(x, y, z)
                    .and_then(|index| u8::try_from(index).ok()),
            })),
            tiles: None,
        }
    }

    /// Any generation function (blocks alone); it must return a compacted chunk (see `chunk_data`). Its
    /// chunks never loaded block no sky unless [`Self::with_tops`] says where they do.
    pub fn from_fn(generate: impl Fn(ChunkPos) -> ChunkStorage + Send + Sync + 'static) -> Self {
        Self {
            generate: Arc::new(move |pos| generate(pos).into()),
            tops: None,
            biomes: None,
            tiles: None,
        }
    }

    /// The biomes of a block, from its own column alone (microseconds); none for a stand-in
    /// generator.
    #[must_use]
    pub fn biomes_at(&self, pos: BlockPos) -> BlockBiomes {
        self.biomes
            .as_ref()
            .map_or_else(BlockBiomes::default, |biomes| biomes(pos))
    }

    /// This generator with `tops`: the top solid block of each column of chunk column
    /// `(x, z)`, indexed `x + 32 z` (its generated chunks must agree: every solid at or below
    /// it, nothing above).
    #[must_use]
    pub fn with_tops(
        mut self,
        tops: impl Fn(i32, i32) -> ColumnTops + Send + Sync + 'static,
    ) -> Self {
        self.tops = Some(Arc::new(tops));
        self
    }

    /// This generator carrying the far view's tile builds (`generate_world`: a
    /// `WorldGenerator` of their own, built from the same seed, settings and registry).
    #[must_use]
    pub fn with_tiles(mut self, tiles: crate::far::TileGenerator) -> Self {
        self.tiles = Some(tiles);
        self
    }

    /// The far view's tile builds this generator carries.
    pub(crate) fn tiles(&self) -> Option<&crate::far::TileGenerator> {
        self.tiles.as_ref()
    }

    /// Chunk `pos`, generated on the calling thread.
    pub(crate) fn generate(&self, pos: ChunkPos) -> ChunkCells {
        (self.generate)(pos)
    }

    /// The tops of chunk column `(x, z)` on the calling thread; `None` without them or when the
    /// generator panicked (the sky then predicts no blocker there).
    pub(crate) fn tops(&self, x: i32, z: i32) -> Option<ColumnTops> {
        let tops = self.tops.as_ref()?;
        catch_unwind(AssertUnwindSafe(|| tops(x, z))).ok()
    }
}

/// Why a chunk could not be generated. Both are bugs; the chunk is then never loaded.
#[derive(Debug, thiserror::Error)]
pub enum GenerationError {
    #[error("the generator panicked")]
    Panicked,
    #[error(transparent)]
    Payload(#[from] ChunkPayloadError),
}

/// Generates and encodes chunk `pos`. A panic in either is caught: on the server, a bug at
/// some far coordinate must fail that chunk, not end the game (the panic hook still prints
/// it). `AssertUnwindSafe`: after a panic, only the generator's column cache may be left
/// behind, a memo of a pure function whose lock recovers from poisoning (`game_worldgen`).
pub(crate) fn generate(
    generator: &ChunkGenerator,
    pos: ChunkPos,
) -> Result<(ChunkCells, WorldToClient), GenerationError> {
    catch_unwind(AssertUnwindSafe(|| {
        let chunk = generator.generate(pos);
        chunk_data_at(pos, &chunk, ChunkRevision(0)).map(|message| (chunk, message))
    }))
    .map_err(|_| GenerationError::Panicked)
    .and_then(|encoded| encoded.map_err(GenerationError::from))
}

/// Generation in progress, its thread pool, failures and statistics.
#[derive(Resource, Default)]
pub struct ChunkGeneration {
    /// One task per chunk being generated (`BTreeMap`: polled in a deterministic order).
    /// Dropping a task cancels it: a queued one never runs, a running one finishes its chunk
    /// and its result is thrown away.
    tasks: BTreeMap<ChunkPos, Running>,
    /// The generation threads, built at the first task. Declared after `tasks`, and struct
    /// fields drop in declaration order: when the server's world is dropped, the tasks are
    /// cancelled first, then `TaskPool`'s `Drop` closes the pool and joins its threads, which
    /// waits at most for the chunks being generated at that moment.
    pool: Option<TaskPool>,
    /// Chunks whose generation failed or whose saved bytes are unreadable (quarantined): never
    /// loaded this run, never retried, skipped by the streams. A generation failure is a bug
    /// (a panicking generator; an encoded chunk always fits a payload, `game_voxel`'s
    /// `MAX_ENCODED_CHUNK_LEN`); a quarantined chunk is a damaged database row. A subset of the
    /// world's chunks.
    failed: BTreeSet<ChunkPos>,
    /// Chunks whose load failed for a passing reason, with the tick it failed at: acquired
    /// again `chunk_load_retry_ticks` later, never generated meanwhile.
    failed_loads: BTreeMap<ChunkPos, Tick>,
    /// The last chunk `collect_generated` loaded: the next poll starts after it.
    collect_cursor: Option<ChunkPos>,
    /// Chunks generated and loaded since startup.
    pub generated: u64,
    /// Tasks cancelled since startup, their chunk wanted by no stream any more.
    pub cancelled: u64,
    /// Chunks read back from the world database since startup.
    pub loaded: u64,
    /// Chunks quarantined since startup (unreadable in the database).
    pub quarantined: u64,
    /// Loads that failed for a passing reason since startup (each retried later).
    pub load_retries: u64,
    /// Lookups the world database answered (found or not; failures are `load_retries`) since
    /// startup, by wait: under 1 ms, 1 to 5, 5 to 33 (a tick), 33 and over
    /// ([`LOOKUP_WAIT_BOUNDS_MS`]). From the task's first poll to its resumption after the
    /// answer: the pool's queue before the first poll is not in it, the pool's wake-up after
    /// the answer is. A long tail with a pool busy generating is the pool, not the database:
    /// read it with `chunks_generating` before calling it a slow lookup (trigger T1 of
    /// `reports/Chunk existence index.md`).
    pub lookup_waits: [u64; LOOKUP_WAIT_BUCKETS],
    /// Acquires integrated since startup, by server updates from their start to their
    /// integration: 1 (the next update: no update added), 2, 3 and more.
    pub acquire_updates: [u64; ACQUIRE_UPDATE_BUCKETS],
    /// Updates `collect_generated` ran (the clock of [`Self::acquire_updates`]).
    updates: u64,
    /// Loads are failing (one `warn` when it starts, one `info` when it stops).
    loads_failing: bool,
    burst: Option<Burst>,
}

/// A task in flight and the update it started in.
struct Running {
    task: Task<Acquire>,
    update: u64,
}

/// From the first task started while none was running to the last one integrated: one line
/// of log with the throughput (wall clock, for the logs only).
struct Burst {
    started: Instant,
    chunks: u32,
    /// Of `chunks`, those read from the world database and those generated (the rest failed,
    /// was quarantined or will be retried).
    loaded: u32,
    generated: u32,
    /// Sum of the tasks' own durations.
    busy: Duration,
}

impl ChunkGeneration {
    /// Drops every task (the server is stopping): a queued one never runs, a running one
    /// finishes its chunk and the result is thrown away.
    pub(crate) fn cancel_all(&mut self) {
        self.cancelled = self
            .cancelled
            .saturating_add(u64::try_from(self.tasks.len()).unwrap_or(u64::MAX));
        self.tasks.clear();
    }

    /// Whether `pos` is being generated.
    pub(crate) fn in_progress(&self, pos: ChunkPos) -> bool {
        self.tasks.contains_key(&pos)
    }

    /// Tasks in flight.
    pub fn in_progress_len(&self) -> usize {
        self.tasks.len()
    }

    /// Whether every task in flight has finished (its result waits to be integrated): lets a
    /// test make every lookup answer within its tick.
    #[cfg(test)]
    pub(crate) fn all_finished(&self) -> bool {
        self.tasks
            .values()
            .all(|running| running.task.is_finished())
    }

    /// Whether the server will never have `pos` this run: outside the world, its generation
    /// failed, or its saved bytes are unreadable (quarantined).
    pub(crate) fn missing(&self, pos: ChunkPos) -> bool {
        !pos.is_in_world() || self.failed.contains(&pos)
    }

    /// Whether `pos` waits before its load is tried again.
    pub(crate) fn backing_off(&self, pos: ChunkPos) -> bool {
        self.failed_loads.contains_key(&pos)
    }

    /// Starts `pos`'s back-off as if its load failed at `failed` (tests).
    #[cfg(test)]
    pub(crate) fn back_off_from(&mut self, pos: ChunkPos, failed: Tick) {
        self.failed_loads.insert(pos, failed);
    }

    /// Ends the back-offs at least `retry_ticks` old at `now` (wrapping tick arithmetic):
    /// those chunks may be acquired again. Returns whether one ended.
    pub(crate) fn expire_back_offs(&mut self, now: Tick, retry_ticks: u32) -> bool {
        let before = self.failed_loads.len();
        self.failed_loads
            .retain(|_, &mut failed| ticks_since(now, failed) < retry_ticks);
        self.failed_loads.len() < before
    }

    /// Threads of the generation pool, once built (at the first task).
    pub fn threads(&self) -> Option<usize> {
        self.pool.as_ref().map(TaskPool::thread_num)
    }

    /// The server's generation pool, built with `threads` threads at the first call: chunk
    /// acquires run there (the far view has a pool of its own, `far_build_threads`).
    pub(crate) fn pool(&mut self, threads: usize) -> &TaskPool {
        self.pool.get_or_insert_with(|| {
            let pool = TaskPoolBuilder::new()
                .num_threads(threads)
                .thread_name(GENERATION_THREAD_NAME.to_owned())
                .build();
            info!(threads = pool.thread_num(), "chunk generation pool started");
            pool
        })
    }

    /// Starts acquiring `pos` from `sources` on the generation pool, built with `threads`
    /// threads if this is the first task.
    fn start(&mut self, pos: ChunkPos, sources: &AcquireSources<'_>, threads: usize) {
        let task = self.pool(threads).spawn(acquire(
            pos,
            sources.loads.as_deref().map(|loads| loads.0.clone()),
            ChunkGenerator::clone(&sources.generator),
            sources.saved(),
        ));
        self.tasks.insert(
            pos,
            Running {
                task,
                update: self.updates,
            },
        );
        self.burst.get_or_insert_with(|| Burst {
            started: Instant::now(),
            chunks: 0,
            loaded: 0,
            generated: 0,
            busy: Duration::ZERO,
        });
    }

    /// Cancels (drops) the task of every chunk `wanted` rejects, finished or not: its result
    /// would only be unloaded again. Frees their slots under `generation_max_tasks`. Returns
    /// how many were cancelled.
    fn cancel_unwanted(&mut self, wanted: impl Fn(ChunkPos) -> bool) -> usize {
        let before = self.tasks.len();
        self.tasks.retain(|&pos, _| wanted(pos));
        let cancelled = before - self.tasks.len();
        self.cancelled = self
            .cancelled
            .saturating_add(u64::try_from(cancelled).unwrap_or(u64::MAX));
        cancelled
    }

    /// The world database answered a load (found or not): if loads were failing, they work
    /// again (one `info`).
    fn loads_answered(&mut self) {
        if self.loads_failing {
            info!(retried = self.load_retries, "chunk loads work again");
            self.loads_failing = false;
        }
    }

    /// Logs the burst once no task is left.
    fn end_burst(&mut self) {
        if !self.tasks.is_empty() {
            return;
        }
        let Some(burst) = self.burst.take() else {
            return;
        };
        let wall = burst.started.elapsed();
        let per_second = f64::from(burst.chunks) / wall.as_secs_f64().max(f64::EPSILON);
        let mean_task_us = burst.busy.as_micros() / u128::from(burst.chunks.max(1));
        if burst.chunks >= INFO_BURST {
            info!(
                chunks = burst.chunks,
                loaded = burst.loaded,
                generated = burst.generated,
                wall_ms = wall.as_millis(),
                chunks_per_second = per_second.round(),
                mean_task_us,
                total_generated = self.generated,
                total_loaded = self.loaded,
                "chunk generation burst"
            );
        } else {
            debug!(
                chunks = burst.chunks,
                loaded = burst.loaded,
                generated = burst.generated,
                wall_ms = wall.as_millis(),
                mean_task_us,
                total_generated = self.generated,
                total_loaded = self.loaded,
                "chunk generation burst"
            );
        }
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ChunkGeneration>()
        .init_resource::<BlockUpdates>()
        .add_systems(
            Update,
            (
                // First of the tick's world changes: a chunk acquired this tick is in the world
                // for this tick's joins, edits and sends. After `stop_server` (stage `Stop`),
                // which never runs in the same frame (`running` against
                // `resource_added::<Stopping>`) but writes `ChunkGeneration` too: Bevy cannot
                // see run conditions exclude each other.
                collect_generated.in_set(ServerSet::Arrive),
                // For what the streams want once they have sent (stage `Send`).
                spawn_generation.in_set(ServerSet::Generate),
            )
                .run_if(crate::shutdown::running),
        );
}

/// Where acquires come from: the generator, and the world database's loads and block ids
/// (absent in tests: chunks are then only generated, and every id is accepted).
#[derive(SystemParam)]
pub(crate) struct AcquireSources<'w> {
    generator: Res<'w, ChunkGenerator>,
    loads: Option<Res<'w, WorldLoads>>,
    database: Option<Res<'w, WorldDatabase>>,
    saved: Option<Res<'w, WorldBlocks>>,
    clock: Option<Res<'w, WorldClock>>,
}

impl AcquireSources<'_> {
    /// A world database without its load queue (acquiring would generate over saved
    /// chunks) or without the world's registry shared with the tasks (a saved chunk's ids and
    /// mixed cells could not be checked, review of M5): nothing is acquired.
    fn loads_missing(&self) -> bool {
        self.database.is_some() && (self.loads.is_none() || self.saved.is_none())
    }

    /// What a saved chunk may hold: the world registry's ids and cells, anything without it
    /// (tests). It comes now, by the world's clock.
    fn saved(&self) -> SavedBlocks {
        let saved = self.saved.as_ref();
        let saved = saved.map_or(SavedBlocks::Any, |saved| saved.0.clone());
        match &self.clock {
            Some(clock) => saved.at(clock.ticks()),
            None => saved,
        }
    }
}

/// Cancels the tasks no stream wants any more, then starts generation tasks for the chunks
/// the clients wait for: within the per-tick cap and the in-flight cap, first in the
/// interested players' send orders (nearest, favouring where they face).
pub(crate) fn spawn_generation(
    mut streams: Query<'_, '_, &mut ChunkStream>,
    world: Res<'_, VoxelWorld>,
    mut generation: ResMut<'_, ChunkGeneration>,
    limits: Res<'_, WorldLimits>,
    residency: Res<'_, ChunkResidency>,
    saves: Res<'_, ChunkSaves>,
    tick: Res<'_, Tick>,
    sources: AcquireSources<'_>,
    mut warned_no_loads: Local<'_, bool>,
) {
    // A world database without its load queue would generate over saved chunks: never.
    if sources.loads_missing() {
        if !*warned_no_loads {
            error!(
                "the world database has no chunk loads or no shared world registry \
                 (`insert_world_registry`): no chunk is acquired"
            );
            *warned_no_loads = true;
        }
        return;
    }
    // Back-offs that ran out: those chunks may be acquired again, and every stream looks at
    // its queue again, since it may have passed them as handled.
    if generation.expire_back_offs(*tick, limits.load_retry_ticks()) {
        for mut stream in &mut streams {
            stream.chunks_mut().rescan_generation();
        }
    }
    // At most `generation_max_tasks` tasks against each stream: bounded work.
    let retained = Retained::of(streams.iter(), residency.pinned_chunks());
    let cancelled = generation.cancel_unwanted(|pos| retained.wants(pos));
    if cancelled > 0 {
        debug!(
            cancelled,
            in_progress = generation.tasks.len(),
            total_cancelled = generation.cancelled,
            "chunk generation cancelled: no player wants these chunks any more"
        );
    }
    let threads = limits.generation_threads();
    let free = limits
        .tasks_per_tick()
        .min(limits.max_tasks().saturating_sub(generation.tasks.len()));
    if free == 0 {
        return;
    }
    // Each stream's `free` first in its send order: the `free` first overall are among them.
    // A chunk several clients wait for counts at its smallest key.
    let mut wanted: BTreeMap<ChunkPos, u64> = BTreeMap::new();
    for mut stream in &mut streams {
        if stream.chunks().centre().is_none() {
            continue;
        }
        let found = stream
            .chunks_mut()
            .to_generate(free, SCAN_PER_STREAM, |pos| {
                world.chunk(pos).is_some()
                    || generation.in_progress(pos)
                    || generation.missing(pos)
                    || generation.backing_off(pos)
                    // Its last save is not confirmed: a load would read what was before it. A
                    // chunk is unloaded once confirmed, but for when it left (`record_release`).
                    || saves.is_unconfirmed(pos)
            });
        // The key of the stream's own order (`ClientChunks::rank`: the squared distance,
        // scaled down ahead of the player), comparable between streams.
        let chunks = stream.chunks();
        for pos in found {
            let rank = chunks.rank(pos);
            wanted
                .entry(pos)
                .and_modify(|smallest| *smallest = (*smallest).min(rank))
                .or_insert(rank);
        }
    }
    // Sorted by key then position, not by query order: deterministic.
    let mut wanted: Vec<(u64, ChunkPos)> =
        wanted.into_iter().map(|(pos, rank)| (rank, pos)).collect();
    wanted.sort_unstable();
    for (_, pos) in wanted.into_iter().take(free) {
        generation.start(pos, &sources, threads);
    }
    // Here, not after collecting: a burst ends with a tick that leaves nothing in flight,
    // not with each tick that drains it and starts more.
    generation.end_burst();
}

/// Loads the finished generation tasks, at most `generation_results_per_tick` per tick, in
/// `ChunkPos` order from the chunk after the last one loaded (wrapping around), so a finished
/// task never waits behind the cap for good; the others wait for the next tick. Never waits
/// for a task.
pub(crate) fn collect_generated(
    mut generation: ResMut<'_, ChunkGeneration>,
    mut world: ResMut<'_, VoxelWorld>,
    mut messages: ResMut<'_, ChunkMessages>,
    limits: Res<'_, WorldLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut updates: ResMut<'_, BlockUpdates>,
    tick: Res<'_, Tick>,
    mut sky: SkyInputs<'_>,
) {
    let cap = limits.results_per_tick();
    let generation = &mut *generation;
    generation.updates = generation.updates.wrapping_add(1);
    let order: Vec<ChunkPos> = round_robin(&generation.tasks, generation.collect_cursor).collect();
    let mut done = Vec::new();
    for pos in order {
        if done.len() >= cap {
            break;
        }
        // Polls once; a finished task must not be polled again: removed below.
        if let Some(acquired) = generation
            .tasks
            .get_mut(&pos)
            .and_then(|running| check_ready(&mut running.task))
        {
            done.push((pos, acquired));
            generation.collect_cursor = Some(pos);
        }
    }
    if done.is_empty() {
        return;
    }
    for (
        pos,
        Acquire {
            outcome,
            elapsed,
            lookup_wait,
        },
    ) in done
    {
        if let Some(running) = generation.tasks.remove(&pos) {
            // 1 for an acquire started in the previous update (no update added).
            let updates = generation.updates.wrapping_sub(running.update);
            let bucket = usize::try_from(updates.saturating_sub(1))
                .unwrap_or(usize::MAX)
                .min(ACQUIRE_UPDATE_BUCKETS - 1);
            if let Some(count) = generation.acquire_updates.get_mut(bucket) {
                *count = count.saturating_add(1);
            }
        }
        if let Some(count) =
            lookup_wait.and_then(|wait| generation.lookup_waits.get_mut(lookup_wait_bucket(wait)))
        {
            *count = count.saturating_add(1);
        }
        if let Some(burst) = &mut generation.burst {
            burst.chunks = burst.chunks.saturating_add(1);
            burst.busy = burst.busy.saturating_add(elapsed);
            match outcome {
                Acquired::Loaded { .. } => burst.loaded = burst.loaded.saturating_add(1),
                Acquired::Generated { .. } => {
                    burst.generated = burst.generated.saturating_add(1);
                }
                Acquired::Failed(_) | Acquired::Quarantined(_) | Acquired::Retry(_) => {}
            }
        }
        if world.chunk(pos).is_some() {
            // Never: a task starts only for a chunk not loaded, and only it loads the chunk.
            // Keep the loaded one: it may hold edits.
            error!(?pos, "generated chunk already loaded: result dropped");
            continue;
        }
        match outcome {
            Acquired::Generated {
                chunk,
                message,
                supports,
                reverts,
                answers,
                timed,
                sky: facts,
            } => {
                integrate(&mut world, &mut messages, pos, chunk, message);
                sky.integrate(&world, &mut messages, pos, facts);
                // Its borders are judged once both sides are known (ADR 0038).
                updates.catch_up.integrated(
                    pos,
                    &supports,
                    |chunk| world.chunk(chunk).is_some(),
                    |chunk| generation.missing(chunk),
                );
                updates.wake_parked_pushes(pos);
                updates
                    .scheduled
                    .integrated(pos, &reverts, |at| world.block(at), tick.0);
                updates.responses.integrated(pos, &answers, tick.0);
                // What it left bare stays so; it may tell of the cells beside it.
                updates.spreads.integrated(pos, &[]);
                // Nothing generated flows, but a saved neighbour may flow into it.
                updates
                    .flow
                    .integrated(&world, pos, &[], |at| messages.revision(at), tick.0);
                // Explored: the checkpoint scheduler gives it its first save, so a later
                // generator cannot change what the players saw.
                saves.mark_explored(pos);
                age(
                    &mut updates,
                    &mut saves,
                    pos,
                    timed,
                    limits.checkpoint_edits(),
                    *tick,
                );
                generation.generated = generation.generated.saturating_add(1);
                // Generated while loads were failing: the database answered (never saved).
                generation.loads_answered();
            }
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
                sky: facts,
            } => {
                integrate(&mut world, &mut messages, pos, chunk, message);
                sky.integrate(&world, &mut messages, pos, facts);
                // The checks it owes (ADR 0038): caught up after the queue, under a budget.
                updates.catch_up.integrated(
                    pos,
                    &supports,
                    |chunk| world.chunk(chunk).is_some(),
                    |chunk| generation.missing(chunk),
                );
                updates.wake_parked_pushes(pos);
                updates
                    .flow
                    .integrated(&world, pos, &flow, |at| messages.revision(at), tick.0);
                updates
                    .scheduled
                    .integrated(pos, &reverts, |at| world.block(at), tick.0);
                updates.responses.integrated(pos, &answers, tick.0);
                updates.spreads.integrated(pos, &bare);
                // Its checkpoint is on disk: its next edit needs none (until its journal is long).
                // Its rows' age counts from now, whatever tick the resource saw last.
                saves.set_now(*tick);
                saves.mark_on_disk(pos, journal_rows);
                age(
                    &mut updates,
                    &mut saves,
                    pos,
                    timed,
                    limits.checkpoint_edits(),
                    *tick,
                );
                generation.loads_answered();
                generation.loaded = generation.loaded.saturating_add(1);
            }
            Acquired::Failed(error) => {
                error!(?pos, %error, "chunk generation failed: chunk never loaded");
                generation.failed.insert(pos);
            }
            Acquired::Quarantined(error) => {
                // Never generated over: that would replace a saved chunk with fresh terrain.
                error!(
                    ?pos,
                    %error,
                    "saved chunk unreadable: quarantined, never loaded this run (restore a \
                     backup of the world)"
                );
                generation.failed.insert(pos);
                generation.quarantined = generation.quarantined.saturating_add(1);
            }
            Acquired::Retry(error) => {
                // One `warn` per outage, not per chunk (a dead database would fail every
                // acquire the players' moves start).
                if generation.loads_failing {
                    debug!(?pos, %error, "chunk load failed: tried again later");
                } else {
                    warn!(?pos, %error, "chunk loads are failing: each is tried again later");
                    generation.loads_failing = true;
                }
                generation.failed_loads.insert(pos, *tick);
                generation.load_retries = generation.load_retries.saturating_add(1);
            }
        }
    }
    // Those of the chunks time changed before they came (step K16), in the batch that says how.
    saves.record_sky(sky.sky.take_rows());
}

/// What time did of the chunk `pos`, just put into the world, before it came (step K16) is saved, and
/// its cells that change are followed from now on: `saves` knows whether it is on disk.
pub(super) fn age(
    updates: &mut BlockUpdates,
    saves: &mut ChunkSaves,
    pos: ChunkPos,
    arrival: TimedArrival,
    checkpoint_edits: usize,
    now: Tick,
) {
    updates.timed.integrated(pos, &arrival);
    saves.record_arrival(pos, &arrival.edits, checkpoint_edits, now);
    if arrival.was_away {
        saves.record_release(pos, None);
    }
    saves.record_timed(arrival.rows);
}

/// The server's sky and the registry its blockers are computed with when the acquire had
/// none (tests; without one either, no blocker).
#[derive(SystemParam)]
pub(crate) struct SkyInputs<'w> {
    sky: ResMut<'w, ServerSky>,
    blocks: Option<Res<'w, Blocks>>,
}

impl SkyInputs<'_> {
    /// Tells the sky that `pos`, just put into `world`, arrived with `facts`.
    fn integrate(
        &mut self,
        world: &VoxelWorld,
        messages: &mut ChunkMessages,
        pos: ChunkPos,
        facts: SkyFacts,
    ) {
        let blockers = facts.blockers.unwrap_or_else(|| {
            self.blocks
                .as_ref()
                .map_or(game_voxel::ColumnMask::EMPTY, |blocks| {
                    world_blockers(world, &blocks.0, pos)
                })
        });
        self.sky.integrate(pos, blockers, facts, messages);
    }
}

/// The blocker columns of loaded chunk `pos` (`ColumnMask::EMPTY` when it is not loaded).
pub(crate) fn world_blockers(
    world: &VoxelWorld,
    registry: &game_voxel::BlockRegistry,
    pos: ChunkPos,
) -> game_voxel::ColumnMask {
    world
        .chunk(pos)
        .map_or(game_voxel::ColumnMask::EMPTY, |chunk| {
            game_voxel::blocker_columns(chunk, world.second_layer(pos).map(|l| &**l), registry)
        })
}

/// Puts an acquired chunk into the loaded world: its blocks and its message, always together.
fn integrate(
    world: &mut VoxelWorld,
    messages: &mut ChunkMessages,
    pos: ChunkPos,
    chunk: ChunkCells,
    message: WorldToClient,
) {
    messages.0.insert(pos, message);
    chunk.insert_into(world, pos);
}

/// The world's registry shared with the acquire tasks (step M5: a saved chunk's ids and
/// mixed cells are checked against it, off the tick). Inserted with `Blocks` by
/// `insert_world_registry`; without it (tests), a saved chunk may hold anything.
#[derive(Resource, Clone, Debug)]
pub struct WorldBlocks(pub SavedBlocks);
