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

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder};
use game_protocol::WorldToClient;
use game_sim::{Blocks, Tick, VoxelWorld};
use game_voxel::{ChunkPos, ChunkStorage};
use game_worldgen::WorldGenerator;

use super::acquire::{Acquire, Acquired, acquire};
use super::{
    ChunkMessages, ChunkPayloadError, ChunkResidency, ChunkSaves, Retained, WorldDatabase,
    WorldLimits, WorldLoads, chunk_data, round_robin,
};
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
pub struct ChunkGenerator(Arc<dyn Fn(ChunkPos) -> ChunkStorage + Send + Sync>);

impl ChunkGenerator {
    /// [`WorldGenerator::generate_chunk`]: takes `&self`, safe on any thread.
    pub fn new(generator: Arc<WorldGenerator>) -> Self {
        Self(Arc::new(move |pos| generator.generate_chunk(pos)))
    }

    /// Any generation function; it must return a compacted chunk (see `chunk_data`).
    pub fn from_fn(generate: impl Fn(ChunkPos) -> ChunkStorage + Send + Sync + 'static) -> Self {
        Self(Arc::new(generate))
    }

    pub fn generate(&self, pos: ChunkPos) -> ChunkStorage {
        (self.0)(pos)
    }
}

/// Why a chunk could not be generated. Both are bugs; the chunk is then never loaded.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GenerationError {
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
) -> Result<(ChunkStorage, WorldToClient), GenerationError> {
    catch_unwind(AssertUnwindSafe(|| {
        let chunk = generator.generate(pos);
        chunk_data(pos, &chunk).map(|message| (chunk, message))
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
    /// Chunks whose load failed for a passing reason, with the tick from which they may be
    /// acquired again: never generated meanwhile.
    retry_after: BTreeMap<ChunkPos, Tick>,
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
        self.cancelled += self.tasks.len() as u64;
        self.tasks.clear();
    }

    /// Whether `pos` is being generated.
    pub fn in_progress(&self, pos: ChunkPos) -> bool {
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
    pub fn missing(&self, pos: ChunkPos) -> bool {
        !pos.is_in_world() || self.failed.contains(&pos)
    }

    /// Whether `pos` waits before its load is tried again.
    pub fn backing_off(&self, pos: ChunkPos) -> bool {
        self.retry_after.contains_key(&pos)
    }

    /// Threads of the generation pool, once built (at the first task).
    pub fn threads(&self) -> Option<usize> {
        self.pool.as_ref().map(TaskPool::thread_num)
    }

    /// Starts generating `pos` on the generation pool, built with `threads` threads if this
    /// is the first task.
    fn start(
        &mut self,
        pos: ChunkPos,
        (generator, loads, block_count): (&ChunkGenerator, Option<&WorldLoads>, usize),
        threads: usize,
    ) {
        let pool = self.pool.get_or_insert_with(|| {
            let pool = TaskPoolBuilder::new()
                .num_threads(threads)
                .thread_name(GENERATION_THREAD_NAME.to_owned())
                .build();
            info!(threads = pool.thread_num(), "chunk generation pool started");
            pool
        });
        let task = pool.spawn(acquire(
            pos,
            loads.map(|loads| loads.0.clone()),
            generator.clone(),
            block_count,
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
    app.init_resource::<ChunkGeneration>().add_systems(
        Update,
        (
            collect_generated.before(crate::streaming::stream_chunks),
            spawn_generation.after(crate::streaming::stream_chunks),
        )
            .run_if(crate::shutdown::running),
    );
}

/// Cancels the tasks no stream wants any more, then starts generation tasks for the chunks
/// the clients wait for: within the per-tick cap and the in-flight cap, first in the
/// interested players' send orders (nearest, favouring where they face).
pub(crate) fn spawn_generation(
    mut streams: Query<'_, '_, &mut ChunkStream>,
    world: Res<'_, VoxelWorld>,
    mut generation: ResMut<'_, ChunkGeneration>,
    generator: Res<'_, ChunkGenerator>,
    limits: Res<'_, WorldLimits>,
    residency: Res<'_, ChunkResidency>,
    (loads, saves, blocks, tick): (
        Option<Res<'_, WorldLoads>>,
        Res<'_, ChunkSaves>,
        Option<Res<'_, Blocks>>,
        Res<'_, Tick>,
    ),
    (database, mut warned_no_loads): (Option<Res<'_, WorldDatabase>>, Local<'_, bool>),
) {
    // A world database without its load queue would generate over saved chunks: never.
    if database.is_some() && loads.is_none() {
        if !*warned_no_loads {
            error!("the world database has no chunk loads: no chunk is acquired");
            *warned_no_loads = true;
        }
        return;
    }
    // Back-offs that ran out (wrapping tick arithmetic): those chunks may be acquired again,
    // and every stream looks at its queue again, since it may have passed them as handled.
    let backing_off = generation.retry_after.len();
    generation
        .retry_after
        .retain(|_, after| (tick.0.wrapping_sub(after.0) as i32) < 0);
    if generation.retry_after.len() < backing_off {
        for mut stream in &mut streams {
            stream.chunks_mut().rescan_generation();
        }
    }
    // At most `generation_max_tasks` tasks against each stream: bounded work.
    let retained = Retained::of(streams.iter());
    let cancelled =
        generation.cancel_unwanted(|pos| residency.is_pinned(pos) || retained.contains(pos));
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
    let mut wanted: Vec<(u64, ChunkPos)> = Vec::new();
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
                    // Its last save is not confirmed: a load would read older bytes. A chunk
                    // is unloaded only once confirmed, so this is a defence only.
                    || saves.is_unconfirmed(pos)
            });
        // The key of the stream's own order (`ClientChunks::rank`: the squared distance,
        // scaled down ahead of the player), comparable between streams.
        let chunks = stream.chunks();
        wanted.extend(found.into_iter().map(|pos| (chunks.rank(pos), pos)));
    }
    // A chunk several clients wait for counts at its smallest key. Sorted by value, not by
    // query order: deterministic.
    wanted.sort_unstable_by_key(|&(distance, pos)| (pos, distance));
    wanted.dedup_by_key(|&mut (_, pos)| pos);
    wanted.sort_unstable();
    // Without a registry (tests), every id is accepted.
    let block_count = blocks.map_or(usize::from(u16::MAX) + 1, |blocks| blocks.0.len());
    for (_, pos) in wanted.into_iter().take(free) {
        generation.start(pos, (&generator, loads.as_deref(), block_count), threads);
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
    (mut saves, tick): (ResMut<'_, ChunkSaves>, Res<'_, Tick>),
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
                Acquired::Loaded(..) => burst.loaded = burst.loaded.saturating_add(1),
                Acquired::Generated(..) => burst.generated = burst.generated.saturating_add(1),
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
            Acquired::Generated(chunk, message) => {
                messages.0.insert(pos, message);
                world.insert_chunk(pos, chunk);
                // Explored: the checkpoint scheduler gives it its first save, so a later
                // generator cannot change what the players saw.
                saves.mark_explored(pos);
                generation.generated = generation.generated.saturating_add(1);
                // Generated while loads were failing: the database answered (never saved).
                if generation.loads_failing {
                    info!(retried = generation.load_retries, "chunk loads work again");
                    generation.loads_failing = false;
                }
            }
            Acquired::Loaded(chunk, message, journal_rows) => {
                messages.0.insert(pos, message);
                world.insert_chunk(pos, chunk);
                // Its checkpoint is on disk: its next edit needs none (until its journal is long).
                // Its rows' age counts from now, whatever tick the resource saw last.
                saves.set_now(*tick);
                saves.mark_on_disk(pos, journal_rows);
                if generation.loads_failing {
                    info!(retried = generation.load_retries, "chunk loads work again");
                    generation.loads_failing = false;
                }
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
                generation
                    .retry_after
                    .insert(pos, Tick(tick.0.wrapping_add(limits.load_retry_ticks())));
                generation.load_retries = generation.load_retries.saturating_add(1);
            }
        }
    }
}
