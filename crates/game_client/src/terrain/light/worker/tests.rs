use std::time::{Duration, Instant};

use game_voxel::{BlockId, LocalPos};

use super::*;
use crate::terrain::light::TerrainLight;

fn registry() -> (BlockRegistry, BlockId) {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (0, 0, 255))])",
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let lamp = registry.id_of("mossholm_survival:test_lamp").unwrap();
    (registry, lamp)
}

const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

fn air() -> ChunkStorage {
    ChunkStorage::Uniform(BlockId::AIR)
}

/// A chunk stored waits for its arrival's light: it is ready to mesh only in the exchange
/// that publishes it, once; the same blocks again only change the sky and are not awaited.
#[test]
fn a_chunk_is_ready_to_mesh_once_its_light_is_published() {
    let (registry, _) = registry();
    let mut world = VoxelWorld::default();
    let mut worker = LightWorker::default();
    assert!(worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::FULL));
    assert_eq!(world.len(), 1, "the blocks are stored at once");
    assert_eq!(worker.backlog(), 1);
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert_eq!(landed.arrived, vec![ORIGIN]);
    assert_eq!(worker.backlog(), 0);
    assert!(
        !worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::EMPTY),
        "the same blocks again: only the sky"
    );
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert!(landed.arrived.is_empty());
    assert_eq!(landed.results.len(), 1, "the sky changed");
    // The same blocks with a fluid are another chunk.
    let sea = ChunkStorage::Uniform(BlockId(1));
    assert!(worker.store_chunk(
        &mut world,
        ORIGIN,
        air(),
        None,
        Some(sea.clone()),
        ColumnMask::EMPTY
    ));
    assert_eq!(
        world.fluid(ORIGIN.block(LocalPos::default())),
        Some(BlockId(1))
    );
    assert!(!worker.store_chunk(
        &mut world,
        ORIGIN,
        air(),
        None,
        Some(sea),
        ColumnMask::EMPTY
    ));
}

/// A chunk removed before its arrival's light lands is never made ready (it would count as
/// loaded for its neighbours), and its light is published as gone.
#[test]
fn a_chunk_gone_before_its_light_lands_is_never_ready() {
    let (registry, _) = registry();
    let mut world = VoxelWorld::default();
    let mut worker = LightWorker::default();
    worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::FULL);
    worker.remove_chunk(&mut world, ORIGIN);
    assert!(world.chunk(ORIGIN).is_none());
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert!(landed.arrived.is_empty());
    let mut mirror = TerrainLight::default();
    for result in landed.results {
        mirror.publish(result.chunks);
    }
    assert!(mirror.shared_chunk(ORIGIN).is_none());
}

/// Edited chunks are remeshed in their frame even when their light has not landed, then once
/// more when it lands, only where the light changed; a write to a chunk not held sends
/// nothing.
#[test]
fn an_edit_is_shown_at_once_then_relit_where_its_light_changed() {
    let (registry, lamp) = registry();
    let mut world = VoxelWorld::default();
    let mut worker = LightWorker::default();
    worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::FULL);
    worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    let cell = ORIGIN.block(LocalPos::new(16, 16, 16).unwrap());
    // An edit whose event the engine has not seen yet (the thread's case).
    worker.urgent.push(Urgent {
        through: worker.sent + 1,
        chunks: [ORIGIN].into(),
        shown: false,
    });
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert_eq!(landed.now, [ORIGIN].into(), "shown at once");
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert!(landed.now.is_empty(), "shown once");
    // Its event: a lamp, which lights the chunk.
    worker.write(&mut world, cell, Cell::single(lamp), BlockId::AIR);
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert_eq!(landed.now, [ORIGIN].into(), "relit when its light landed");
    assert!(worker.urgent.is_empty());
    // A write the light cannot see (stone where the lamp's light is unchanged far away)
    // shows at once and is not remeshed again: its light did not change.
    let dark = ChunkPos::new(0, -3, 0);
    worker.store_chunk(&mut world, dark, air(), None, None, ColumnMask::EMPTY);
    worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    worker.write(
        &mut world,
        dark.block(LocalPos::new(3, 3, 3).unwrap()),
        Cell::single(stone),
        BlockId::AIR,
    );
    worker.urgent.push(Urgent {
        through: worker.sent,
        chunks: [dark].into(),
        shown: true,
    });
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert!(landed.now.is_empty(), "no light changed, no second mesh");
    // A chunk not held: nothing written, nothing sent.
    let sent = worker.sent;
    worker.write(
        &mut world,
        BlockPos::new(500, 0, 0),
        Cell::single(lamp),
        BlockId::AIR,
    );
    assert_eq!(worker.sent, sent);
}

