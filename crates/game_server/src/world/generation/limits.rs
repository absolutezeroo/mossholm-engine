//! The bounds of generation, their defaults and ceilings, the threads it gets, and the buckets its
//! waits are counted in.

use std::time::Duration;

/// Default generation tasks started per server tick: about 3,800 chunks/s at 30 Hz. A task
/// takes about 1 ms (load test of 2026-12-24, whole columns at a time), so the threads decide:
/// a hundred players running apart want about 2,700 chunks/s, which 64 a tick (1,900) held
/// back. Server setting `generation_tasks_per_tick`.
pub const DEFAULT_GENERATION_TASKS_PER_TICK: usize = 128;
/// Code ceiling of `generation_tasks_per_tick`.
pub const MAX_GENERATION_TASKS_PER_TICK: usize = 256;
/// Default generation tasks in flight (running, queued in the pool, or finished and waiting
/// to be integrated): two
/// ticks of starts, enough to keep the pool busy, few enough that a queued task is never far
/// behind the players' moves (and a task whose chunk is left behind is cancelled). Server
/// setting `generation_max_tasks`.
pub const DEFAULT_GENERATION_MAX_TASKS: usize = 256;
/// Code ceiling of `generation_max_tasks`: bounds the memory of finished, not integrated
/// chunks (at most 64 KiB each, twice: storage and encoded bytes).
pub const MAX_GENERATION_MAX_TASKS: usize = 1024;
/// Default finished tasks integrated per tick (about 8 µs each): all that can be in flight, so
/// that a late tick catches up at once. Server setting `generation_results_per_tick`.
pub const DEFAULT_GENERATION_RESULTS_PER_TICK: usize = 256;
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
/// Failures in a row after which the streams no longer wait for a chunk.
pub(crate) const LOAD_ATTEMPTS: u32 = 3;
/// How many times `chunk_load_retry_ticks` a skipped chunk waits between two loads (at most
/// [`MAX_LOAD_RETRY_TICKS`]).
pub(crate) const SKIPPED_RETRY_FACTOR: u32 = 10;
/// Code ceiling of `generation_threads`.
pub const MAX_GENERATION_THREADS: usize = 32;
/// Name of the generation threads; `TaskPoolBuilder` appends the index: `worldgen (0)`.
pub const GENERATION_THREAD_NAME: &str = "worldgen";

/// Upper bounds, in milliseconds, of the first three buckets of
/// [`ChunkGeneration::lookup_waits`]: under 1 ms, 1 to 5, 5 to 33 (a tick), then 33 and over.
/// Metric definitions, not tunables.
pub const LOOKUP_WAIT_BOUNDS_MS: [u64; 3] = [1, 5, 33];

/// Buckets of [`ChunkGeneration::lookup_waits`]: one more than the bounds.
pub const LOOKUP_WAIT_BUCKETS: usize = LOOKUP_WAIT_BOUNDS_MS.len() + 1;
/// Buckets of [`ChunkGeneration::acquire_updates`]: 1 update, 2, 3 and more.
pub const ACQUIRE_UPDATE_BUCKETS: usize = 3;

/// The bucket of [`ChunkGeneration::lookup_waits`](super::ChunkGeneration::lookup_waits) a lookup
/// that waited `wait` falls in.
pub(crate) fn lookup_wait_bucket(wait: Duration) -> usize {
    let ms = wait.as_millis();
    LOOKUP_WAIT_BOUNDS_MS
        .iter()
        .position(|&bound| ms < u128::from(bound))
        .unwrap_or(LOOKUP_WAIT_BOUNDS_MS.len())
}

/// Generation threads of a dedicated server on a machine with `cores` logical cores
/// (`generation_threads: 0`): half of them, at least 1, at most [`MAX_GENERATION_THREADS`]. The
/// tick runs on one thread and a little of Bevy's compute pool; new land for a hundred players
/// apart is what costs (load test of 2026-12-24, 8 logical cores: 1,900 chunks/s with 2
/// threads, 2,800 with 4, the tick's p99 at 10 ms). The threads sleep when no player is moving
/// into new ground.
pub fn auto_generation_threads(cores: usize) -> usize {
    (cores / 2).clamp(1, MAX_GENERATION_THREADS)
}

/// The same for a server inside the `game` binary: a quarter of the cores, the rest left to
/// the client that shares the machine (its frames and its meshing) and to the ECS systems.
/// Luanti sizes its automatic mesh threads the same way (`min(3, cores / 4)`).
pub fn integrated_generation_threads(cores: usize) -> usize {
    (cores / 4).clamp(1, MAX_GENERATION_THREADS)
}
