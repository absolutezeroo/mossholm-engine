//! The world database under the pipeline: explored chunks are saved and come back without
//! the generator; a failed load is retried after its back-off and never generated over.

use crate::realm::{Main, RealmBlocks, RealmChunk};
use bevy::ecs::system::RunSystemOnce;
use game_persistence::{DbSettings, RealmId, Request, TickBatch, WorldDb};
use game_voxel::{ChunkRevision, LocalPos};

use super::*;
use crate::test_support::{TempDir, WriteLock, uniform_checkpoint};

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
    let world = app.world().main_state::<RealmBlocks>().unwrap();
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

/// Failed before (a chunk never edited was never saved, so every visit generated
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
            && wanted.iter().all(|&pos| {
                !saves.of(RealmId::MAIN).needs_first_save(pos)
                    && !saves.of(RealmId::MAIN).is_unconfirmed(pos)
            })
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
    let world = second.world().main_state::<RealmBlocks>().unwrap();
    for &pos in &wanted {
        assert_eq!(world.chunk(pos), Some(&uniform_at(pos)), "{pos:?}");
    }
    let saves = second.world().resource::<ChunkSaves>();
    assert!(
        wanted
            .iter()
            .all(|&pos| !saves.of(RealmId::MAIN).needs_first_save(pos)),
        "read back: on disk"
    );
    drop(second);
    writer.shutdown().unwrap();
}

/// A failed load is due again exactly `chunk_load_retry_ticks` after its failure, ten times
/// less often once the chunk is skipped, and never less than once a minute.
#[test]
fn a_failed_load_is_due_after_its_delay_and_a_skipped_one_less_often() {
    let pos = RealmChunk::main(ChunkPos::new(1, 0, 0));
    let slowest = u64::from(crate::world::MAX_LOAD_RETRY_TICKS);
    for (setting, delays) in [(5, [5, 5, 50, 50]), (400, [400, 400, slowest, slowest])] {
        let mut generation = ChunkGeneration::default();
        for (failures, delay) in (1..).zip(delays) {
            assert_eq!(generation.retry_later(pos, setting), failures);
            assert!(generation.load_failed(pos), "no stream asks for it");
            assert_eq!(generation.skipped(pos), failures >= 3, "{failures}");
            assert!(!generation.missing(pos), "it may still come");
            generation.pass(delay - 1);
            assert!(generation.due_retries(9).is_empty(), "one tick early");
            generation.pass(1);
            assert_eq!(generation.due_retries(9), [pos], "{failures}: at the delay");
            generation.retry_started(pos);
            assert!(generation.due_retries(9).is_empty(), "being acquired");
        }
    }
}

/// What `stream` sends now, its client acknowledging all of it.
fn send(app: &mut App, stream: Entity) -> Vec<ChunkPos> {
    app.world_mut()
        .run_system_once(
            move |mut streams: Query<'_, '_, &mut ChunkStream>,
                  messages: Main<'_, '_, ChunkMessages>,
                  generation: Res<'_, ChunkGeneration>| {
                let mut stream = streams.get_mut(stream).unwrap();
                let sent = stream.next_messages(&*messages, |pos| {
                    generation.not_waited_for(RealmChunk::main(pos))
                });
                if !sent.is_empty() {
                    stream.ack(u16::try_from(sent.len()).unwrap(), 0);
                }
                sent.iter()
                    .map(|message| match message {
                        WorldToClient::ChunkData { pos, .. } => *pos,
                        other => panic!("{other:?}"),
                    })
                    .collect::<Vec<ChunkPos>>()
            },
        )
        .unwrap()
}

