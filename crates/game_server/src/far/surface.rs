//! What the server knows of the far view's tiles (ADR 0046): [`ServerSurface`].
//!
//! - **Revisions**: every tile has a current revision, 0 until an edit changes it. An edit
//!   that changes a block column's top marks the tile holding that column dirty at every level
//!   (four tiles: constant work per edit, never a sweep, INV-30); `far_edit_delay_ms` after it
//!   was first marked, a dirty tile's revision is bumped and its cached build dropped, so the
//!   streams holding it are sent the new build (edits within the delay coalesce).
//! - **Cache**: built tiles by tile, at one revision, at most `far_tile_cache`, the least
//!   recently used dropped first; a build finishing at an older revision than the tile's is
//!   thrown away.
//! - **Builds**: tasks on the far view's own pool (`far_build_threads`, never the chunk
//!   generation pool, whose FIFO would make the chunks around the players wait behind them;
//!   `build.rs`), started for the tiles the
//!   streams wait for, nearest first, within `far_builds_per_tick` and `far_max_build_tasks`,
//!   polled without waiting (`check_ready`). A build whose stored rows could not be read is
//!   tried again after `chunk_load_retry_ticks`, never cached without them.
//! - **Edited columns**: this run's tops of the block columns edits changed, by chunk column.
//!   Before a chunk column's first surface row of the run is written, its stored row is read
//!   (`ChunkLoads::load_surface` on the same pool), then the stored entries and this
//!   run's are merged into one `SurfaceWrite` per chunk column, in the tick's batch through
//!   `ChunkSaves::record_surface`, like the open sky's rows. This run's entries are kept for
//!   the run: a build reading the database before the batch commits still sees them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder};
use game_persistence::{ChunkLoads, ColumnKey, DbError, SurfaceAnswer, SurfaceEntry, SurfaceWrite};
use game_profiler::Pool;
use game_sim::{Tick, VoxelWorld};
use game_voxel::{
    BlockPos, BlockRegistry, Top,
    far::{MAX_TILE_LEVEL, MIN_TILE_LEVEL, TileKey},
};
use game_work::Kind;
use tokio::sync::Semaphore;

use super::FAR_THREAD_NAME;
use super::build::{BuildOutcome, Built, ColumnEntries, TileGenerator, build_tile};
use super::cache::TileCache;
use super::edits::{changed_columns, column_index, column_layers, column_top};
use super::rings::tile_columns;
use super::stream::TileReady;
use crate::world::{ServerSky, WorkPlaces};

/// The tile builds, for the profiler (the few reads of stored rows beside them are not counted).
static THREADS: Pool = Pool::new("far tile building");

/// The server's far view state: tile revisions, the cache of built tiles, the builds in
/// flight, the dirty tiles and this run's edited block columns.
#[derive(Component, Default)]
pub struct ServerSurface {
    /// Tiles at a revision above 0 (an edit changed them this run).
    revisions: BTreeMap<TileKey, u32>,
    cache: TileCache,
    /// One task per tile being built (`BTreeMap`: polled in a deterministic order). Dropping
    /// one cancels it.
    builds: BTreeMap<TileKey, Task<BuildOutcome>>,
    /// Tiles whose build failed (a bug): never built again until an edit changes them.
    failed: BTreeSet<TileKey>,
    /// Tiles whose stored rows could not be read, with the tick it failed at.
    backing_off: BTreeMap<TileKey, Tick>,
    /// Dirty tiles in the order they were first marked, with that tick, and the same set.
    dirty: VecDeque<(TileKey, Tick)>,
    dirty_set: BTreeSet<TileKey>,
    /// This run's edited block columns, by chunk column.
    columns: BTreeMap<(i32, i32), EditedColumn>,
    /// Chunk columns whose row must be written (their entries changed since the last write).
    unwritten: BTreeSet<(i32, i32)>,
    /// Tiles whose revision was bumped since the streams were last told.
    bumped: Vec<TileKey>,
    /// Loads of stored rows are failing (one `warn` when it starts, one `info` when it ends).
    loads_failing: bool,
    /// An unreadable stored row was met (one `warn` per run).
    warned_unreadable: bool,
    /// A surface row the batch would refuse was dropped (one `warn` per run).
    warned_refused: bool,
    /// Tiles built and cached since start.
    pub built: u64,
    /// Builds thrown away: their tile changed revision while they ran.
    pub discarded: u64,
    /// Builds whose stored rows could not be read, each tried again later.
    pub build_retries: u64,
    /// Builds that failed for good (bugs).
    pub build_failures: u64,
    /// Tile revisions bumped by edits since start.
    pub revisions_bumped: u64,
    /// The far view's own pool, built at its first task. Last field: the tasks above are
    /// dropped (cancelled) first, then the pool's `Drop` joins its threads.
    pool: Option<FarPool>,
}

