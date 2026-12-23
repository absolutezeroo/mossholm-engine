//! The world database under the pipeline: explored chunks are saved and come back without
//! the generator; a failed load is retried after its back-off and never generated over.

use game_persistence::{DbSettings, Request, TickBatch, WorldDb};
use game_voxel::{ChunkRevision, LocalPos};

use super::*;
use crate::test_support::{TempDir, uniform_checkpoint};

/// Fix of the S4b-5c review, failed before (the streams' generation cursor had passed the
/// chunks whose load failed, so after their back-off nothing acquired them again and a
/// player standing still got no more chunks): loads fail for a while (a closed load queue
/// stands for any passing failure), nothing is generated over them, then loads work again and
/// the saved chunk reaches the idle stream, read from the database.
#[test]
fn a_failed_load_is_retried_after_its_back_off_and_never_generated_over() {
    let closed_dir = TempDir::new("world", "retry-closed");
    let live_dir = TempDir::new("world", "retry-live");
    // A database already closed: every load answers `Closed`.
    let closed = WorldDb::open(&closed_dir.db(), DbSettings::default()).unwrap();
    let closed_loads = closed.loads.clone();
    closed.writer.shutdown().unwrap();
    // The live one holds the chunk at the stream's centre.
    let centre = ChunkPos::new(0, 0, 0);
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&live_dir.db(), DbSettings::default()).unwrap();
    client
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(centre, ChunkRevision(3), BlockId(2))],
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
    app.insert_resource(WorldLoads(closed_loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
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
    app.insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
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
}

/// Step S4b-6a, failed before (a chunk never edited was never saved, so every visit generated
/// it again, and a later generator would change what players had seen): the chunks a stream
/// explores get their first save from the checkpoint scheduler; after a restart they are read
/// back from the world database, the generator never called.
#[test]
fn explored_chunks_are_saved_and_load_back_without_the_generator() {
    let temp = TempDir::new("world", "explored");
    let path = temp.db();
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
        .insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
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
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&path, DbSettings::default()).unwrap();
    let (generator, calls) = counting();
    let mut second = app(generator, WorldLimits::default());
    // Where session 1 left it: from 0, the first save would be refused (`ClockBack`).
    let clock = crate::world::WorldClock::saved(&mut client).unwrap();
    second
        .insert_resource(clock)
        .insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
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
}

/// A load's back-off lasts exactly `chunk_load_retry_ticks` from the failure: still on one
/// tick before, over at the delay, also across the tick counter's wrap.
#[test]
fn a_back_off_lasts_exactly_its_delay() {
    let pos = ChunkPos::new(1, 0, 0);
    for failed in [Tick(10), Tick(u32::MAX - 1)] {
        let mut generation = ChunkGeneration::default();
        generation.back_off_from(pos, failed);
        let at = |after: u32| Tick(failed.0.wrapping_add(after));
        assert!(
            !generation.expire_back_offs(at(4), 5),
            "{failed:?}: one tick early"
        );
        assert!(generation.backing_off(pos));
        assert!(
            generation.expire_back_offs(at(5), 5),
            "{failed:?}: at the delay"
        );
        assert!(!generation.backing_off(pos));
    }
}