/// Failed before: the stream sends in order and waited for ever for a chunk whose load kept
/// failing, so everything farther never came. It goes on without it after a few failures; the
/// chunk is tried again, never generated over, and goes out once it loads.
#[test]
fn a_chunk_that_does_not_load_holds_nothing_back_and_is_sent_once_it_does() {
    let temp = TempDir::new("world", "skipped");
    let centre = ChunkPos::new(0, 0, 0);
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    client
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(centre, ChunkRevision(3), BlockId(2))],
            ..Default::default()
        }))
        .unwrap();
    let (generator, calls) = counting();
    let mut app = app(generator, WorldLimits::default());
    app.insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
    let stream = add_stream(&mut app, SMALL, centre);
    // The nearest chunk failed several times already, and is due only when the test says.
    app.world_mut()
        .resource_mut::<ChunkGeneration>()
        .skip_until(RealmChunk::main(centre), u64::MAX);
    let others = SMALL.wanted(centre).len() - 1;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut sent = Vec::new();
    while sent.len() < others {
        assert!(
            Instant::now() < deadline,
            "{} of {others} chunks sent",
            sent.len()
        );
        sent.extend(send(&mut app, stream));
        tick(&mut app);
    }
    assert!(!sent.contains(&centre));

    app.world_mut()
        .resource_mut::<ChunkGeneration>()
        .skip_until(RealmChunk::main(centre), 0);
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    // `spawn_generation` ran after the chunk was integrated, in the same update.
    assert_eq!(send(&mut app, stream), [centre]);
    assert!(!calls.lock().unwrap().contains(&centre), "never generated");
    drop(app);
    writer.shutdown().unwrap();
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
    let catch_up = &app
        .world()
        .main_state::<crate::mechanisms::BlockUpdates>()
        .unwrap()
        .catch_up;
    assert_eq!(catch_up.candidates(), 1, "the saved chunk's pillar only");

    // The stream moves far away: the chunk unloads and forgets what it owed.
    move_stream(&mut app, stream, ChunkPos::new(40, 0, 40));
    tick_until(&mut app, |app| !loaded(app).contains(&centre));
    assert_eq!(
        app.world()
            .main_state::<crate::mechanisms::BlockUpdates>()
            .unwrap()
            .catch_up
            .candidates(),
        0
    );
    drop(app);
    writer.shutdown().unwrap();
}

/// A chunk that leaves the loaded world says when, and comes back where the time it was away
/// took its blocks, which is then on disk.
#[test]
fn time_goes_on_for_a_chunk_that_is_not_loaded() {
    use crate::mechanisms::{BlockUpdates, TimedRules, TimedWorld};
    use crate::world::WorldClock;

    let mut files = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "zz_sprout.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 2) }, components: [
            timed(property: \"stage\", stages: [min(10)])])",
    ));
    let packs = game_content::test_support::shipped_with(&files).unwrap();
    let registry = packs.registry;
    let stage = |stage: u16| {
        let key = format!("mossholm_survival:zz_sprout[stage={stage}]");
        registry.id_of(&key).unwrap()
    };
    let (first, last) = (stage(0), stage(2));
    let rules = TimedRules::new(&packs.rules.timed, &registry, TimedWorld::default());
    let rules = Arc::new(crate::mechanisms::ContentRules {
        timed: Arc::new(rules),
        ..Default::default()
    });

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
    let saved = crate::world::SavedBlocks::of(Arc::new(registry)).with_rules(Arc::clone(&rules));
    app.insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads.clone()))
        .insert_resource(crate::world::WorldBlocks(saved));
    let mut updates = app.world_mut().main_state_mut::<BlockUpdates>().unwrap();
    updates.follow(&rules, false);
    let stored = |_: &App| {
        let key = game_persistence::ChunkKey::main(centre).unwrap();
        loads.load_blocking(key).unwrap().unwrap()
    };
    let followed = |app: &App| {
        app.world()
            .main_state::<BlockUpdates>()
            .unwrap()
            .timed
            .len()
    };

    let stream = add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    assert_eq!(followed(&app), 1);
    tick_until(&mut app, |app| stored(app).timed.cells.len() == 1);

    // Back while the disk does not know yet that it left: loaded once it does, though nothing else
    // has the stream look for it again.
    let far = ChunkPos::new(40, 0, 40);
    let lock = WriteLock::hold(&temp.db());
    move_stream(&mut app, stream, far);
    tick_until(&mut app, |app| !loaded(app).contains(&centre));
    move_stream(&mut app, stream, centre);
    let beside = ChunkPos::new(1, 0, 0);
    tick_until(&mut app, |app| loaded(app).contains(&beside));
    assert!(!loaded(&app).contains(&centre));
    lock.release();
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    assert_eq!(followed(&app), 1);

    move_stream(&mut app, stream, far);
    tick_until(&mut app, |app| !loaded(app).contains(&centre));
    assert_eq!(followed(&app), 0);
    tick_until(&mut app, |app| stored(app).timed.released.is_some());

    let clock = app.world().resource::<WorldClock>().ticks();
    app.insert_resource(WorldClock::at(clock + 100_000));
    move_stream(&mut app, stream, centre);
    tick_until(&mut app, |app| loaded(app).contains(&centre));
    let world = app.world().main_state::<RealmBlocks>().unwrap();
    assert_eq!(world.block(centre.block(cell)), Some(last));
    let messages = app.world().main_state::<ChunkMessages>().unwrap();
    assert_eq!(messages.revision(centre), Some(ChunkRevision(2)));
    assert_eq!(followed(&app), 0, "it stays as it is");
    tick_until(&mut app, |app| {
        let stored = stored(app);
        stored.edits.len() == 1 && stored.timed == game_persistence::StoredTimed::default()
    });
    drop(app);
    writer.shutdown().unwrap();
}