/// The far view's pool, and a permit for each of its threads (`build.rs`).
struct FarPool {
    tasks: TaskPool,
    turns: Arc<Semaphore>,
}

/// One chunk column's edited block columns: this run's tops, and its stored row.
struct EditedColumn {
    /// This run's tops, by block column index (`x + 32 z`).
    entries: BTreeMap<u16, Top>,
    row: Row,
}

/// What the server knows of a chunk column's stored surface row.
enum Row {
    /// Not read yet.
    Unknown,
    /// Being read on the generation pool.
    Loading(Task<SurfaceAnswer>),
    /// Read (or written this run): its entries, by block column index.
    Known(BTreeMap<u16, Top>),
    /// The read failed for a passing reason at this tick: read again later.
    Retry(Tick),
}

/// Ticks from `then` to `now` (wrapping tick arithmetic).
fn ticks_since(now: Tick, then: Tick) -> u32 {
    now.0.wrapping_sub(then.0)
}

impl ServerSurface {
    /// Tile `key`'s current revision.
    #[must_use]
    pub fn revision(&self, key: TileKey) -> u32 {
        self.revisions.get(&key).copied().unwrap_or(0)
    }

    /// Tiles cached.
    #[must_use]
    pub fn cached_len(&self) -> usize {
        self.cache.len()
    }

    /// Builds in flight.
    #[must_use]
    pub fn builds_len(&self) -> usize {
        self.builds.len()
    }

    /// Tiles waiting for their edit delay.
    #[must_use]
    pub fn dirty_len(&self) -> usize {
        self.dirty_set.len()
    }

    /// Chunk columns edited this run.
    #[must_use]
    pub fn edited_columns(&self) -> usize {
        self.columns.len()
    }

    /// This run's top of block column `(x, z)`, if an edit changed it.
    #[must_use]
    pub fn edited_top(&self, x: i32, z: i32) -> Option<Top> {
        let (column, index) = column_index(x, z);
        self.columns.get(&column)?.entries.get(&index).copied()
    }

    /// Where tile `key` stands for a client holding it at `held` (`TileStream::next_tiles`):
    /// a cache hit counts as a use.
    pub(crate) fn lookup(&mut self, key: TileKey, held: Option<u32>) -> TileReady {
        let revision = self.revision(key);
        if held == Some(revision) {
            return TileReady::Held;
        }
        if self.failed.contains(&key) {
            return TileReady::Missing;
        }
        match self.cache.get(key) {
            Some((built, payload)) if built == revision => TileReady::Ready(built, payload),
            Some(_) | None => TileReady::Pending,
        }
    }

    /// Whether tile `key`, held by a client at `held`, must be built: not held, not cached at
    /// its current revision, not being built, not failed, not backing off.
    pub(crate) fn needs_build(&self, key: TileKey, held: Option<u32>) -> bool {
        let revision = self.revision(key);
        held != Some(revision)
            && self.cache.revision(key) != Some(revision)
            && !self.builds.contains_key(&key)
            && !self.failed.contains(&key)
            && !self.backing_off.contains_key(&key)
    }

    /// Threads of the far view's pool, once built (at its first task).
    pub fn threads(&self) -> Option<usize> {
        self.pool.as_ref().map(|pool| pool.tasks.thread_num())
    }

    /// Starts building `key` at its current revision on the far view's pool (built with
    /// `threads` threads at the first task), with this run's edited entries of its chunk
    /// columns copied into the task. It runs while it has one of the process's `places`.
    pub(crate) fn start_build(
        &mut self,
        key: TileKey,
        threads: usize,
        places: &WorkPlaces,
        generator: &TileGenerator,
        loads: Option<ChunkLoads>,
    ) {
        let revision = self.revision(key);
        let run = self.run_entries(key);
        let FarPool { tasks: pool, turns } = far_pool(&mut self.pool, threads);
        let generator = TileGenerator::clone(generator);
        let work = build_tile(key, revision, generator, loads, run, Arc::clone(turns));
        let work = THREADS.track(work);
        let task = pool.spawn(places.0.run(Kind::FarTiles, pool.thread_num(), work));
        self.builds.insert(key, task);
    }