/// ADR 0038 through the real pipeline (`collect_generated`, `unload_idle_chunks`): a saved
/// chunk holding a block whose support is gone brings it as a catch-up candidate when it
/// loads; a generated chunk holding the same does not (its interior is the generator's); the
/// candidate goes when the chunk unloads.
#[test]
fn a_loaded_chunk_owes_its_floating_block_and_forgets_it_when_unloaded() {
    let mut files: Vec<(String, String)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .map(|(file, src)| ((*file).to_owned(), (*src).to_owned()))
        .collect();
    files.push((
        "zz_pillar.ron".to_owned(),
        "(color: (3, 3, 3), components: [requires_support(side: below)])".to_owned(),
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let pillar = registry.id_of("mossholm_survival:zz_pillar").unwrap();
    let floating = LocalPos::new(3, 5, 3).unwrap();
    let with_pillar = move || {
        let mut chunk = ChunkStorage::default();
        chunk.set(floating, pillar);
        chunk
    };

    let temp = TempDir::new("world", "catch-up");
    let centre = ChunkPos::new(0, 0, 0);
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    client
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![crate::test_support::checkpoint_of(
                centre,
                ChunkRevision(1),
                &with_pillar(),
            )],
            ..Default::default()
        }))
        .unwrap();
    // Every other chunk is generated with the same floating pillar.
    let generator = ChunkGenerator::from_fn(move |_| with_pillar());
    let mut app = app(generator, WorldLimits::default());
    app.insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::of(
            Arc::new(registry),
        )));
    let stream = add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| {
        loaded(app).len() == SMALL.wanted(centre).len()
    });
    let catch_up = &app.world().resource::<crate::edit::BlockUpdates>().catch_up;
    assert_eq!(catch_up.candidates(), 1, "the saved chunk's pillar only");

    // The stream moves far away: the chunk unloads and forgets what it owed.
    move_stream(&mut app, stream, ChunkPos::new(40, 0, 40));
    tick_until(&mut app, |app| !loaded(app).contains(&centre));
    assert_eq!(
        app.world()
            .resource::<crate::edit::BlockUpdates>()
            .catch_up
            .candidates(),
        0
    );
    drop(app);
    writer.shutdown().unwrap();
}

/// Step K16: a chunk that leaves the loaded world says when, and comes back where the time it was away
/// took its blocks, which is then on disk.
#[test]
fn time_goes_on_for_a_chunk_that_is_not_loaded() {
    use crate::edit::{BlockUpdates, TimedRules, TimedWorld};
    use crate::world::WorldClock;

    let mut files = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "zz_sprout.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 2) }, components: [
            timed(property: \"stage\", stages: [s(1)])])",
    ));
    let packs = game_content::test_support::shipped_with(&files).unwrap();
    let registry = packs.registry;
    let stage = |stage: u16| {
        let key = format!("mossholm_survival:zz_sprout[stage={stage}]");
        registry.id_of(&key).unwrap()
    };
    let (first, last) = (stage(0), stage(2));
    let rules = TimedRules::new(&packs.timed, &registry, TimedWorld::default());
    let rules = Arc::new(rules);

    let temp = TempDir::new("world", "timed");
    let centre = ChunkPos::new(0, 0, 0);
    let cell = LocalPos::new(3, 5, 3).unwrap();
    let mut sown = ChunkStorage::default();
    sown.set(cell, first);
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    client
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![crate::test_support::checkpoint_of(
                centre,
                ChunkRevision(1),
                &sown,
            )],
            ..Default::default()
        }))
        .unwrap();
    let generator = ChunkGenerator::from_fn(|_| ChunkStorage::default());
    let mut app = app(generator, WorldLimits::default());
    let saved = crate::world::SavedBlocks::of(Arc::new(registry)).aging(Arc::clone(&rules));
    app.insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads.clone()))
        .insert_resource(crate::world::WorldBlocks(saved));
    app.world_mut().resource_mut::<BlockUpdates>().timed.rules = rules;
    let stored = |_: &App| {
        let key = game_persistence::ChunkKey::of(centre).unwrap();
        loads.load_blocking(key).unwrap().unwrap()
    };
    let followed = |app: &App| app.world().resource::<BlockUpdates>().timed.len();

    let stream = add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    assert_eq!(followed(&app), 1);
    tick_until(&mut app, |app| stored(app).timed.cells.len() == 1);

    let far = ChunkPos::new(40, 0, 40);
    move_stream(&mut app, stream, far);
    tick_until(&mut app, |app| !loaded(app).contains(&centre));
    assert_eq!(followed(&app), 0);
    tick_until(&mut app, |app| stored(app).timed.released.is_some());

    let clock = app.world().resource::<WorldClock>().ticks();
    app.insert_resource(WorldClock::at(clock + 1_000));
    move_stream(&mut app, stream, centre);
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    let world = app.world().resource::<VoxelWorld>();
    assert_eq!(world.block(centre.block(cell)), Some(last));
    let messages = app.world().resource::<ChunkMessages>();
    assert_eq!(messages.revision(centre), Some(ChunkRevision(2)));
    assert_eq!(followed(&app), 0, "it stays as it is");
    tick_until(&mut app, |app| {
        let stored = stored(app);
        stored.edits.len() == 1 && stored.timed == game_persistence::StoredTimed::default()
    });
    drop(app);
    writer.shutdown().unwrap();
}