/// Blocks whose copies leave or get there are shown in their frame, once: where their light
/// changes, the queue meshes them again, off the frame.
#[test]
fn a_copys_chunks_are_meshed_in_the_frame_once() {
    let (registry, lamp) = registry();
    let mut world = VoxelWorld::default();
    let mut worker = LightWorker::default();
    worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::FULL);
    let exchange = |worker: &mut LightWorker| {
        worker
            .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
            .unwrap()
    };
    exchange(&mut worker);
    worker.show_copies([ORIGIN]);
    assert_eq!(exchange(&mut worker).now, [ORIGIN].into());
    let cell = ORIGIN.block(LocalPos::new(16, 16, 16).unwrap());
    worker.write(&mut world, cell, Cell::single(lamp), BlockId::AIR);
    let landed = exchange(&mut worker);
    assert!(landed.now.is_empty(), "not in the frame again");
    let relit = |result: &LightResult| result.remesh.contains(&ORIGIN);
    assert!(landed.results.iter().any(relit), "told to the queue");
}

/// What the server changes is never remeshed in the frame. Each set of chunks is told
/// once, with the event its light comes with.
#[test]
fn a_servers_change_is_told_once_and_never_meshed_in_the_frame() {
    let (registry, lamp) = registry();
    let mut world = VoxelWorld::default();
    let mut worker = LightWorker::default();
    worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::FULL);
    worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    let cell = ORIGIN.block(LocalPos::new(16, 16, 16).unwrap());
    worker.write(&mut world, cell, Cell::single(lamp), BlockId::AIR);
    let mut together = Together::default();
    together.join([ORIGIN], 32);
    worker.show_together(together);
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert!(landed.now.is_empty());
    assert_eq!(landed.changed, [(worker.sent, [ORIGIN].into())]);
    assert_eq!(
        landed.through, worker.sent,
        "its light is already published"
    );
    let landed = worker
        .exchange(LightMode::Inline, &registry, &WorkPlaces::default())
        .unwrap();
    assert!(landed.now.is_empty() && landed.changed.is_empty());
}

/// The light thread reaches the light the inline engine computes from the same writes.
#[test]
fn the_light_thread_settles_to_the_inline_light() {
    let (registry, lamp) = registry();
    let mut runs = [LightMode::Inline, LightMode::Thread].map(|mode| {
        let mut world = VoxelWorld::default();
        let mut worker = LightWorker::default();
        let mut mirror = TerrainLight::default();
        for x in -1..=1 {
            worker.store_chunk(
                &mut world,
                ChunkPos::new(x, 0, 0),
                air(),
                None,
                None,
                ColumnMask::EMPTY,
            );
        }
        worker.write(
            &mut world,
            BlockPos::new(31, 5, 5),
            Cell::single(lamp),
            BlockId::AIR,
        );
        worker.remove_chunk(&mut world, ChunkPos::new(-1, 0, 0));
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut ready = Vec::new();
        while worker.backlog() > 0 || ready.len() < 2 {
            assert!(
                Instant::now() < deadline,
                "{mode:?}: the light never landed"
            );
            let landed = worker
                .exchange(mode, &registry, &WorkPlaces::default())
                .unwrap();
            for result in landed.results {
                mirror.publish(result.chunks);
            }
            // Ready only with its light published: never meshed from light still in flight.
            for pos in &landed.arrived {
                assert!(
                    mirror.shared_chunk(*pos).is_some(),
                    "{mode:?}: {pos:?} not lit"
                );
            }
            ready.extend(landed.arrived);
            std::thread::sleep(Duration::from_millis(1));
        }
        ready.sort();
        (mirror, ready)
    });
    let [(inline, inline_ready), (thread, thread_ready)] = &mut runs;
    assert_eq!(inline_ready, thread_ready);
    assert_eq!(
        inline_ready,
        &vec![ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0)]
    );
    for x in -1..=1 {
        let pos = ChunkPos::new(x, 0, 0);
        assert_eq!(
            inline.shared_chunk(pos).map(|light| &**light),
            thread.shared_chunk(pos).map(|light| &**light),
            "{pos:?}"
        );
    }
    assert_eq!(inline.light(BlockPos::new(32, 5, 5)), Some([0, 0, 14, 0]));
}

