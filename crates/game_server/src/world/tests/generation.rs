//! On-demand generation: off the tick, under its caps, nearest first, a whole chunk column at a
//! time, inside the world, never
//! over a loaded chunk, cancelled when no player wants the chunk any more, on the server's own
//! threads, and stopped with the server.

use crate::realm::{RealmBlocks, RealmChunk};
use game_voxel::ChunkRevision;

use super::*;
use crate::streaming::distance_squared;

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
    let messages = app.world().main_state::<ChunkMessages>().unwrap();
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

/// The layers of a chunk column are generated together: what the generator works out
/// for the whole column is most of a chunk's cost, and with a hundred players apart its cache
/// has forgotten it by the time the send order comes to the next layer. The nearest chunk to a
/// client still goes first.
#[test]
fn a_chunk_column_is_generated_in_one_go() {
    let (generator, gate, calls) = gated();
    gate.open();
    let limits = WorldLimits {
        generation_tasks_per_tick: 16,
        generation_max_tasks: 32,
        generation_threads: 1,
        ..WorldLimits::default()
    };
    let most = limits.max_tasks();
    let mut app = app(generator, limits);
    let interest = Interest::new(4, 3).unwrap();
    let centres = [0, 100, 200, 300].map(|x| ChunkPos::new(x, 0, 0));
    for centre in centres {
        add_stream(&mut app, interest, centre);
    }
    let wanted = centres.len() * interest.wanted(centres[0]).len();
    tick_until(&mut app, |app| loaded(app).len() == wanted);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), wanted, "each chunk once");
    assert_eq!(calls[0], centres[0], "the nearest first");
    let mut span: BTreeMap<(i32, i32), (usize, usize)> = BTreeMap::new();
    for (at, pos) in calls.iter().enumerate() {
        span.entry((pos.x, pos.z)).or_insert((at, at)).1 = at;
    }
    // Side by side with the other columns of its tick, never spread over the whole cylinder.
    for (column, (first, last)) in span {
        assert!(last - first < most, "{column:?}: {first} to {last}");
    }
}

/// The caps are always used in full, and a column they cut is finished first: left for its
/// place in the send order, it would be worked out twice.
#[test]
fn a_column_the_caps_cut_is_finished_first() {
    let (generator, gate, _) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 10,
        generation_max_tasks: 20,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    // Seven layers: ten tasks are a column and three layers of the next.
    let interest = Interest::new(2, 3).unwrap();
    add_stream(&mut app, interest, ChunkPos::new(0, 0, 0));
    let mut layers = || {
        tick(&mut app);
        let generation = app.world().resource::<ChunkGeneration>();
        let mut layers: BTreeMap<(i32, i32), usize> = BTreeMap::new();
        for pos in interest.wanted(ChunkPos::new(0, 0, 0)) {
            if generation.in_progress(RealmChunk::main(pos)) {
                *layers.entry((pos.x, pos.z)).or_default() += 1;
            }
        }
        let mut layers: Vec<usize> = layers.into_values().collect();
        layers.sort_unstable();
        layers
    };
    assert_eq!(layers(), [3, 7]);
    assert_eq!(layers(), [6, 7, 7]);
    gate.open();
}

