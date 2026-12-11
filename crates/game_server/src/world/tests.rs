//! The spawn area, then the on-demand pipeline on a headless app: the world's systems, plain
//! entities holding a `ChunkStream` (what `session.rs` puts on a connected link), and a
//! manual `Tick`. `stream_chunks` is not run: the streams' queues stay as set.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use game_sim::Tick;
use game_voxel::{BlockId, LocalPos};

use super::*;
use crate::streaming::{ChunkStream, Interest, StreamingLimits, distance_squared};

mod fill;
mod lifecycle;

fn generator() -> WorldGenerator {
    let registry = game_content::load_core_pack(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_MANIFEST,
        game_content::test_support::CORE_BLOCK_FILES,
    )
    .unwrap();
    let worldgen = game_content::load_worldgen(
        include_str!("../../../../content/core/worldgen.ron"),
        &registry,
    )
    .unwrap();
    WorldGenerator::new(7, &worldgen, &registry).unwrap()
}

fn decode(message: &WorldToClient) -> ChunkStorage {
    let WorldToClient::ChunkData { payload, .. } = message else {
        panic!("only ChunkData is cached: {message:?}");
    };
    match payload {
        ChunkPayload::Uniform(block) => ChunkStorage::Uniform(*block),
        ChunkPayload::Encoded(bytes) => ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap(),
    }
}

#[test]
fn spawn_stands_on_the_generated_surface() {
    let world = ServerWorld::new(generator(), 1).unwrap();
    let feet = world.spawn.0.block();
    assert_eq!((feet.x, feet.z), SPAWN_COLUMN);
    assert_eq!(world.voxels.block(feet), Some(BlockId::AIR));
    let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
    let ground = world.voxels.block(below);
    assert!(
        ground.is_some_and(|b| b != BlockId::AIR),
        "spawn on {ground:?}"
    );
}

#[test]
fn spawn_area_is_generated_cached_and_pinned() {
    let generator = generator();
    let reference = generator.generate_chunk(ChunkPos::new(0, 0, 0));
    let world = ServerWorld::new(generator, 2).unwrap();
    let centre = world.spawn.0.block().chunk();
    let area = spawn_area(centre, 2);
    // 13 columns (dx² + dz² <= 4) of 5 layers.
    assert_eq!(area.len(), 13 * 5);
    assert_eq!(world.voxels.chunk_positions().collect::<Vec<_>>(), area);
    assert_eq!(world.messages.0.keys().copied().collect::<Vec<_>>(), area);
    assert_eq!(world.spawn_area.iter().copied().collect::<Vec<_>>(), area);
    let (mut uniform, mut encoded) = (0, 0);
    for (&pos, message) in &world.messages.0 {
        let WorldToClient::ChunkData {
            pos: key,
            revision,
            payload,
        } = message
        else {
            panic!("{message:?}");
        };
        assert_eq!((*key, *revision), (pos, ChunkRevision(0)));
        match payload {
            ChunkPayload::Uniform(_) => uniform += 1,
            ChunkPayload::Encoded(_) => encoded += 1,
        }
        assert_eq!(Some(&decode(message)), world.voxels.chunk(pos), "{pos:?}");
    }
    assert!(
        uniform > 0 && encoded > 0,
        "{uniform} uniform, {encoded} encoded"
    );
    if let Some(chunk) = world.voxels.chunk(ChunkPos::new(0, 0, 0)) {
        assert_eq!(chunk, &reference, "the generator's chunk");
    }
}

#[test]
fn spawn_area_shape_and_bounds() {
    assert_eq!(
        spawn_area(ChunkPos::new(5, 0, 5), 0),
        [ChunkPos::new(5, 0, 5)]
    );
    assert!(spawn_area(ChunkPos::new(0, 0, 0), -1).is_empty());
    // Clipped to the world: no layer above 15, no column past 1023.
    let corner = spawn_area(ChunkPos::new(1023, 15, 1023), 2);
    assert!(corner.iter().all(|p| p.is_in_world()));
    assert_eq!(
        corner.len(),
        6 * 3,
        "the 6 columns of the quarter disc, 3 layers"
    );
    // A radius over the ceiling is the ceiling.
    assert_eq!(
        spawn_area(ChunkPos::new(0, 0, 0), 1000),
        spawn_area(ChunkPos::new(0, 0, 0), MAX_SPAWN_PREGEN_RADIUS)
    );
}

/// Longest a gated generation call waits for its gate.
const GATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Opens on drop: a failed test never leaves pool threads blocked.
struct Gate(Arc<AtomicBool>);

impl Gate {
    fn open(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.open();
    }
}

/// A generator that waits for the gate, records each call, and returns a recognisable
/// uniform chunk (the block id is the chunk's x, plus 1).
fn gated() -> (ChunkGenerator, Gate, Arc<Mutex<Vec<ChunkPos>>>) {
    let open = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let generator = ChunkGenerator::from_fn({
        let (open, calls) = (Arc::clone(&open), Arc::clone(&calls));
        move |pos: ChunkPos| {
            // Bounded: if a task ever ran inline (a single-threaded pool), the tick that
            // spawned it returns late and the test fails instead of hanging.
            let deadline = Instant::now() + GATE_TIMEOUT;
            while !open.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            calls.lock().unwrap().push(pos);
            ChunkStorage::Uniform(BlockId(u16::try_from(pos.x.rem_euclid(1000)).unwrap() + 1))
        }
    });
    (generator, Gate(open), calls)
}

