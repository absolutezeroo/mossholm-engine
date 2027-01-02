//! The chunks being acquired: the tasks and their pool, and the loads that failed.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder};
use game_profiler::{Journey, MAX_STAGES, Pool, Trip, now};
use game_voxel::ChunkPos;
use game_work::Kind;

use super::{
    ACQUIRE_UPDATE_BUCKETS, AcquireSources, ChunkGenerator, GENERATION_THREAD_NAME, INFO_BURST,
    LOAD_ATTEMPTS, LOOKUP_WAIT_BUCKETS, MAX_LOAD_RETRY_TICKS, SKIPPED_RETRY_FACTOR,
};
use crate::world::acquire::{Acquire, acquire};

static THREADS: Pool = Pool::new("world generation");

/// Every chunk acquired, from its task's start to the world: it waits for a thread, for the
/// world database's answer, is made, then waits for a tick that takes it.
static ACQUIRES: Journey = Journey::new(
    "server chunk",
    &["thread", "database", "make", "collect"],
    &["generated", "read back"],
    &["in the world", "failed", "given up"],
);

/// How an acquire ended: a place in [`ACQUIRES`]' endings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Ending {
    InTheWorld,
    /// The chunk is not had: it is tried again, or never is.
    Failed,
    /// No stream wanted it any more.
    GivenUp,
}

/// Generation in progress, its thread pool, failures and statistics.
#[derive(Resource, Default)]
pub struct ChunkGeneration {
    /// One task per chunk being generated (`BTreeMap`: polled in a deterministic order).
    /// Dropping a task cancels it: a queued one never runs, a running one finishes its chunk
    /// and its result is thrown away.
    pub(super) tasks: BTreeMap<ChunkPos, Running>,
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
    pub(super) failed: BTreeSet<ChunkPos>,
    /// Chunks whose last load failed for a passing reason: never generated, acquired again
    /// later by [`spawn_generation`](super::spawn_generation). Forgotten once loaded, or when no
    /// stream wants them.
    failed_loads: BTreeMap<ChunkPos, FailedLoad>,
    /// Those not being acquired again yet, by the update they are due at.
    retries: BTreeSet<(u64, ChunkPos)>,
    /// What the caps cut of the last chunk column started: goes first next time. At most a
    /// cylinder's layers.
    pub(in crate::world) rest: Vec<ChunkPos>,
    /// Skipped chunks that loaded since: the streams queue them again.
    pub(super) recovered: Vec<ChunkPos>,
    /// The last chunk `collect_generated` loaded: the next poll starts after it.
    pub(super) collect_cursor: Option<ChunkPos>,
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
    /// ([`LOOKUP_WAIT_BOUNDS_MS`](super::limits::LOOKUP_WAIT_BOUNDS_MS)). From the task's first poll to its
    /// resumption after the answer: the pool's queue before the first poll is not in it, the pool's
    /// wake-up after the answer is. A long tail with a pool busy generating is the pool, not the
    /// database: read it with `chunks_generating` before calling it a slow lookup (trigger T1 of
    /// `reports/Chunk existence index.md`).
    pub lookup_waits: [u64; LOOKUP_WAIT_BUCKETS],
    /// Acquires integrated since startup, by server updates from their start to their
    /// integration: 1 (the next update: no update added), 2, 3 and more.
    pub acquire_updates: [u64; ACQUIRE_UPDATE_BUCKETS],
    /// Updates `collect_generated` ran (the clock of [`Self::acquire_updates`] and
    /// [`Self::retries`]).
    pub(super) updates: u64,
    /// Loads are failing (one `warn` when it starts, one `info` when it stops).
    pub(super) loads_failing: bool,
    /// Chunks are skipped (one `warn` for the first, one `info` when every chunk loads again).
    pub(super) skipping: bool,
    pub(super) burst: Option<Burst>,
}

/// A chunk whose last load failed for a passing reason.
#[derive(Default)]
pub(super) struct FailedLoad {
    /// Failures in a row.
    failures: u32,
    /// The update it is acquired again at.
    due: u64,
}

impl FailedLoad {
    fn skipped(&self) -> bool {
        self.failures >= LOAD_ATTEMPTS
    }
}

/// A task in flight and the update it started in.
pub(super) struct Running {
    pub(super) task: Task<Acquire>,
    pub(super) update: u64,
    /// When it started, for the profiler.
    asked: u64,
}

impl Running {
    /// Tells the profiler how the acquire of `pos` ended. `made`: what its task says of it.
    pub(super) fn ended(&self, pos: ChunkPos, ending: Ending, made: Option<&Acquire>) {
        let mut moments = [0; MAX_STAGES + 1];
        moments[0] = self.asked;
        if let Some(made) = made {
            [moments[1], moments[2], moments[3]] = made.moments;
        }
        moments[4] = now();
        ACQUIRES.ended(Trip {
            item: [pos.x, pos.y, pos.z],
            reason: u8::from(made.is_some_and(Acquire::was_read)),
            ending: ending as u8,
            moments,
        });
    }
}

/// From the first task started while none was running to the last one integrated: one line
/// of log with the throughput (wall clock, for the logs only).
pub(super) struct Burst {
    started: Instant,
    pub(super) chunks: u32,
    /// Of `chunks`, those read from the world database and those generated (the rest failed,
    /// was quarantined or will be retried).
    pub(super) loaded: u32,
    pub(super) generated: u32,
    /// Sum of the tasks' own durations.
    pub(super) busy: Duration,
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