    /// This run's edited entries of `key`'s chunk columns (at most 256 chunk columns: one
    /// range per row of them).
    fn run_entries(&self, key: TileKey) -> ColumnEntries {
        let ((x0, z0), (x1, z1)) = tile_columns(key);
        (x0..=x1)
            .flat_map(|x| self.columns.range((x, z0)..=(x, z1)))
            .filter(|(_, column)| !column.entries.is_empty())
            .map(|(&column, edited)| {
                (
                    column,
                    edited.entries.iter().map(|(&i, &top)| (i, top)).collect(),
                )
            })
            .collect()
    }

    /// Polls every build (never waits): a finished one is cached when still at its tile's
    /// revision (at most `capacity` tiles), thrown away otherwise; a failed read backs off from
    /// `now`.
    pub(crate) fn collect_builds(&mut self, capacity: usize, now: Tick) {
        let keys: Vec<TileKey> = self.builds.keys().copied().collect();
        for key in keys {
            // Polled once; a finished task must not be polled again: removed below.
            let Some(outcome) = self.builds.get_mut(&key).and_then(check_ready) else {
                continue;
            };
            self.builds.remove(&key);
            self.integrate(outcome, capacity, now);
        }
    }

    fn integrate(&mut self, outcome: BuildOutcome, capacity: usize, now: Tick) {
        let BuildOutcome {
            key,
            revision,
            built,
        } = outcome;
        match built {
            Built::Tile {
                payload,
                unreadable,
            } => {
                self.loads_answered();
                if let Some(error) = unreadable {
                    self.warn_unreadable(&error);
                }
                if revision != self.revision(key) {
                    self.discarded = self.discarded.saturating_add(1);
                    return;
                }
                self.built = self.built.saturating_add(1);
                self.cache.insert(key, revision, payload, capacity);
            }
            Built::Retry(error) => {
                if self.loads_failing {
                    debug!(?key, %error, "far view tile: stored rows unreadable for now");
                } else {
                    warn!(
                        ?key,
                        %error,
                        "far view tiles: stored surface rows cannot be read for now; each tile \
                         is built again later"
                    );
                    self.loads_failing = true;
                }
                self.build_retries = self.build_retries.saturating_add(1);
                self.backing_off.insert(key, now);
            }
            Built::Failed(error) => {
                error!(?key, %error, "far view tile build failed: tile never sent this run");
                self.build_failures = self.build_failures.saturating_add(1);
                self.failed.insert(key);
            }
        }
    }

    /// Ends the back-offs at least `retry_ticks` old at `now`. Bounded by the tiles backing
    /// off (at most the builds a few ticks start).
    pub(crate) fn expire_back_offs(&mut self, now: Tick, retry_ticks: u32) {
        self.backing_off
            .retain(|_, &mut failed| ticks_since(now, failed) < retry_ticks);
    }

    fn loads_answered(&mut self) {
        if self.loads_failing {
            info!("far view tiles: stored surface rows can be read again");
            self.loads_failing = false;
        }
    }

    fn warn_unreadable(&mut self, error: &str) {
        if self.warned_unreadable {
            debug!(%error, "far view: unreadable stored surface row ignored");
        } else {
            warn!(
                %error,
                "far view: a stored surface row is unreadable: its tiles are built without the \
                 stored edits (restore a backup of the world to get them back)"
            );
            self.warned_unreadable = true;
        }
    }

    /// The frame changed `cells` in `world`: each block column whose top is no higher than
    /// its highest change gets that top ([`column_top`]), and the tiles holding it are marked dirty
    /// at `now` unless this run already knew it. What is not seen from afar, changed over untouched
    /// land, so writes the generated top once. Bounded by
    /// the frame's changes: one look at the layers of each changed chunk column, one walk down its
    /// cells per changed block column, four tiles per changed top.
    pub(crate) fn cells_changed(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        sky: &ServerSky,
        cells: impl IntoIterator<Item = BlockPos>,
        now: Tick,
    ) {
        let mut layers = BTreeMap::new();
        for ((x, z), highest_changed) in changed_columns(cells) {
            let (column, _) = column_index(x, z);
            let layers = layers
                .entry(column)
                .or_insert_with(|| column_layers(world, registry, sky, column));
            let Some(top) = column_top(layers, registry, x, z) else {
                continue;
            };
            // Every cell above the highest change is as it was: so is the top.
            if i32::from(top.height) > highest_changed {
                continue;
            }
            self.set_top(x, z, top, now);
        }
    }