fn app(generator: ChunkGenerator, limits: WorldLimits) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin))
        .insert_resource(limits)
        .insert_resource(generator)
        .init_resource::<VoxelWorld>()
        .init_resource::<ChunkMessages>()
        .init_resource::<Tick>();
    app
}

const SMALL: Interest = match Interest::new(2, 1) {
    Some(interest) => interest,
    None => panic!("valid"),
};

/// A client stream centred on `centre`, as `stream_chunks` leaves it.
fn add_stream(app: &mut App, interest: Interest, centre: ChunkPos) -> Entity {
    let mut stream = ChunkStream::new(&StreamingLimits {
        interest,
        ..StreamingLimits::default()
    });
    stream.chunks_mut().set_centre(centre);
    app.world_mut().spawn(stream).id()
}

fn move_stream(app: &mut App, stream: Entity, centre: ChunkPos) {
    app.world_mut()
        .get_mut::<ChunkStream>(stream)
        .unwrap()
        .chunks_mut()
        .set_centre(centre);
}

/// One server frame: the tick advances, then the systems run.
fn tick(app: &mut App) {
    app.world_mut().resource_mut::<Tick>().0 += 1;
    app.update();
}

fn loaded(app: &App) -> Vec<ChunkPos> {
    app.world()
        .resource::<VoxelWorld>()
        .chunk_positions()
        .collect()
}

fn in_progress(app: &App) -> usize {
    app.world().resource::<ChunkGeneration>().in_progress_len()
}

