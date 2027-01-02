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
//!   starts a task for each and for the rest of its chunk column (a column the caps cut is
//!   finished first the next tick), within [`WorldLimits`]' per-tick and in-flight caps. A client never names a chunk (INV-18): its
//!   queue is the server's interest cylinder around its validated position.
//! - [`collect_generated`] (before `stream_chunks`): polls the tasks with `check_ready`
//!   (never blocks), resuming after the last chunk it loaded so that no finished task waits
//!   forever behind the per-tick cap, and loads at most that cap of results into `VoxelWorld`
//!   and `ChunkMessages`. A result never replaces a loaded chunk, so a stale task can never
//!   undo an edit. A generator that panics fails its chunk, not the server.
//!
//! Each task is an **acquire** (`acquire.rs`): it loads the chunk from the
//! world database first and generates it only when the database has never seen it, on the
//! same pool, under the same caps (`generation_*` count acquires). A saved chunk comes back
//! at its saved revision and is marked on disk (`ChunkSaves`); a generated one is marked
//! explored (the checkpoint scheduler gives it its first save); an unreadable
//! one is quarantined (never loaded this run, never generated over); a load that failed for
//! another reason is tried again after `chunk_load_retry_ticks`. After [`LOAD_ATTEMPTS`]
//! failures in a row the streams go on without the chunk
//! ([`ChunkGeneration::not_waited_for`]: they send in order, and would send nothing farther),
//! it is tried [`SKIPPED_RETRY_FACTOR`] times less often, and queued again once it loads.
//!
//! The generator is a pure function of the seed (ADR 0015): the same chunk comes out
//! identical whatever the order or the thread, which is what makes unloading unmodified
//! chunks safe (`unload.rs`).

mod generator;
mod limits;
mod progress;

use crate::realm::{InRealm, MainState as _, RealmBlocks, RealmChunk, Realms, keeps_open};
use game_persistence::RealmId;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use game_protocol::WorldToClient;
use game_sim::{Blocks, Tick, VoxelWorld};
use game_voxel::ChunkPos;

use super::acquire::{Acquire, Acquired, ChunkCells, SavedBlocks};
use super::block_data::{BlockData, LoadedData};
use super::block_fluid::{BlockFluids, LoadedFluids};
use super::block_work::{BlockWork, LoadedWork};
use super::sky::{ServerSky, SkyFacts};
use super::{
    ChunkMessages, ChunkResidency, ChunkSaves, RealmSaves, Retained, WorkPlaces, WorldClock,
    WorldDatabase, WorldLimits, WorldLoads,
};
use crate::mechanisms::{ArrivesIn, BlockUpdates, Bounded, MechanismLimits, TimedArrival};
use crate::round_robin::round_robin;
use crate::schedule::ServerSet;
use crate::streaming::{ChunkStream, GenerationScan};

pub(crate) use generator::generate;
pub use generator::{BlockBiomes, ChunkGenerator, GenerationError};
pub use limits::{
    ACQUIRE_UPDATE_BUCKETS, AUTO_GENERATION_THREADS, DEFAULT_GENERATION_MAX_TASKS,
    DEFAULT_GENERATION_RESULTS_PER_TICK, DEFAULT_GENERATION_TASKS_PER_TICK,
    DEFAULT_LOAD_RETRY_TICKS, GENERATION_THREAD_NAME, LOOKUP_WAIT_BUCKETS,
    MAX_GENERATION_MAX_TASKS, MAX_GENERATION_RESULTS_PER_TICK, MAX_GENERATION_TASKS_PER_TICK,
    MAX_GENERATION_THREADS, MAX_LOAD_RETRY_TICKS, auto_generation_threads,
    integrated_generation_threads,
};
pub(crate) use limits::{LOAD_ATTEMPTS, SKIPPED_RETRY_FACTOR, lookup_wait_bucket};
pub use progress::ChunkGeneration;
use progress::Ending;

/// Entries of one client's send queue looked at per tick when picking chunks to generate
/// (`ClientChunks::next_to_generate`): bounded work per tick, whatever the interest radius.
const SCAN_PER_STREAM: usize = 1024;

/// A generation burst of at least this many chunks is logged at `info` (the others at
/// `debug`).
const INFO_BURST: u32 = 64;