    /// Block column `(x, z)`'s top is `top` this run: kept, its chunk column's row to write,
    /// and its tiles dirty from `now` (unless it already had that top).
    pub(crate) fn set_top(&mut self, x: i32, z: i32, top: Top, now: Tick) {
        let (column, index) = column_index(x, z);
        let edited = self.columns.entry(column).or_insert_with(|| EditedColumn {
            entries: BTreeMap::new(),
            row: Row::Unknown,
        });
        if edited.entries.insert(index, top) == Some(top) {
            return;
        }
        self.unwritten.insert(column);
        for level in MIN_TILE_LEVEL..=MAX_TILE_LEVEL {
            if let Some(key) = TileKey::containing(level, x, z)
                && self.dirty_set.insert(key)
            {
                self.dirty.push_back((key, now));
            }
        }
    }

    /// Forgets this run's edited chunk columns whose latest entries are written and whose row
    /// the world database confirmed (`unconfirmed` answers whether a chunk column's row is not
    /// confirmed yet): a later build, or a later edit's read of the stored row, then reads it
    /// from the database, so memory follows the edits not yet on disk, never the run's whole
    /// history (review of L4/L5). A builder's task in flight already holds its copy. One pass
    /// over the columns held, which are only those still waiting for the disk.
    pub(crate) fn release_written(&mut self, unconfirmed: impl Fn(ColumnKey) -> bool) {
        let unwritten = &self.unwritten;
        self.columns.retain(|&(x, z), edited| {
            unwritten.contains(&(x, z))
                || !matches!(edited.row, Row::Known(_))
                || ColumnKey::main(x, z).is_some_and(&unconfirmed)
        });
    }

    /// Whether a chunk column waiting to be written has its stored row still unread.
    #[cfg(test)]
    pub(crate) fn wants_row_reads(&self) -> bool {
        self.unwritten.iter().any(|column| {
            self.columns
                .get(column)
                .is_some_and(|edited| matches!(edited.row, Row::Unknown))
        })
    }

    /// One tick of the stored rows of the chunk columns to write: without a world database
    /// (`database` false) a row is empty; otherwise an unread row is read on the far view's
    /// pool (built with `threads` threads at its first task) from
    /// `loads` (without both, nothing is read and nothing written: never a row over a stored
    /// one unseen), a finished read is taken, an unreadable row (`Corrupt`) counts as empty
    /// (one `warn`: this run's entries replace it), a failed read is tried again `retry_ticks`
    /// later. Bounded by the chunk columns waiting.
    pub(crate) fn advance_rows(
        &mut self,
        database: bool,
        loads: Option<&ChunkLoads>,
        threads: usize,
        now: Tick,
        retry_ticks: u32,
        max_loads: usize,
    ) {
        let waiting: Vec<(i32, i32)> = self.unwritten.iter().copied().collect();
        let mut unreadable = None;
        // Row reads share the world database's load queue with chunk acquires and joins
        // (review of L4/L5): at most `max_loads` in flight.
        let mut loading = self
            .columns
            .values()
            .filter(|edited| matches!(edited.row, Row::Loading(_)))
            .count();
        for column in waiting {
            let Self { columns, pool, .. } = self;
            let Some(edited) = columns.get_mut(&column) else {
                continue;
            };
            let next = match &mut edited.row {
                Row::Known(_) => None,
                Row::Unknown if !database => Some(Row::Known(BTreeMap::new())),
                Row::Unknown if loading >= max_loads => None,
                Row::Unknown => loads.map(|loads| {
                    loading += 1;
                    let loads = loads.clone();
                    let (x, z) = column;
                    Row::Loading(
                        far_pool(pool, threads)
                            .tasks
                            .spawn(async move { loads.load_surface((x, z), (x, z)).await }),
                    )
                }),
                Row::Loading(task) => check_ready(task).map(|answer| match answer {
                    Ok(rows) => {
                        let key = ColumnKey::main(column.0, column.1);
                        Row::Known(
                            rows.into_iter()
                                .filter(|(row, _)| Some(*row) == key)
                                .flat_map(|(_, entries)| entries)
                                .map(|entry| (entry.index, entry.top))
                                .collect(),
                        )
                    }
                    Err(error @ DbError::Corrupt { .. }) => {
                        unreadable = Some(error.to_string());
                        Row::Known(BTreeMap::new())
                    }
                    Err(error) => {
                        debug!(?column, %error, "far view: surface row read failed: retried");
                        Row::Retry(now)
                    }
                }),
                Row::Retry(failed) => {
                    (ticks_since(now, *failed) >= retry_ticks).then_some(Row::Unknown)
                }
            };
            if let Some(row) = next {
                edited.row = row;
            }
        }
        if let Some(error) = unreadable {
            if self.warned_unreadable {
                debug!(%error, "far view: unreadable stored surface row replaced");
            } else {
                warn!(
                    %error,
                    "far view: a stored surface row is unreadable: this run's edits replace it"
                );
                self.warned_unreadable = true;
            }
        }
    }