/// The numbers and the light the thread publishes for `batches` waiting when it wakes, while the
/// frame takes nothing.
fn published(batches: Vec<Vec<LightEvent>>) -> (Vec<u64>, TerrainLight) {
    let (registry, _) = registry();
    let (events, inbox) = crossbeam_channel::unbounded();
    let (outbox, results) = crossbeam_channel::unbounded();
    let mut through = 0;
    for batch in batches {
        through += batch.len() as u64;
        let events_of = Batch {
            events: batch,
            through,
        };
        events.send(events_of).unwrap();
    }
    // No other batch: the loop ends after these.
    drop(events);
    let engine = LightEngine::new(Arc::new(registry));
    let places = Places::new(1);
    run(engine, &inbox, &outbox, &AtomicBool::new(false), &places);
    assert_eq!(places.free(), 1, "its place is given back");
    let mut light = TerrainLight::default();
    let numbers = results
        .try_iter()
        .map(|result| {
            light.publish(result.chunks);
            result.through
        })
        .collect();
    (numbers, light)
}

fn arrives(x: i32) -> LightEvent {
    LightEvent::Arrive {
        pos: ChunkPos::new(x, 0, 0),
        blocks: Arc::new(air()),
        seconds: None,
        fluids: None,
        sky: ColumnMask::EMPTY,
    }
}

/// A flood of arrivals is published as soon as the frame can take some of it, not when it ends;
/// then together what came while nobody took it, each event once.
#[test]
fn a_flood_of_arrivals_is_published_as_it_goes() {
    let (numbers, light) = published(vec![
        vec![arrives(0), arrives(1), arrives(2)],
        vec![arrives(3)],
    ]);
    assert_eq!(numbers, [1, 4]);
    for x in 0..4 {
        assert!(light.shared_chunk(ChunkPos::new(x, 0, 0)).is_some(), "{x}");
    }
    assert_eq!(published(vec![vec![arrives(0)]]).0, [1], "nothing twice");
}

/// The light of a frame that writes cells comes whole: the chunks one change shows on are shown in
/// one frame.
#[test]
fn a_frames_changed_cells_are_published_together() {
    let cell = |x| LightEvent::Cell {
        pos: BlockPos::new(x, 5, 5),
        cell: Cell::single(BlockId(1)),
        fluid: BlockId::AIR,
    };
    let (numbers, _) = published(vec![
        vec![arrives(0), arrives(1), cell(31), cell(32)],
        vec![arrives(2), arrives(3)],
    ]);
    assert_eq!(numbers, [4, 6]);
}

/// A light thread whose results can no longer come (it panicked) is reported once: the
/// session ends; later exchanges are quiet.
#[test]
fn a_dead_light_thread_is_reported_once() {
    let (registry, _) = registry();
    let (events, inbox) = crossbeam_channel::unbounded();
    let (outbox, results) = crossbeam_channel::unbounded::<LightResult>();
    drop(outbox);
    let mut worker = LightWorker {
        backend: Backend::Thread(LightThread {
            events,
            results,
            stop: Arc::new(AtomicBool::new(false)),
            _handle: None,
        }),
        ..LightWorker::default()
    };
    assert_eq!(
        worker
            .exchange(LightMode::Thread, &registry, &WorkPlaces::default())
            .err(),
        Some(LightThreadDied)
    );
    assert!(
        worker
            .exchange(LightMode::Thread, &registry, &WorkPlaces::default())
            .is_ok()
    );
    drop(inbox);
}

/// Dropping the worker stops its thread without waiting for it, even with a backlog.
#[test]
fn a_dropped_worker_stops_its_thread() {
    let (registry, _) = registry();
    let mut world = VoxelWorld::default();
    let mut worker = LightWorker::default();
    worker.store_chunk(&mut world, ORIGIN, air(), None, None, ColumnMask::FULL);
    worker
        .exchange(LightMode::Thread, &registry, &WorkPlaces::default())
        .unwrap();
    let Backend::Thread(thread) = &worker.backend else {
        panic!("a thread");
    };
    let stop = thread.stop.clone();
    // Its results' sender goes with the thread: the receiver tells when it ended.
    let results = thread.results.clone();
    // A backlog it is in the middle of.
    for x in 0..64 {
        worker.store_chunk(
            &mut world,
            ChunkPos::new(x, 2, 0),
            air(),
            None,
            None,
            ColumnMask::FULL,
        );
    }
    worker
        .exchange(LightMode::Thread, &registry, &WorkPlaces::default())
        .unwrap();
    drop(worker);
    assert!(stop.load(Ordering::Relaxed));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match results.recv_timeout(Duration::from_millis(10)) {
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            _ => assert!(Instant::now() < deadline, "the light thread never stopped"),
        }
    }
}