pub(super) fn plugin(app: &mut App) {
    // A chunk unloads once all of it is saved.
    keeps_open::<RealmBlocks>(app.world_mut(), |blocks| !blocks.is_empty());
    app.init_resource::<ChunkGeneration>()
        .init_main::<BlockUpdates>()
        .init_resource::<MechanismLimits>()
        .init_resource::<WorkPlaces>()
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
                .run_if(crate::schedule::running),
        );
}

/// What the blocks of a loaded chunk keep, taken in: for mods, of the work they do alone, and of fluids.
type KeptByBlocks = (
    Option<&'static mut BlockData>,
    Option<&'static mut BlockWork>,
    Option<&'static mut BlockFluids>,
);

/// What an acquired chunk changes of its realm.
type ArrivalLand = (
    &'static mut RealmBlocks,
    &'static mut ChunkMessages,
    &'static mut BlockUpdates,
    &'static mut ServerSky,
    Option<&'static mut crate::lying::Lying>,
    Option<&'static mut crate::creatures::Creatures>,
    KeptByBlocks,
);

/// What tells which chunks of a realm are to be made, and makes them.
type GeneratedLand = (
    &'static RealmBlocks,
    &'static ChunkResidency,
    &'static ChunkGenerator,
);

/// Where acquires of any realm come from, beside its generator: the world database's loads and block ids
/// (absent in tests: chunks are then only generated, and every id is accepted).
#[derive(SystemParam)]
pub(crate) struct AcquireSources<'w> {
    loads: Option<Res<'w, WorldLoads>>,
    database: Option<Res<'w, WorldDatabase>>,
    saved: Option<Res<'w, WorldBlocks>>,
    clock: Option<Res<'w, WorldClock>>,
    /// What the client of the process leaves to the tasks (ADR 0089).
    places: Res<'w, WorkPlaces>,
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

/// The next chunk to generate of stream `of` that `taken` rejects, as [`spawn_generation`]'s
/// heap orders it.
fn next_of(
    of: usize,
    scans: &mut [(Entity, GenerationScan)],
    streams: &mut Streams<'_, '_>,
    mut taken: impl FnMut(RealmChunk) -> bool,
) -> Option<Reverse<Wanted>> {
    let (link, scan) = scans.get_mut(of)?;
    let (_, &InRealm(realm), mut stream) = streams.get_mut(*link).ok()?;
    let chunk = |pos| RealmChunk::new(realm, pos);
    let pos = (stream.chunks_mut()).next_to_generate(scan, |pos| taken(chunk(pos)))?;
    Some(Reverse((stream.chunks().rank(pos), chunk(pos), Some(of))))
}

/// The realms beside the main one where everybody has just come, and waits for all they see ([`ChunkStream::is_arriving`]).
fn arriving_realms(streams: &Streams<'_, '_>) -> BTreeSet<RealmId> {
    let mut arriving = BTreeMap::new();
    for (_, shown, stream) in streams.iter().filter(|(_, shown, _)| !shown.0.is_main()) {
        *arriving.entry(shown.0).or_insert(true) &= stream.is_arriving();
    }
    let arriving = arriving.into_iter().filter(|&(_, all)| all);
    arriving.map(|(realm, _)| realm).collect()
}

/// The links' streams, each with the realm its player is shown.
type Streams<'w, 's> = Query<'w, 's, (Entity, &'static InRealm, &'static mut ChunkStream)>;

/// A chunk to generate: its key in the send order of the stream that asks for it, which it
/// is, and that stream's place among the scans (`None`: a failed load tried again).
type Wanted = (u64, RealmChunk, Option<usize>);