/// Ticks until `done`, with a wall-clock deadline (generation runs on other threads).
fn tick_until(app: &mut App, mut done: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(app) {
        assert!(Instant::now() < deadline, "not reached in time");
        tick(app);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// INV-09: generation runs in tasks. While every task is blocked, ticks go on, the caps
/// hold, and nothing is loaded; once they finish, results are loaded at the per-tick cap.
#[test]
fn ticks_go_on_while_generation_is_pending_and_caps_hold() {
    let (generator, gate, calls) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 4,
        generation_max_tasks: 10,
        generation_results_per_tick: 3,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    let origin = ChunkPos::new(0, 0, 0);
    add_stream(&mut app, SMALL, origin);
    let wanted = SMALL.wanted(origin);
    assert!(wanted.len() > 10);

    let mut previous = 0;
    for frame in 1..=30 {
        let started = Instant::now();
        tick(&mut app);
        assert!(
            started.elapsed() < GATE_TIMEOUT,
            "a tick waited for generation (is the `multi_threaded` feature of bevy on?)"
        );
        let running = in_progress(&app);
        assert!(running <= 10, "in-flight cap: {running}");
        assert!(running - previous <= 4, "per-tick cap");
        previous = running;
        if frame >= 3 {
            assert_eq!(running, 10);
        }
    }
    assert_eq!(app.world().resource::<Tick>().0, 30);
    assert!(loaded(&app).is_empty(), "nothing loaded while blocked");
    assert!(calls.lock().unwrap().is_empty());

    gate.open();
    let mut before = 0;
    tick_until(&mut app, |app| {
        let now = loaded(app).len();
        assert!(now - before <= 3, "results per tick: {}", now - before);
        before = now;
        now == wanted.len()
    });
    let mut expected = wanted.clone();
    expected.sort_unstable();
    assert_eq!(loaded(&app), expected);
    let messages = app.world().resource::<ChunkMessages>();
    for &pos in &wanted {
        assert_eq!(messages.revision(pos), Some(ChunkRevision(0)));
    }
    assert_eq!(calls.lock().unwrap().len(), wanted.len(), "each chunk once");
    assert_eq!(in_progress(&app), 0);
}

/// With one task at a time, chunks are generated nearest to an interested client first
/// (ties by `ChunkPos`), whatever the order of the streams.
#[test]
fn generation_is_nearest_first_across_clients() {
    let (generator, gate, calls) = gated();
    gate.open();
    let limits = WorldLimits {
        generation_tasks_per_tick: 1,
        generation_max_tasks: 1,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(3, 0, 0));
    add_stream(&mut app, SMALL, b);
    add_stream(&mut app, SMALL, a);
    let mut expected: Vec<(i64, ChunkPos)> = Vec::new();
    for centre in [a, b] {
        for pos in SMALL.wanted(centre) {
            expected.push((distance_squared(centre, pos), pos));
        }
    }
    expected.sort_unstable_by_key(|&(d, p)| (p, d));
    expected.dedup_by_key(|&mut (_, p)| p);
    expected.sort_unstable();
    let expected: Vec<ChunkPos> = expected.into_iter().map(|(_, p)| p).collect();
    tick_until(&mut app, |app| loaded(app).len() == expected.len());
    assert_eq!(*calls.lock().unwrap(), expected);
}

/// The world's bounds: a client at the corner of the world gets nothing generated outside.
#[test]
fn nothing_is_generated_outside_the_world() {
    let (generator, gate, calls) = gated();
    gate.open();
    let mut app = app(generator, WorldLimits::default());
    let corner = ChunkPos::new(1023, 15, -1024);
    add_stream(&mut app, SMALL, corner);
    let wanted = SMALL.wanted(corner);
    tick_until(&mut app, |app| loaded(app).len() == wanted.len());
    for _ in 0..10 {
        tick(&mut app);
    }
    assert_eq!(calls.lock().unwrap().len(), wanted.len());
    assert!(calls.lock().unwrap().iter().all(|p| p.is_in_world()));
    assert!(loaded(&app).iter().all(|p| p.is_in_world()));
    let generation = app.world().resource::<ChunkGeneration>();
    assert!(generation.missing(ChunkPos::new(1024, 15, -1024)));
    assert!(generation.missing(ChunkPos::new(1023, 16, -1024)));
    assert!(!generation.missing(corner));
}

/// A task that finishes after its chunk was loaded (and edited) never replaces it.
#[test]
fn a_late_result_never_replaces_a_loaded_chunk() {
    let (generator, gate, _) = gated();
    let mut app = app(generator, WorldLimits::default());
    let origin = ChunkPos::new(0, 0, 0);
    add_stream(&mut app, SMALL, origin);
    tick(&mut app);
    assert!(
        app.world()
            .resource::<ChunkGeneration>()
            .in_progress(origin)
    );
    // Loaded and edited meanwhile (no path does this today: the guard is defensive).
    let edited = ChunkStorage::Uniform(BlockId(42));
    let mut message = chunk_data(origin, &edited).unwrap();
    if let WorldToClient::ChunkData { revision, .. } = &mut message {
        *revision = ChunkRevision(3);
    }
    app.world_mut()
        .resource_mut::<VoxelWorld>()
        .insert_chunk(origin, edited.clone());
    app.world_mut()
        .resource_mut::<ChunkMessages>()
        .0
        .insert(origin, message);
    gate.open();
    tick_until(&mut app, |app| {
        in_progress(app) == 0 && loaded(app).len() > 1
    });
    tick_until(&mut app, |app| in_progress(app) == 0);
    assert_eq!(
        app.world().resource::<VoxelWorld>().chunk(origin),
        Some(&edited)
    );
    assert_eq!(
        app.world().resource::<ChunkMessages>().revision(origin),
        Some(ChunkRevision(3))
    );
}

/// Unloading: once a client moves away, its old chunks are dropped after the delay, except
/// pinned ones and edited ones (no world database here: nothing saves the edit, so the chunk
/// stays). Coming back regenerates the dropped chunks through the pipeline, byte for byte
/// identical.
#[test]
fn idle_unmodified_chunks_are_unloaded_after_the_delay_and_regenerated_identically() {
    let delay = 20;
    let limits = WorldLimits {
        unload_delay_ticks: delay,
        ..WorldLimits::default()
    };
    let mut app = app(ChunkGenerator::new(Arc::new(generator())), limits);
    let home = ChunkPos::new(0, 2, 0);
    let pinned = ChunkPos::new(0, 2, 1);
    app.insert_resource(ChunkResidency::pinned([pinned].into_iter().collect()));
    let stream = add_stream(&mut app, SMALL, home);
    let first = SMALL.wanted(home);
    tick_until(&mut app, |app| loaded(app).len() == first.len());
    let original = app.world().resource::<ChunkMessages>().clone();

    // An edit in `home`: the block changes, the cached message is re-encoded at revision 1.
    let edited_block = home.block(LocalPos::new(1, 2, 3).unwrap());
    app.world_mut()
        .resource_scope(|world, mut messages: Mut<'_, ChunkMessages>| {
            // As the edit handler does: marked modified first, then the cache bumped.
            world.resource_mut::<ChunkResidency>().mark_modified(home);
            let mut voxels = world.resource_mut::<VoxelWorld>();
            voxels.set_block(edited_block, BlockId(1));
            crate::edit::bump_cached_chunk(&mut messages, &voxels, home)
        })
        .unwrap();

    // Far away: the old cylinder is not even in the retained one.
    let far = ChunkPos::new(40, 2, 0);
    move_stream(&mut app, stream, far);
    let unwanted: Vec<_> = first
        .iter()
        .copied()
        .filter(|&p| p != home && p != pinned)
        .collect();
    // Not before the delay.
    for _ in 0..delay - 1 {
        tick(&mut app);
    }
    let world = app.world().resource::<VoxelWorld>();
    assert!(
        unwanted.iter().all(|&p| world.chunk(p).is_some()),
        "too early"
    );
    tick_until(&mut app, |app| {
        let world = app.world().resource::<VoxelWorld>();
        unwanted.iter().all(|&p| world.chunk(p).is_none())
    });
    let world = app.world().resource::<VoxelWorld>();
    assert_eq!(world.block(edited_block), Some(BlockId(1)), "edited: kept");
    assert!(world.chunk(pinned).is_some(), "pinned: kept");
    let messages = app.world().resource::<ChunkMessages>();
    assert_eq!(messages.revision(home), Some(ChunkRevision(1)));
    assert!(unwanted.iter().all(|&p| !messages.0.contains_key(&p)));
    assert!(app.world().resource::<ChunkResidency>().unloaded >= unwanted.len() as u64);

    // Back home: regenerated, identical bytes; the edit is still there.
    move_stream(&mut app, stream, home);
    tick_until(&mut app, |app| {
        let world = app.world().resource::<VoxelWorld>();
        first.iter().all(|&p| world.chunk(p).is_some())
    });
    let messages = app.world().resource::<ChunkMessages>();
    for &pos in &unwanted {
        assert_eq!(messages.0.get(&pos), original.0.get(&pos), "{pos:?}");
    }
    assert_eq!(
        app.world().resource::<VoxelWorld>().block(edited_block),
        Some(BlockId(1))
    );
}

/// A generator bug (a panic) at one position fails that chunk only: the server goes on, the
/// chunk is never loaded nor retried, and the streams skip it (`missing`).
#[test]
fn a_panicking_generator_fails_its_chunk_not_the_server() {
    let origin = ChunkPos::new(0, 0, 0);
    let broken = ChunkPos::new(1, 0, 0);
    let generator = ChunkGenerator::from_fn(move |pos| {
        assert_ne!(pos, broken, "worldgen bug");
        ChunkStorage::Uniform(BlockId::AIR)
    });
    let mut app = app(generator, WorldLimits::default());
    add_stream(&mut app, SMALL, origin);
    let wanted = SMALL.wanted(origin);
    tick_until(&mut app, |app| {
        loaded(app).len() == wanted.len() - 1 && in_progress(app) == 0
    });
    for _ in 0..10 {
        tick(&mut app);
    }
    assert!(!loaded(&app).contains(&broken));
    assert_eq!(in_progress(&app), 0, "never retried");
    assert!(app.world().resource::<ChunkGeneration>().missing(broken));
}

/// A client that moves on: the tasks of chunks no stream wants any more (outside every
/// retained cylinder) are cancelled at once, their slots go to the chunks now wanted, a queued
/// one never runs, and none of them is ever loaded.
#[test]
fn a_chunk_no_player_wants_any_more_is_cancelled_and_frees_its_slot() {
    let (generator, gate, calls) = gated();
    // One thread: of the two tasks, at most one can be running (blocked on the gate) when
    // they are cancelled; the other is still queued.
    let limits = WorldLimits {
        generation_tasks_per_tick: 2,
        generation_max_tasks: 2,
        generation_threads: 1,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    let home = ChunkPos::new(0, 0, 0);
    let stream = add_stream(&mut app, SMALL, home);
    tick(&mut app);
    let generation = app.world().resource::<ChunkGeneration>();
    let old: Vec<ChunkPos> = SMALL
        .wanted(home)
        .into_iter()
        .filter(|&pos| generation.in_progress(pos))
        .collect();
    assert_eq!(old.len(), 2, "the cap is full");

    // Far beyond the retained cylinder of `home`.
    let far = ChunkPos::new(100, 0, 0);
    assert!(old.iter().all(|&pos| !SMALL.retained().contains(far, pos)));
    move_stream(&mut app, stream, far);
    tick(&mut app);
    let generation = app.world().resource::<ChunkGeneration>();
    assert_eq!(generation.cancelled, 2);
    assert!(old.iter().all(|&pos| !generation.in_progress(pos)));
    let wanted_far = SMALL.wanted(far);
    let running: Vec<ChunkPos> = wanted_far
        .iter()
        .copied()
        .filter(|&pos| generation.in_progress(pos))
        .collect();
    assert_eq!(
        running.len(),
        2,
        "the freed slots go to the chunks now wanted"
    );

    gate.open();
    tick_until(&mut app, |app| {
        loaded(app).len() == wanted_far.len() && in_progress(app) == 0
    });
    for _ in 0..10 {
        tick(&mut app);
    }
    let world = app.world().resource::<VoxelWorld>();
    let messages = app.world().resource::<ChunkMessages>();
    for &pos in &old {
        assert!(world.chunk(pos).is_none(), "{pos:?} loaded");
        assert!(!messages.0.contains_key(&pos), "{pos:?} cached");
    }
    let generated_old = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|pos| old.contains(pos))
        .count();
    assert!(
        generated_old <= 1,
        "a queued task ran after it was cancelled ({generated_old} generated)"
    );
}

/// Generation runs on the server's own pool: built at the first task with the configured
/// number of threads, which carry its name.
#[test]
fn generation_runs_on_the_servers_own_named_threads() {
    let names = Arc::new(Mutex::new(Vec::new()));
    let generator = ChunkGenerator::from_fn({
        let names = Arc::clone(&names);
        move |_| {
            let name = std::thread::current().name().map(str::to_owned);
            names.lock().unwrap().push(name);
            ChunkStorage::Uniform(BlockId::AIR)
        }
    });
    let limits = WorldLimits {
        generation_threads: 3,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    tick(&mut app);
    assert_eq!(
        app.world().resource::<ChunkGeneration>().threads(),
        None,
        "no pool before the first task"
    );
    let origin = ChunkPos::new(0, 0, 0);
    add_stream(&mut app, SMALL, origin);
    let wanted = SMALL.wanted(origin);
    tick_until(&mut app, |app| loaded(app).len() == wanted.len());
    assert_eq!(app.world().resource::<ChunkGeneration>().threads(), Some(3));
    let names = names.lock().unwrap();
    assert_eq!(names.len(), wanted.len());
    let prefix = format!("{GENERATION_THREAD_NAME} (");
    for name in names.iter() {
        assert!(
            name.as_deref().is_some_and(|n| n.starts_with(&prefix)),
            "generated on {name:?}"
        );
    }
}

/// The reason for the pool (`game` binary): generation blocked on every one of its threads
/// leaves Bevy's async compute pool, where the client meshes, free. On that pool, these tasks
/// would hold every thread until the gate's timeout.
#[test]
fn blocked_generation_never_holds_up_the_async_compute_pool() {
    use bevy::tasks::{AsyncComputeTaskPool, TaskPool, futures::check_ready};

    let (generator, gate, _) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 16,
        generation_max_tasks: 16,
        generation_threads: 2,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    add_stream(&mut app, SMALL, ChunkPos::new(0, 0, 0));
    for _ in 0..3 {
        tick(&mut app);
    }
    assert_eq!(in_progress(&app), 16);

    let started = Instant::now();
    let mut probe = AsyncComputeTaskPool::get_or_init(TaskPool::new).spawn(async { 42 });
    let answer = loop {
        if let Some(answer) = check_ready(&mut probe) {
            break answer;
        }
        assert!(
            started.elapsed() < GATE_TIMEOUT / 2,
            "a task on the async compute pool waited behind generation"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(answer, 42);
    gate.open();
}

#[test]
fn generation_threads_default_to_a_quarter_of_the_cores() {
    assert_eq!(auto_generation_threads(0), 1);
    assert_eq!(auto_generation_threads(1), 1);
    assert_eq!(auto_generation_threads(7), 1);
    assert_eq!(auto_generation_threads(8), 2);
    assert_eq!(auto_generation_threads(16), 4);
    assert_eq!(auto_generation_threads(1024), MAX_GENERATION_THREADS);
    let limits = |generation_threads| WorldLimits {
        generation_threads,
        ..WorldLimits::default()
    };
    assert_eq!(
        limits(AUTO_GENERATION_THREADS).generation_threads(),
        auto_generation_threads(bevy::tasks::available_parallelism())
    );
    assert_eq!(limits(5).generation_threads(), 5);
    assert_eq!(
        limits(usize::MAX).generation_threads(),
        MAX_GENERATION_THREADS,
        "clamped when read"
    );
}

/// The checkpoint scheduler's settings are clamped to their bounds when read.
#[test]
fn checkpoint_settings_are_clamped_when_read() {
    let limits = |budget, age, rows| WorldLimits {
        checkpoints_per_tick: budget,
        checkpoint_age_ticks: age,
        max_journal_rows: rows,
        max_unload_waits: budget,
        ..WorldLimits::default()
    };
    let low = limits(0, 0, 0);
    assert_eq!(low.max_unload_waits(), 1);
    assert_eq!(
        limits(usize::MAX, 0, 0).max_unload_waits(),
        MAX_UNLOAD_WAITS
    );
    assert_eq!(
        WorldLimits::default().max_unload_waits(),
        DEFAULT_MAX_UNLOAD_WAITS
    );
    assert_eq!(
        (
            low.checkpoints_per_tick(),
            low.checkpoint_age_ticks(),
            low.max_journal_rows()
        ),
        (1, 1, MIN_JOURNAL_ROWS)
    );
    let high = limits(usize::MAX, u32::MAX, usize::MAX);
    assert_eq!(
        (
            high.checkpoints_per_tick(),
            high.checkpoint_age_ticks(),
            high.max_journal_rows()
        ),
        (
            MAX_CHECKPOINTS_PER_TICK,
            MAX_CHECKPOINT_AGE_TICKS,
            MAX_JOURNAL_ROWS_TOTAL
        )
    );
    let default = WorldLimits::default();
    assert_eq!(
        (
            default.checkpoints_per_tick(),
            default.checkpoint_age_ticks(),
            default.max_journal_rows()
        ),
        (
            DEFAULT_CHECKPOINTS_PER_TICK,
            DEFAULT_CHECKPOINT_AGE_TICKS,
            DEFAULT_MAX_JOURNAL_ROWS
        )
    );
}

/// The round robin behind both per-tick caps (results loaded, chunks swept): each key once,
/// starting after the cursor, even when the cursor key is gone. Without it, a finished task
/// with a large `ChunkPos` could wait for good behind a stream of smaller ones.
#[test]
fn round_robin_starts_after_the_cursor_and_wraps() {
    let map: BTreeMap<ChunkPos, ()> = (1..=5).map(|x| (ChunkPos::new(x, 0, 0), ())).collect();
    let xs = |cursor: Option<i32>| -> Vec<i32> {
        round_robin(&map, cursor.map(|x| ChunkPos::new(x, 0, 0)))
            .map(|p| p.x)
            .collect()
    };
    assert_eq!(xs(None), [1, 2, 3, 4, 5]);
    assert_eq!(xs(Some(3)), [4, 5, 1, 2, 3]);
    assert_eq!(xs(Some(5)), [1, 2, 3, 4, 5]);
    assert_eq!(
        xs(Some(0)),
        [1, 2, 3, 4, 5],
        "a cursor no longer in the map"
    );
    assert_eq!(xs(Some(9)), [1, 2, 3, 4, 5]);
    assert!(
        round_robin(&BTreeMap::<ChunkPos, ()>::new(), None)
            .next()
            .is_none()
    );
}

/// Step S4b-7b: the first stopping frame cancels every generation task (counted), and while
/// stopping nothing is generated or loaded any more, even once the generator could answer.
#[test]
fn stopping_cancels_generation_and_loads_nothing_more() {
    let (generator, gate, _calls) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 4,
        generation_max_tasks: 10,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    app.add_plugins(crate::shutdown::plugin);
    add_stream(&mut app, SMALL, ChunkPos::new(0, 0, 0));
    tick(&mut app);
    tick(&mut app);
    let running = in_progress(&app);
    assert!(running > 0);
    let cancelled = app.world().resource::<ChunkGeneration>().cancelled;

    app.insert_resource(crate::shutdown::Stopping);
    tick(&mut app);
    assert_eq!(in_progress(&app), 0);
    assert_eq!(
        app.world().resource::<ChunkGeneration>().cancelled,
        cancelled + running as u64
    );
    gate.open();
    for _ in 0..10 {
        tick(&mut app);
    }
    assert_eq!(in_progress(&app), 0, "nothing generated while stopping");
    assert!(loaded(&app).is_empty(), "nothing loaded while stopping");
}

/// Fix of the S4b-5c review, failed before (the streams' generation cursor had passed the
/// chunks whose load failed, so after their back-off nothing acquired them again and a
/// player standing still got no more chunks): loads fail for a while (a closed load queue
/// stands for any passing failure), nothing is generated over them, then loads work again and
/// the saved chunk reaches the idle stream, read from the database.
#[test]
fn a_failed_load_is_retried_after_its_back_off_and_never_generated_over() {
    use game_persistence::{
        Checkpoint, ChunkBlob, ChunkKey, DbSettings, Request, TickBatch, WorldDb,
    };
    use game_protocol::ChunkPayload;

    let dir = std::env::temp_dir().join(format!("voxel-world-retry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("closed")).unwrap();
    std::fs::create_dir_all(dir.join("live")).unwrap();
    // A database already closed: every load answers `Closed`.
    let closed = WorldDb::open(&dir.join("closed/world.sqlite"), DbSettings::default()).unwrap();
    let closed_loads = closed.loads.clone();
    closed.writer.shutdown().unwrap();
    // The live one holds the chunk at the stream's centre.
    let centre = ChunkPos::new(0, 0, 0);
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&dir.join("live/world.sqlite"), DbSettings::default()).unwrap();
    client
        .call_blocking(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints: vec![Checkpoint {
                chunk: ChunkKey::of(centre).unwrap(),
                revision: ChunkRevision(3),
                blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(2))).unwrap(),
            }],
            ..Default::default()
        }))
        .unwrap();

    let generated = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&generated);
    let generator = ChunkGenerator::from_fn(move |pos| {
        calls.lock().unwrap().push(pos);
        ChunkStorage::Uniform(BlockId(1))
    });
    let limits = WorldLimits {
        load_retry_ticks: 5,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    app.insert_resource(WorldLoads(closed_loads));
    add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| {
        app.world().resource::<ChunkGeneration>().load_retries > 0
    });
    for _ in 0..20 {
        tick(&mut app);
    }
    assert!(loaded(&app).is_empty(), "nothing acquired while loads fail");
    assert!(
        generated.lock().unwrap().is_empty(),
        "nothing generated over a failed load"
    );

    // Loads work again: the stream, which never moved, gets its chunks.
    app.insert_resource(WorldLoads(loads));
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    let world = app.world().resource::<VoxelWorld>();
    assert_eq!(
        world
            .chunk(centre)
            .map(|chunk| chunk.get(LocalPos::new(0, 0, 0).unwrap())),
        Some(BlockId(2)),
        "read from the database"
    );
    assert!(!generated.lock().unwrap().contains(&centre));
    assert!(app.world().resource::<ChunkGeneration>().loaded >= 1);
    drop(app);
    writer.shutdown().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The lookup wait buckets: under 1 ms, 1 to 5, 5 to 33 (a tick), 33 and over, each bound
/// starting the next bucket.
#[test]
fn lookup_waits_fall_in_their_buckets() {
    use super::generation::lookup_wait_bucket;
    let ms = Duration::from_millis;
    assert_eq!(lookup_wait_bucket(Duration::ZERO), 0);
    assert_eq!(lookup_wait_bucket(Duration::from_micros(999)), 0);
    assert_eq!(lookup_wait_bucket(ms(1)), 1);
    assert_eq!(lookup_wait_bucket(ms(4)), 1);
    assert_eq!(lookup_wait_bucket(ms(5)), 2);
    assert_eq!(lookup_wait_bucket(ms(32)), 2);
    assert_eq!(lookup_wait_bucket(ms(33)), 3);
    assert_eq!(lookup_wait_bucket(Duration::from_secs(3600)), 3);
}

/// The uniform chunk [`counting`] generates at `pos`.
fn uniform_at(pos: ChunkPos) -> ChunkStorage {
    ChunkStorage::Uniform(BlockId(u16::try_from(pos.x.rem_euclid(1000)).unwrap() + 1))
}

/// A generator that records each call and returns [`uniform_at`].
fn counting() -> (ChunkGenerator, Arc<Mutex<Vec<ChunkPos>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let generator = ChunkGenerator::from_fn({
        let calls = Arc::clone(&calls);
        move |pos: ChunkPos| {
            calls.lock().unwrap().push(pos);
            uniform_at(pos)
        }
    });
    (generator, calls)
}

/// Step S4b-6a, failed before (a chunk never edited was never saved, so every visit generated
/// it again, and a later generator would change what players had seen): the chunks a stream
/// explores get their first save from the checkpoint scheduler; after a restart they are read
/// back from the world database, the generator never called.
#[test]
fn explored_chunks_are_saved_and_load_back_without_the_generator() {
    use game_persistence::{DbSettings, WorldDb};

    let dir = std::env::temp_dir().join(format!("voxel-world-explored-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("world.sqlite");
    let centre = ChunkPos::new(0, 0, 0);
    let wanted = SMALL.wanted(centre);

    // Session 1: generated, never edited, saved.
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&path, DbSettings::default()).unwrap();
    let (generator, calls) = counting();
    let mut first = app(generator, WorldLimits::default());
    first
        .insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads));
    add_stream(&mut first, SMALL, centre);
    tick_until(&mut first, |app| {
        let saves = app.world().resource::<ChunkSaves>();
        loaded(app).len() == wanted.len()
            && wanted
                .iter()
                .all(|&pos| !saves.needs_first_save(pos) && !saves.is_unconfirmed(pos))
    });
    assert_eq!(calls.lock().unwrap().len(), wanted.len(), "a new world");
    drop(first);
    writer.shutdown().unwrap();

    // Session 2: every chunk read back as it was generated; no generator call.
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&path, DbSettings::default()).unwrap();
    let (generator, calls) = counting();
    let mut second = app(generator, WorldLimits::default());
    second
        .insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads));
    add_stream(&mut second, SMALL, centre);
    tick_until(&mut second, |app| loaded(app).len() == wanted.len());
    assert!(calls.lock().unwrap().is_empty(), "nothing generated");
    assert_eq!(
        second.world().resource::<ChunkGeneration>().loaded,
        wanted.len() as u64
    );
    let world = second.world().resource::<VoxelWorld>();
    for &pos in &wanted {
        assert_eq!(world.chunk(pos), Some(&uniform_at(pos)), "{pos:?}");
    }
    let saves = second.world().resource::<ChunkSaves>();
    assert!(
        wanted.iter().all(|&pos| !saves.needs_first_save(pos)),
        "read back: on disk"
    );
    drop(second);
    writer.shutdown().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Step S4b-6a: an idle chunk is never unloaded before everything about it is confirmed on