    /// The surface rows to write in this tick's batch: one per chunk column whose entries
    /// changed and whose stored row is known, its stored entries merged with this run's (this
    /// run's win). A write the batch would refuse (`SurfaceWrite::new`) is dropped with one
    /// `warn`, never sent: a refused batch halts every save.
    pub(crate) fn take_writes(&mut self) -> Vec<SurfaceWrite> {
        let mut writes = Vec::new();
        let waiting: Vec<(i32, i32)> = self.unwritten.iter().copied().collect();
        for column in waiting {
            let Some(edited) = self.columns.get_mut(&column) else {
                self.unwritten.remove(&column);
                continue;
            };
            let Row::Known(stored) = &mut edited.row else {
                continue;
            };
            self.unwritten.remove(&column);
            stored.extend(edited.entries.iter().map(|(&i, &top)| (i, top)));
            let entries: Vec<SurfaceEntry> = stored
                .iter()
                .map(|(&index, &top)| SurfaceEntry { index, top })
                .collect();
            let Some(key) = ColumnKey::main(column.0, column.1) else {
                continue;
            };
            match SurfaceWrite::new(key, entries) {
                Ok(write) => writes.push(write),
                Err(why) => {
                    if self.warned_refused {
                        debug!(?column, %why, "far view: surface row dropped");
                    } else {
                        warn!(
                            ?column,
                            %why,
                            "far view: a surface row the world database would refuse was \
                             dropped (its far tiles stay right this run)"
                        );
                        self.warned_refused = true;
                    }
                }
            }
        }
        writes
    }

    /// One tick of the edit delay: every tile dirty for at least `delay_ticks` at `now` gets
    /// its revision bumped and its cached build dropped (the streams holding it get the new
    /// build). Amortised constant: each dirty tile is popped once.
    pub(crate) fn age_dirty(&mut self, now: Tick, delay_ticks: u32) {
        while let Some(&(key, since)) = self.dirty.front() {
            if ticks_since(now, since) < delay_ticks {
                break;
            }
            self.dirty.pop_front();
            self.dirty_set.remove(&key);
            let revision = self.revisions.entry(key).or_insert(0);
            *revision = revision.wrapping_add(1);
            self.cache.remove(key);
            // A tile that failed may build now that it changed.
            self.failed.remove(&key);
            self.bumped.push(key);
            self.revisions_bumped = self.revisions_bumped.saturating_add(1);
        }
    }

    /// The tiles whose revision was bumped since the last call, for the streams.
    pub(crate) fn take_bumped(&mut self) -> Vec<TileKey> {
        std::mem::take(&mut self.bumped)
    }

    /// Caches `payload` as `key` at `revision` (tests).
    #[cfg(test)]
    pub(crate) fn cache_for_test(
        &mut self,
        key: TileKey,
        revision: u32,
        payload: std::sync::Arc<game_protocol::TilePayload>,
        capacity: usize,
    ) {
        self.cache.insert(key, revision, payload, capacity);
    }
}

#[cfg(test)]
mod tests;

/// The far view's pool in `slot`, built with `threads` threads (named [`FAR_THREAD_NAME`]) at
/// the first call. Its own, never the chunk generation pool (`DEFAULT_FAR_BUILD_THREADS`).
fn far_pool(slot: &mut Option<FarPool>, threads: usize) -> &FarPool {
    slot.get_or_insert_with(|| {
        let pool = TaskPoolBuilder::new()
            .num_threads(threads)
            .thread_name(FAR_THREAD_NAME.to_owned())
            .build();
        info!(threads = pool.thread_num(), "far view pool started");
        THREADS.set_threads(pool.thread_num());
        FarPool {
            turns: Arc::new(Semaphore::new(pool.thread_num())),
            tasks: pool,
        }
    })
}