/// What was left of a cut column goes with the player who wanted it: nothing of the place left
/// behind is generated, and the new place fills.
#[test]
fn a_cut_column_is_dropped_with_the_player_who_leaves() {
    let (generator, gate, calls) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 10,
        generation_max_tasks: 20,
        ..WorldLimits::default()
    };
    let mut app = app(generator, limits);
    let interest = Interest::new(2, 3).unwrap();
    let stream = add_stream(&mut app, interest, ChunkPos::new(0, 0, 0));
    tick(&mut app);
    let left = &app.world().resource::<ChunkGeneration>().rest;
    assert_eq!(left.len(), 4, "of the second column");
    let there = ChunkPos::new(100, 0, 0);
    move_stream(&mut app, stream, there);
    let before = calls.lock().unwrap().len();
    gate.open();
    let wanted: Vec<ChunkPos> = interest.wanted(there).into_iter().collect();
    tick_until(&mut app, |app| {
        let world = app.world().main_state::<RealmBlocks>().unwrap();
        wanted.iter().all(|&pos| world.chunk(pos).is_some())
    });
    // The tasks running when the player left end; nothing more starts there.
    let calls = calls.lock().unwrap();
    let behind = calls.iter().skip(before).filter(|pos| pos.x < 50).count();
    assert!(behind <= 10, "{behind} chunks of the place left");
    assert!(app.world().resource::<ChunkGeneration>().rest.is_empty());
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
    assert!(generation.missing(RealmChunk::main(ChunkPos::new(1024, 15, -1024))));
    assert!(generation.missing(RealmChunk::main(ChunkPos::new(1023, 16, -1024))));
    assert!(!generation.missing(RealmChunk::main(corner)));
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
            .in_progress(RealmChunk::main(origin))
    );
    // Loaded and edited meanwhile (no path does this today: the guard is defensive).
    let edited = ChunkStorage::Uniform(BlockId(42));
    let message = chunk_data_at(origin, &edited.clone().into(), ChunkRevision(3)).unwrap();
    app.world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap()
        .insert_chunk(origin, edited.clone());
    app.world_mut()
        .main_state_mut::<ChunkMessages>()
        .unwrap()
        .0
        .insert(origin, message);
    gate.open();
    tick_until(&mut app, |app| {
        in_progress(app) == 0 && loaded(app).len() > 1
    });
    tick_until(&mut app, |app| in_progress(app) == 0);
    assert_eq!(
        app.world()
            .main_state::<RealmBlocks>()
            .unwrap()
            .chunk(origin),
        Some(&edited)
    );
    assert_eq!(
        app.world()
            .main_state::<ChunkMessages>()
            .unwrap()
            .revision(origin),
        Some(ChunkRevision(3))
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
    assert!(
        app.world()
            .resource::<ChunkGeneration>()
            .missing(RealmChunk::main(broken))
    );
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
        .filter(|&pos| generation.in_progress(RealmChunk::main(pos)))
        .collect();
    assert_eq!(old.len(), 2, "the cap is full");

    // Far beyond the retained cylinder of `home`.
    let far = ChunkPos::new(100, 0, 0);
    assert!(old.iter().all(|&pos| !SMALL.retained().contains(far, pos)));
    move_stream(&mut app, stream, far);
    tick(&mut app);
    let generation = app.world().resource::<ChunkGeneration>();
    assert_eq!(generation.cancelled, 2);
    assert!(
        old.iter()
            .all(|&pos| !generation.in_progress(RealmChunk::main(pos)))
    );
    let wanted_far = SMALL.wanted(far);
    let running: Vec<ChunkPos> = wanted_far
        .iter()
        .copied()
        .filter(|&pos| generation.in_progress(RealmChunk::main(pos)))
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
    let world = app.world().main_state::<RealmBlocks>().unwrap();
    let messages = app.world().main_state::<ChunkMessages>().unwrap();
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

/// The first stopping frame cancels every generation task (counted), and while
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

    app.insert_resource(crate::schedule::Stopping);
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

/// The lookup wait buckets: under 1 ms, 1 to 5, 5 to 33 (a tick), 33 and over, each bound
/// starting the next bucket.
#[test]
fn lookup_waits_fall_in_their_buckets() {
    use crate::world::generation::lookup_wait_bucket;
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

/// A flat land tells the sky and the far view the heights its chunks have: a layer that stops no light, or that bodies go
/// through, is not its top there.
#[test]
fn a_flat_land_is_told_as_it_is_made() {
    use crate::far::TileGenerator;
    use game_voxel::{BlockPos, Top, far::TileKey};
    use game_worldgen::FlatLand;

    let registry = game_content::test_support::shipped_registry();
    let of = |name: &str| registry.id_of(name).unwrap();
    let (stone, air) = (of("mossholm_survival:stone"), BlockId::AIR);
    let land = Arc::new(FlatLand::new(70, [(air, 3), (stone, 5)]));
    let generator = ChunkGenerator::flat(Arc::clone(&land), &registry);
    let tops = generator.tops(4, -9).unwrap();
    assert!(tops.len() == 1024 && tops.iter().all(|&top| top == 67));
    let (chunk, local) = BlockPos::new(130, 67, -270).split();
    assert_eq!(generator.generate(chunk).blocks.get(local), stone);
    let key = TileKey::containing(1, 0, 0).unwrap();
    let height = 67;
    let tile = TileGenerator::flat(&land, &registry).tile(key);
    assert!(tile.tops().iter().all(|&top| top
        == Top {
            height,
            block: stone
        }));

    // Nothing at all: no top for the sky, nothing drawn far away.
    let nothing = Arc::new(FlatLand::default());
    let tops = ChunkGenerator::flat(Arc::clone(&nothing), &registry).tops(0, 0);
    assert!(tops.unwrap().iter().all(|&top| top == i32::MIN));
    let tile = TileGenerator::flat(&nothing, &registry).tile(key);
    assert!(tile.tops().iter().all(|&top| top == Top::EMPTY));
}

/// Rooms laid one by one tell the sky and the far view what is the highest of them in each column, and nothing beside them.
#[test]
fn a_land_of_rooms_is_told_as_it_is_made() {
    use crate::far::TileGenerator;
    use game_content::realms::Generation;
    use game_voxel::{BlockPos, Top, far::TileKey};
    use game_worldgen::LaidLand;

    let registry = Arc::new(game_content::test_support::shipped_registry());
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let plan = r#"plan(text: "(keys: {\"S\": \"mossholm_survival:stone\"}, rooms: {\"hall\": [[\"SS\"], [\"S \"]]}, lays: [(room: \"hall\", at: (31, 40, 4))])")"#;
    let (Generation::Plan(plan), _) = Generation::of_kept(plan, &registry).unwrap() else {
        panic!("no plan");
    };
    let land = LaidLand::new(plan);
    let generator = ChunkGenerator::laid(land.clone(), Arc::clone(&registry));
    let (chunk, local) = BlockPos::new(32, 40, 4).split();
    assert_eq!(generator.generate(chunk).blocks.get(local), stone);
    let near = generator.tops(0, 0).unwrap();
    assert_eq!(
        (near.len(), near[31 + 32 * 4], near[30 + 32 * 4]),
        (1024, 41, i32::MIN)
    );
    assert_eq!(generator.tops(1, 0).unwrap()[32 * 4], 40);

    let tiles = TileGenerator::laid(land, registry);
    let tile = tiles.tile(TileKey::containing(1, 32, 4).unwrap());
    let seen: Vec<Top> = (tile.tops().iter().copied())
        .filter(|&top| top != Top::EMPTY)
        .collect();
    // One column in two, each way: that of its second cell.
    assert_eq!(seen.len(), 1);
    assert!(
        seen.iter()
            .all(|top| top.block == stone && top.height == 40)
    );
}

/// Past the edge of a land there is nothing, near and from afar, and nothing is made for it.
#[test]
fn a_land_ends_at_its_edge() {
    use crate::far::TileGenerator;
    use game_voxel::{LandEdge, Top, far::TileKey};
    use game_worldgen::FlatLand;

    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let land = Arc::new(FlatLand::new(0, [(stone, 5)]));
    let edge = LandEdge::at(3).unwrap();
    let generator = ChunkGenerator::flat(Arc::clone(&land), &registry).within(edge);
    for (x, there) in [(-4, false), (-3, true), (2, true), (3, false)] {
        for (x, z) in [(x, 0), (0, x)] {
            let made = generator.generate(ChunkPos::new(x, -1, z)).blocks;
            let nothing = made == ChunkStorage::default();
            assert_eq!(nothing, !there, "{x} {z}");
            let top = generator.tops(x, z).unwrap()[0];
            assert_eq!(top, if there { 0 } else { i32::MIN }, "{x} {z}");
        }
    }

    let tiles = TileGenerator::flat(&land, &registry).within(edge);
    for level in 1..=5 {
        for (x, z) in [(0, 0), (-1, -1), (1, 0), (0, -2), (3, 3)] {
            let Some(key) = TileKey::new(level, x, z) else {
                continue;
            };
            let tile = tiles.tile(key);
            for (sx, sz) in [(0, 0), (31, 31), (0, 31), (17, 4)] {
                let (x, z) = key.sample_column(sx, sz);
                let held = edge.holds(game_voxel::BlockPos::new(x, 0, z));
                let drawn = tile.get(sx, sz) != Top::EMPTY;
                assert_eq!(drawn, held, "{key:?}: {x} {z}");
            }
        }
    }
}