/// disk. The writer is stalled by a write lock another connection holds: the explored chunks
/// nobody wants any more stay loaded past the delay, waiting for their first save; once the
/// writer commits them, they are unloaded, and the database holds them.
#[test]
fn an_idle_chunk_waits_for_its_saves_before_it_is_unloaded() {
    use game_persistence::{ChunkKey, DbSettings, WorldDb};
    use sqlx::{ConnectOptions, Connection};

    let dir = std::env::temp_dir().join(format!("voxel-world-unload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("world.sqlite");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(30),
        ..DbSettings::default()
    };
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&path, settings).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    // Readers go on (WAL): the chunks are looked up, found missing and generated.
    let mut blocker = runtime.block_on(async {
        let mut blocker = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .connect()
            .await
            .unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut blocker)
            .await
            .unwrap();
        blocker
    });

    let delay = 5;
    let limits = WorldLimits {
        unload_delay_ticks: delay,
        ..WorldLimits::default()
    };
    let (generator, _calls) = counting();
    let mut app = app(generator, limits);
    app.insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads.clone()));
    let centre = ChunkPos::new(0, 0, 0);
    let wanted = SMALL.wanted(centre);
    let stream = add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| loaded(app).len() == wanted.len());
    // Nobody wants them any more.
    assert!(app.world_mut().despawn(stream));
    for _ in 0..delay * 4 {
        tick(&mut app);
    }
    assert_eq!(loaded(&app).len(), wanted.len(), "nothing confirmed: kept");
    let saves = app.world().resource::<ChunkSaves>();
    assert!(
        wanted
            .iter()
            .all(|&pos| saves.needs_first_save(pos) || saves.is_unconfirmed(pos))
    );
    assert_eq!(app.world().resource::<ChunkResidency>().unloaded, 0);

    // The writer commits: the confirmed chunks are unloaded.
    runtime.block_on(async {
        sqlx::query("COMMIT").execute(&mut blocker).await.unwrap();
        blocker.close().await.unwrap();
    });
    tick_until(&mut app, |app| loaded(app).is_empty());
    for &pos in &wanted {
        let stored = loads
            .load_blocking(ChunkKey::of(pos).unwrap())
            .unwrap()
            .unwrap_or_else(|| panic!("{pos:?} unloaded but not saved"));
        assert_eq!(stored.blob.decode().unwrap(), uniform_at(pos), "{pos:?}");
    }
    drop(app);
    writer.shutdown().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// As the edit handler does: `cell` set to `block` (chunk marked modified first, cache bumped,