    /// Whether the last load of `pos` failed: it is acquired again when due, not when a
    /// stream asks for it.
    pub(crate) fn load_failed(&self, pos: ChunkPos) -> bool {
        self.failed_loads.contains_key(&pos)
    }

    /// Whether the loads of `pos` keep failing. Unlike a [`Self::missing`] chunk it may still
    /// come: nothing in the world is judged without it.
    pub(crate) fn skipped(&self, pos: ChunkPos) -> bool {
        self.failed_loads.get(&pos).is_some_and(FailedLoad::skipped)
    }

    /// Whether the streams go on without `pos` instead of waiting for it.
    pub(crate) fn not_waited_for(&self, pos: ChunkPos) -> bool {
        self.missing(pos) || self.skipped(pos)
    }

    /// The load of `pos` failed for a passing reason: due again in `retry_ticks`, later once
    /// it is skipped. Returns its failures in a row.
    pub(crate) fn retry_later(&mut self, pos: ChunkPos, retry_ticks: u32) -> u32 {
        if self.failed_loads.is_empty() {
            // The skipped ones were left behind: the next one is told again.
            self.skipping = false;
        }
        let load = self.failed_loads.entry(pos).or_default();
        load.failures = load.failures.saturating_add(1);
        let delay = if load.skipped() {
            retry_ticks
                .saturating_mul(SKIPPED_RETRY_FACTOR)
                .min(MAX_LOAD_RETRY_TICKS)
        } else {
            retry_ticks
        };
        load.due = self.updates.saturating_add(delay.into());
        self.retries.insert((load.due, pos));
        load.failures
    }

    /// The failed loads due now, the first `max` of them.
    pub(crate) fn due_retries(&self, max: usize) -> Vec<ChunkPos> {
        self.retries
            .iter()
            .take_while(|&&(due, _)| due <= self.updates)
            .take(max)
            .map(|&(_, pos)| pos)
            .collect()
    }

    /// `pos` is being acquired again.
    pub(crate) fn retry_started(&mut self, pos: ChunkPos) {
        if let Some(load) = self.failed_loads.get(&pos) {
            self.retries.remove(&(load.due, pos));
        }
    }

    /// `pos` loaded, never will, or is wanted by no stream any more: its failures are over.
    pub(super) fn forget_failures(&mut self, pos: ChunkPos) -> Option<FailedLoad> {
        let load = self.failed_loads.remove(&pos)?;
        self.retries.remove(&(load.due, pos));
        Some(load)
    }

    /// The acquire of `pos` ended otherwise than by a passing failure.
    pub(super) fn load_settled(&mut self, pos: ChunkPos) {
        if self.forget_failures(pos).is_some_and(|load| load.skipped()) {
            self.recovered.push(pos);
        }
        if self.skipping && self.failed_loads.is_empty() {
            info!("every chunk loads again");
            self.skipping = false;
        }
    }

    /// Counts `updates` updates more, as `collect_generated` does (tests).
    #[cfg(test)]
    pub(crate) fn pass(&mut self, updates: u64) {
        self.updates += updates;
    }

    /// Skips `pos` as if its loads had kept failing, due again at update `due` (tests).
    #[cfg(test)]
    pub(crate) fn skip_until(&mut self, pos: ChunkPos, due: u64) {
        self.forget_failures(pos);
        let failures = LOAD_ATTEMPTS;
        self.failed_loads.insert(pos, FailedLoad { failures, due });
        self.retries.insert((due, pos));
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
            THREADS.set_threads(pool.thread_num());
            pool
        })
    }

    /// Starts acquiring `pos` from `sources` on the generation pool, built with `threads`
    /// threads if this is the first task. It runs while it has one of the process's places.
    pub(super) fn start(
        &mut self,
        pos: ChunkPos,
        sources: &AcquireSources<'_, '_>,
        threads: usize,
    ) {
        self.retry_started(pos);
        let work = acquire(
            pos,
            sources.loads.as_deref().map(|loads| loads.0.clone()),
            ChunkGenerator::clone(&sources.generator),
            sources.saved(),
        );
        let pool = self.pool(threads);
        let work = THREADS.track(work);
        let places = &sources.places.0;
        let task = pool.spawn(places.run(Kind::Chunks, pool.thread_num(), work));
        self.tasks.insert(
            pos,
            Running {
                task,
                update: self.updates,
                asked: now(),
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
    pub(super) fn cancel_unwanted(&mut self, wanted: impl Fn(ChunkPos) -> bool) -> usize {
        let before = self.tasks.len();
        self.tasks.retain(|&pos, running| {
            let keep = wanted(pos);
            if !keep {
                running.ended(pos, Ending::GivenUp, None);
                // Not in `retries`: it was being acquired again.
                self.failed_loads.remove(&pos);
            }
            keep
        });
        let cancelled = before - self.tasks.len();
        self.cancelled = self
            .cancelled
            .saturating_add(u64::try_from(cancelled).unwrap_or(u64::MAX));
        cancelled
    }

    /// The world database answered a load (found or not): if loads were failing, they work
    /// again (one `info`).
    pub(super) fn loads_answered(&mut self) {
        if self.loads_failing {
            info!(retried = self.load_retries, "chunk loads work again");
            self.loads_failing = false;
        }
    }

    /// Logs the burst once no task is left.
    pub(super) fn end_burst(&mut self) {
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