/// Cancels the tasks no stream wants any more, then starts generation tasks for the chunks
/// the clients wait for: within the per-tick cap and the in-flight cap, first in the
/// interested players' send orders (nearest, favouring where they face), each with the rest of
/// its chunk column. All that one sees who comes to a realm is near: a quarter of the places at most is for such realms while
/// anybody else waits for a chunk.
pub(crate) fn spawn_generation(
    mut streams: Streams<'_, '_>,
    realms: Realms<'_, '_, GeneratedLand>,
    mut generation: ResMut<'_, ChunkGeneration>,
    limits: Res<'_, WorldLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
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
    for RealmChunk { realm, pos } in std::mem::take(&mut generation.recovered) {
        for (_, shown, mut stream) in &mut streams {
            if shown.0 == realm {
                stream.chunks_mut().queue_again(pos);
            }
        }
    }
    for RealmChunk { realm, pos } in saves.take_gone() {
        for (_, shown, mut stream) in &mut streams {
            if shown.0 == realm {
                stream.chunks_mut().ask_again(pos);
            }
        }
    }
    // At most `generation_max_tasks` tasks against each stream: bounded work.
    let retained: BTreeMap<RealmId, Retained<'_>> = (realms.numbers().iter())
        .filter_map(|&number| {
            let (_, residency, _) = realms.get(number)?;
            let shown = streams.iter().filter(|(_, realm, _)| realm.0 == number);
            let streams = shown.map(|(_, _, stream)| stream);
            Some((number, Retained::of(streams, residency.pinned_chunks())))
        })
        .collect();
    // None of a realm that closed.
    let wants = |chunk: RealmChunk| {
        (retained.get(&chunk.realm)).is_some_and(|retained| retained.wants(chunk.pos))
    };
    let cancelled = generation.cancel_unwanted(wants);
    if cancelled > 0 {
        debug!(
            cancelled,
            in_progress = generation.tasks.len(),
            total_cancelled = generation.cancelled,
            "chunk generation cancelled: no player wants these chunks any more"
        );
    }
    let threads = limits.generation_threads();
    let most = limits.tasks_per_tick().min(limits.max_tasks());
    let free = most.min(limits.max_tasks().saturating_sub(generation.tasks.len()));
    if free == 0 {
        return;
    }
    let handled = |generation: &ChunkGeneration, chunk: RealmChunk| {
        (realms.get(chunk.realm)).is_none_or(|(world, ..)| world.chunk(chunk.pos).is_some())
            || generation.in_progress(chunk)
            || generation.missing(chunk)
            || generation.load_failed(chunk)
            // Its last save is not confirmed: a load would read what was before it. A chunk
            // is unloaded once confirmed, but for when it left (`record_release`): the
            // streams ask for it again then (`take_gone`).
            || saves.of(chunk.realm).is_unconfirmed(chunk.pos)
    };
    // The streams' send orders merged: the first chunk of each, and the next one of a stream
    // only once its first is taken, so the work follows the tasks started, not the players
    // times the tasks. By the key of the stream's own order (`ClientChunks::rank`: the squared
    // distance, scaled down ahead of the player), comparable between streams, then by position
    // and link: deterministic. A chunk several clients wait for counts at its smallest key.
    let mut wanted: BinaryHeap<Reverse<Wanted>> = BinaryHeap::new();
    // The failed loads that are due: never through the streams, which pass them as handled.
    for chunk in generation.due_retries(free) {
        if wants(chunk) {
            let shown = streams
                .iter()
                .filter(|(_, realm, _)| realm.0 == chunk.realm);
            let ranks = shown.map(|(_, _, stream)| stream.chunks().rank(chunk.pos));
            wanted.push(Reverse((ranks.min().unwrap_or(u64::MAX), chunk, None)));
        } else {
            generation.forget_failures(chunk);
        }
    }
    let mut scans: Vec<(Entity, GenerationScan)> = streams
        .iter()
        .map(|(link, _, stream)| (link, stream.chunks().generation_scan(SCAN_PER_STREAM)))
        .collect();
    scans.sort_unstable_by_key(|&(link, _)| link);
    // Whole columns at a time: most of a chunk's cost is what the generator works out for its
    // whole column, and with many players apart its cache has forgotten the column by the time
    // the send order comes to its next layer. What the caps cut of the last column goes first.
    let mut rest = std::mem::take(&mut generation.rest);
    rest.retain(|&chunk| wants(chunk) && !handled(&generation, chunk));
    let mut picked: BTreeSet<RealmChunk> = BTreeSet::new();
    let mut columns: Vec<Vec<RealmChunk>> = Vec::new();
    let mut take = |mut column: Vec<RealmChunk>, picked: &mut BTreeSet<RealmChunk>| {
        let left = free.saturating_sub(picked.len());
        // One that never fits in the caps is not a column to finish: its next layer waits for
        // its place in the send order.
        let fits = column.len() <= most;
        let cut = column.split_off(left.min(column.len()));
        picked.extend(&column);
        columns.push(column);
        if fits { cut } else { Vec::new() }
    };
    generation.rest = take(rest, &mut picked);
    for of in 0..scans.len() {
        let next = next_of(of, &mut scans, &mut streams, |at| {
            picked.contains(&at) || handled(&generation, at)
        });
        let link = scans.get(of).map(|&(link, _)| link);
        if next.is_none()
            && let Some((_, _, mut stream)) = link.and_then(|link| streams.get_mut(link).ok())
            && stream.is_arriving()
        {
            stream.has_arrived();
        }
        wanted.extend(next);
    }
    // What arrivals may have while others wait, then what they wait for meanwhile.
    let arriving = arriving_realms(&streams);
    let on_their_way = generation.tasks.keys().chain(&picked);
    let theirs = on_their_way.filter(|chunk| arriving.contains(&chunk.realm));
    let mut share = (limits.max_tasks() / 4)
        .max(1)
        .saturating_sub(theirs.count());
    let mut others_wait = true;
    let mut held_back = Vec::new();
    while picked.len() < free {
        let Some(Reverse(next)) = wanted.pop() else {
            if held_back.is_empty() {
                break;
            }
            others_wait = false;
            wanted.extend(held_back.drain(..));
            continue;
        };
        let (_, chunk, of) = next;
        let arrives = others_wait && arriving.contains(&chunk.realm);
        if arrives && share == 0 {
            held_back.push(Reverse(next));
            continue;
        }
        let before = picked.len();
        let taken = |at: RealmChunk| picked.contains(&at) || handled(&generation, at);
        // Already picked: another client's, or in the column of a nearer chunk.
        let column = (!picked.contains(&chunk)).then(|| {
            let mut column = vec![chunk];
            let link = of.and_then(|of| scans.get(of)).map(|&(link, _)| link);
            if let Some((_, _, stream)) = link.and_then(|link| streams.get(link).ok()) {
                let at = |pos| RealmChunk::new(chunk.realm, pos);
                let layers = (stream.chunks()).column_to_generate(chunk.pos, |pos| taken(at(pos)));
                column.extend(layers.into_iter().map(at));
            }
            column
        });
        if let Some(column) = column {
            generation.rest = take(column, &mut picked);
        }
        if arrives {
            share = share.saturating_sub(picked.len() - before);
        }
        if let Some(of) = of {
            wanted.extend(next_of(of, &mut scans, &mut streams, |at| {
                picked.contains(&at) || handled(&generation, at)
            }));
        }
    }
    // A layer of each column in turn, so that the pool's threads work out different columns
    // instead of the same one side by side.
    for layer in 0..columns.iter().map(Vec::len).max().unwrap_or(0) {
        for &chunk in columns.iter().filter_map(|column| column.get(layer)) {
            if let Some((_, _, generator)) = realms.get(chunk.realm) {
                generation.start(chunk, generator, &sources, threads);
            }
        }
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
    mut realms: Realms<'_, '_, ArrivalLand>,
    limits: Res<'_, WorldLimits>,
    mechanisms: Res<'_, MechanismLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    tick: Res<'_, Tick>,
    blocks: Option<Res<'_, Blocks>>,
) {
    let cap = limits.results_per_tick();
    let waiting_borders = mechanisms.clamped().flow.waiting;
    let generation = &mut *generation;
    generation.updates = generation.updates.wrapping_add(1);
    let order: Vec<RealmChunk> =
        round_robin(&generation.tasks, generation.collect_cursor).collect();
    let mut done = Vec::new();
    for chunk in order {
        if done.len() >= cap {
            break;
        }
        // Polls once; a finished task must not be polled again: removed below.
        if let Some(acquired) = generation
            .tasks
            .get_mut(&chunk)
            .and_then(|running| check_ready(&mut running.task))
        {
            done.push((chunk, acquired));
            generation.collect_cursor = Some(chunk);
        }
    }
    if done.is_empty() {
        return;
    }
    let blocks = blocks.as_deref();
    let mut touched = BTreeSet::new();
    for (at, acquire) in done {
        if let Some(running) = generation.tasks.remove(&at) {
            let ending = if acquire.has_chunk() {
                Ending::InTheWorld
            } else {
                Ending::Failed
            };
            running.ended(at, ending, Some(&acquire));
            // 1 for an acquire started in the previous update (no update added).
            let updates = generation.updates.wrapping_sub(running.update);
            let bucket = usize::try_from(updates.saturating_sub(1))
                .unwrap_or(usize::MAX)
                .min(ACQUIRE_UPDATE_BUCKETS - 1);
            if let Some(count) = generation.acquire_updates.get_mut(bucket) {
                *count = count.saturating_add(1);
            }
        }
        let Acquire {
            outcome,
            elapsed,
            lookup_wait,
            ..
        } = acquire;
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
        if !matches!(outcome, Acquired::Retry(_)) {
            generation.load_settled(at);
        }
        let RealmChunk { realm, pos } = at;
        // One that closed meanwhile has no use for it.
        let Some((mut world, mut messages, mut updates, mut sky, lying, creatures, kept)) =
            realms.get_mut(realm)
        else {
            continue;
        };
        touched.insert(realm);
        let mut saves = saves.of_mut(realm);
        if world.chunk(pos).is_some() {
            // Never: a task starts only for a chunk not loaded, and only it loads the chunk.
            // Keep the loaded one: it may hold edits.
            error!(chunk = ?at, "generated chunk already loaded: result dropped");
            continue;
        }
        match outcome {
            Acquired::Generated {
                chunk,
                message,
                owes,
                sky: facts,
            } => {
                integrate(&mut world, &mut messages, pos, chunk, message);
                if let Some(mut lying) = lying {
                    lying.arrived(pos);
                }
                if let Some(mut creatures) = creatures {
                    creatures.arrived(pos);
                }
                arrived_under(&mut sky, blocks, &world, &mut messages, (pos, facts));
                updates.chunk_arrived(
                    pos,
                    &owes,
                    ArrivesIn {
                        world: &world,
                        revision: &|at| messages.revision(at),
                        waiting_borders,
                        now: *tick,
                    },
                    |pos| generation.missing(RealmChunk::new(realm, pos)),
                );
                // Explored: the checkpoint scheduler gives it its first save, so a later
                // generator cannot change what the players saw.
                saves.mark_explored(pos);
                save_arrival(
                    &mut saves,
                    pos,
                    owes.timed,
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
                data,
                work,
                held,
                owes,
                sky: facts,
            } => {
                integrate(&mut world, &mut messages, pos, chunk, message);
                keep(kept, blocks, &world, (pos, data, work, held), &mut saves);
                if let Some(mut lying) = lying {
                    lying.arrived(pos);
                }
                if let Some(mut creatures) = creatures {
                    creatures.arrived(pos);
                }
                arrived_under(&mut sky, blocks, &world, &mut messages, (pos, facts));
                updates.chunk_arrived(
                    pos,
                    &owes,
                    ArrivesIn {
                        world: &world,
                        revision: &|at| messages.revision(at),
                        waiting_borders,
                        now: *tick,
                    },
                    |pos| generation.missing(RealmChunk::new(realm, pos)),
                );
                // Its checkpoint is on disk: its next edit needs none (until its journal is long).
                // Its rows' age counts from now, whatever tick the resource saw last.
                saves.set_now(*tick);
                saves.mark_on_disk(pos, journal_rows);
                save_arrival(
                    &mut saves,
                    pos,
                    owes.timed,
                    limits.checkpoint_edits(),
                    *tick,
                );
                generation.loads_answered();
                generation.loaded = generation.loaded.saturating_add(1);
            }
            Acquired::Failed(error) => {
                error!(chunk = ?at, %error, "chunk generation failed: chunk never loaded");
                generation.failed.insert(at);
            }
            Acquired::Quarantined(error) => {
                // Never generated over: that would replace a saved chunk with fresh terrain.
                error!(
                    chunk = ?at,
                    %error,
                    "saved chunk unreadable: quarantined, never loaded this run (restore a \
                     backup of the world)"
                );
                generation.failed.insert(at);
                generation.quarantined = generation.quarantined.saturating_add(1);
            }
            Acquired::Retry(error) => {
                // One `warn` per outage, not per chunk (a dead database would fail every
                // acquire the players' moves start), and none more for a skipped chunk, whose
                // failures alone say nothing of the database.
                let failures = generation.retry_later(at, limits.load_retry_ticks());
                if failures == LOAD_ATTEMPTS && !generation.skipping {
                    warn!(
                        chunk = ?at,
                        %error,
                        "a chunk does not load after several attempts: the players around it \
                         get the others without it, and it is tried again less often"
                    );
                    generation.skipping = true;
                } else if failures >= LOAD_ATTEMPTS || generation.loads_failing {
                    debug!(chunk = ?at, %error, failures, "chunk load failed: tried again later");
                } else {
                    warn!(chunk = ?at, %error, "chunk loads are failing: each is tried again later");
                    generation.loads_failing = true;
                }
                generation.load_retries = generation.load_retries.saturating_add(1);
            }
        }
    }
    // Those of the chunks time changed before they came, in the batch that says how.
    for realm in touched {
        if let Some((_, _, _, mut sky, ..)) = realms.get_mut(realm) {
            saves.of_mut(realm).record_sky(sky.take_rows());
        }
    }
}

/// What time did of the chunk `pos`, just put into the world, before it came is saved:
/// `saves` knows whether it is on disk.
pub(super) fn save_arrival(
    saves: &mut RealmSaves<'_>,
    pos: ChunkPos,
    arrival: TimedArrival,
    checkpoint_edits: usize,
    now: Tick,
) {
    saves.record_arrival(pos, &arrival.edits, checkpoint_edits, now);
    if arrival.was_away {
        saves.record_release(pos, None);
    }
    saves.record_timed(arrival.rows);
}

/// Gives what was `kept` of the blocks of a chunk, just put into `world`, to those that keep it, by the world's
/// registry (none in the tests that keep nothing).
fn keep(
    (data, work, fluids): <KeptByBlocks as QueryData>::Item<'_, '_>,
    blocks: Option<&Blocks>,
    world: &VoxelWorld,
    (pos, stored, worked, held): (ChunkPos, LoadedData, LoadedWork, LoadedFluids),
    saves: &mut RealmSaves<'_>,
) {
    let Some(blocks) = blocks else {
        return;
    };
    if let Some(mut data) = data {
        data.arrived(pos, stored, world, blocks, saves);
    }
    if let Some(mut work) = work {
        work.arrived(pos, worked, world, blocks, saves);
    }
    if let Some(mut fluids) = fluids {
        fluids.arrived(pos, held, world, blocks, saves);
    }
}

/// Tells the `sky` of a realm that the chunk `pos`, just put into its `world`, arrived with `facts`. Its blockers are
/// computed here when the acquire had no registry (tests; without one either, no blocker).
fn arrived_under(
    sky: &mut ServerSky,
    blocks: Option<&Blocks>,
    world: &VoxelWorld,
    messages: &mut ChunkMessages,
    (pos, facts): (ChunkPos, SkyFacts),
) {
    let blockers = facts.blockers.unwrap_or_else(|| {
        blocks.map_or(game_voxel::chunk::ColumnMask::EMPTY, |blocks| {
            world_blockers(world, &blocks.0, pos)
        })
    });
    sky.integrate(pos, blockers, facts, messages);
}

/// The blocker columns of loaded chunk `pos` (`ColumnMask::EMPTY` when it is not loaded).
pub(crate) fn world_blockers(
    world: &VoxelWorld,
    registry: &game_voxel::BlockRegistry,
    pos: ChunkPos,
) -> game_voxel::chunk::ColumnMask {
    world
        .chunk(pos)
        .map_or(game_voxel::chunk::ColumnMask::EMPTY, |chunk| {
            game_voxel::light::blocker_columns(
                chunk,
                world.second_layer(pos).map(|l| &**l),
                registry,
            )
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

/// The world's registry shared with the acquire tasks (a saved chunk's ids and
/// mixed cells are checked against it, off the tick). Inserted with `Blocks` by
/// `insert_world_registry`; without it (tests), a saved chunk may hold anything.
#[derive(Resource, Clone, Debug)]
pub struct WorldBlocks(pub SavedBlocks);