/// the edit journaled). Returns the chunk's new revision.
fn edit_cell(app: &mut App, cell: BlockPos, block: BlockId) -> ChunkRevision {
    let chunk = cell.chunk();
    app.world_mut()
        .resource_scope(|world, mut messages: Mut<'_, ChunkMessages>| {
            world.resource_mut::<ChunkResidency>().mark_modified(chunk);
            let revision = {
                let mut voxels = world.resource_mut::<VoxelWorld>();
                voxels.set_block(cell, block);
                crate::edit::bump_cached_chunk(&mut messages, &voxels, chunk)
            }?;
            world.resource_mut::<ChunkSaves>().record(
                [EditRecord {
                    pos: cell,
                    revision,
                    block,
                }],
                DEFAULT_CHECKPOINT_EDITS,
                Tick(0),
            );
            Some(revision)
        })
        .unwrap()
}

/// Step S4b-6b: an edited chunk nobody wants unloads once its edits are confirmed on disk,
/// never before (the writer is stalled by a write lock another connection holds, so its
/// journal row stays unconfirmed), leaves the modified set, and a player coming back gets it
/// from the database with the edit, without a generator call.
#[test]
fn an_edited_chunk_unloads_once_its_edits_are_on_disk_and_loads_back_edited() {
    use game_persistence::{DbSettings, WorldDb};
    use sqlx::{ConnectOptions, Connection};

    let dir = std::env::temp_dir().join(format!("voxel-world-edited-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("world.sqlite");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(30),
        ..DbSettings::default()
    };
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&path, settings).unwrap();

    let delay = 5;
    let limits = WorldLimits {
        unload_delay_ticks: delay,
        ..WorldLimits::default()
    };
    let (generator, calls) = counting();
    let mut app = app(generator, limits);
    app.insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads));
    let centre = ChunkPos::new(0, 0, 0);
    let wanted = SMALL.wanted(centre);
    let stream = add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| {
        let saves = app.world().resource::<ChunkSaves>();
        loaded(app).len() == wanted.len()
            && wanted
                .iter()
                .all(|&pos| !saves.needs_first_save(pos) && !saves.is_unconfirmed(pos))
    });

    // The writer stalls, then a block of the centre chunk is edited: a journal row only (the
    // chunk has its first save), unconfirmed.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut blocker = runtime.block_on(async {
        let mut blocker = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .connect()
            .await
            .unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut blocker)
            .await
            .unwrap();
        blocker
    });
    let cell = centre.block(LocalPos::new(1, 2, 3).unwrap());
    let edited = BlockId(2);
    let revision = edit_cell(&mut app, cell, edited);
    assert_eq!(app.world().resource::<ChunkSaves>().journal_rows(centre), 1);

    // Nobody wants them any more: the others unload, the edited one waits.
    assert!(app.world_mut().despawn(stream));
    tick_until(&mut app, |app| loaded(app) == [centre]);
    for _ in 0..delay * 4 {
        tick(&mut app);
    }
    assert_eq!(
        loaded(&app),
        [centre],
        "its journal row is not confirmed: kept"
    );
    assert!(app.world().resource::<ChunkSaves>().is_unconfirmed(centre));

    // The writer commits: the edited chunk unloads and leaves the modified set.
    runtime.block_on(async {
        sqlx::query("COMMIT").execute(&mut blocker).await.unwrap();
        blocker.close().await.unwrap();
    });
    tick_until(&mut app, |app| loaded(app).is_empty());
    assert_eq!(app.world().resource::<ChunkResidency>().modified_len(), 0);

    // Back: every chunk loads from the database, the edit with it.
    calls.lock().unwrap().clear();
    add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| loaded(app).len() == wanted.len());
    assert!(calls.lock().unwrap().is_empty(), "nothing generated");
    assert_eq!(
        app.world().resource::<VoxelWorld>().block(cell),
        Some(edited)
    );
    assert_eq!(
        app.world().resource::<ChunkMessages>().revision(centre),
        Some(revision)
    );
    drop(app);
    writer.shutdown().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The "global cap reached" alert is given once, then again only after the modified chunks
/// in memory went back under the cap (they unload once saved).
#[test]
fn the_full_alert_rearms_below_the_cap() {
    let mut residency = ChunkResidency::default();
    residency.mark_modified(ChunkPos::new(0, 0, 0));
    residency.mark_modified(ChunkPos::new(1, 0, 0));
    assert!(residency.alert_full());
    assert!(!residency.alert_full(), "once");
    residency.rearm_full_alert(2);
    assert!(!residency.alert_full(), "still at the cap");
    residency.rearm_full_alert(3);
    assert!(residency.alert_full(), "under the cap: alerts again");
}

/// Without a world database a modified chunk with a checkpoint unloads like any idle chunk
/// once nothing about it is unconfirmed; once the saves halted, no modified chunk unloads
/// any more (an edit that could not be journaled lives in memory only).
#[test]
fn a_modified_chunk_never_unloads_after_the_saves_halted() {
    let delay = 5;
    let limits = WorldLimits {
        unload_delay_ticks: delay,
        ..WorldLimits::default()
    };
    for halted in [false, true] {
        let (generator, _calls) = counting();
        let mut app = app(generator, limits);
        let centre = ChunkPos::new(0, 0, 0);
        let wanted = SMALL.wanted(centre);
        let stream = add_stream(&mut app, SMALL, centre);
        tick_until(&mut app, |app| loaded(app).len() == wanted.len());
        app.world_mut()
            .resource_mut::<ChunkResidency>()
            .mark_modified(centre);
        let mut saves = app.world_mut().resource_mut::<ChunkSaves>();
        saves.mark_on_disk(centre, 0);
        if halted {
            saves.halt("test");
        }
        assert!(app.world_mut().despawn(stream));
        for _ in 0..delay * 4 {
            tick(&mut app);
        }
        if halted {
            assert_eq!(loaded(&app), [centre], "halted: the modified chunk stays");
        } else {
            tick_until(&mut app, |app| loaded(app).is_empty());
        }
    }
}
