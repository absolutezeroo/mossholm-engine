//! One generation for every realm (ADR 0109): the same place in two of them is two chunks, each from its own land,
//! and the bounds of a tick are not multiplied by the realms.

use game_persistence::{ChunkKey, DbSettings, RealmId, Request, TickBatch, WorldDb};
use game_voxel::ChunkRevision;

use super::*;
use crate::realm::{InRealm, RealmChunk, open_realm};
use crate::test_support::{TempDir, uniform_checkpoint};

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

/// What the other realm's generator makes everywhere: never what [`uniform_at`] makes around [`HERE`].
const ELSEWHERE: BlockId = BlockId(777);

fn number() -> RealmId {
    RealmId::new(3).unwrap()
}

/// Opens a second realm, its land from `generator`.
fn open_other(app: &mut App, generator: ChunkGenerator) -> Entity {
    let realm = open_realm(app.world_mut(), number());
    app.world_mut().entity_mut(realm).insert(generator);
    realm
}

fn add_stream_in(app: &mut App, realm: RealmId, centre: ChunkPos) -> Entity {
    let mut stream = ChunkStream::new(&StreamingLimits {
        interest: SMALL,
        ..StreamingLimits::default()
    });
    stream.chunks_mut().set_centre(centre);
    app.world_mut().spawn((stream, InRealm(realm))).id()
}

/// The blocks at `pos` of the realm of entity `realm`.
fn blocks_of(app: &App, realm: Entity, pos: ChunkPos) -> Option<&ChunkStorage> {
    app.world().get::<RealmBlocks>(realm).unwrap().chunk(pos)
}

/// How many chunks of `realm` are being made around [`HERE`].
fn making(app: &App, realm: RealmId) -> usize {
    let generation = app.world().resource::<ChunkGeneration>();
    (SMALL.wanted(HERE).into_iter())
        .filter(|&pos| generation.in_progress(RealmChunk::new(realm, pos)))
        .count()
}

/// Each realm is filled where its own players are, by its own generator.
#[test]
fn the_same_place_of_two_realms_is_two_chunks() {
    let (generator, _) = counting();
    let mut app = app(generator, WorldLimits::default());
    let other = open_other(
        &mut app,
        ChunkGenerator::from_fn(|_| ChunkStorage::Uniform(ELSEWHERE)),
    );
    add_stream_in(&mut app, number(), HERE);
    let wanted = SMALL.wanted(HERE);
    let filled = |app: &App| {
        (wanted.iter()).all(|&pos| blocks_of(app, other, pos).is_some()) && in_progress(app) == 0
    };
    tick_until(&mut app, filled);
    assert_eq!(loaded(&app), [], "nobody is in the main realm");

    add_stream(&mut app, SMALL, HERE);
    tick_until(&mut app, |app| loaded(app).len() == wanted.len());
    let main = app.world().main_state::<RealmBlocks>().unwrap();
    for &pos in &wanted {
        assert_eq!(main.chunk(pos), Some(&uniform_at(pos)));
        let elsewhere = blocks_of(&app, other, pos);
        assert_eq!(elsewhere, Some(&ChunkStorage::Uniform(ELSEWHERE)));
    }
}

/// A chunk saved in one realm comes back there, and is not taken for the one at the same place of the other.
#[test]
fn a_saved_chunk_is_read_back_in_its_realm_alone() {
    let temp = TempDir::new("world", "realms");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let mut saved = uniform_checkpoint(HERE, ChunkRevision(3), BlockId(2));
    saved.chunk = ChunkKey::of(number(), HERE).unwrap();
    client
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![saved],
            ..Default::default()
        }))
        .unwrap();

    let (generator, _) = counting();
    let mut app = app(generator, WorldLimits::default());
    app.insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
    let other = open_other(
        &mut app,
        ChunkGenerator::from_fn(|pos| {
            assert_ne!(pos, HERE, "generated over a saved chunk");
            ChunkStorage::Uniform(ELSEWHERE)
        }),
    );
    add_stream(&mut app, SMALL, HERE);
    add_stream_in(&mut app, number(), HERE);
    tick_until(&mut app, |app| {
        loaded(app).contains(&HERE) && blocks_of(app, other, HERE).is_some()
    });
    let main = app.world().main_state::<RealmBlocks>().unwrap();
    assert_eq!(main.chunk(HERE), Some(&uniform_at(HERE)));
    let read = blocks_of(&app, other, HERE);
    assert_eq!(read, Some(&ChunkStorage::Uniform(BlockId(2))));
    let saves = app.world().resource::<ChunkSaves>();
    assert!(saves.of(number()).is_on_disk(HERE));
    assert!(!saves.of(RealmId::MAIN).is_on_disk(HERE));
    drop(app);
    writer.shutdown().unwrap();
}

/// The caps are the server's: two realms have together what one has alone, and the nearest chunks of both go first.
#[test]
fn the_realms_share_the_tasks_of_a_tick() {
    let (generator, gate, _) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 6,
        generation_max_tasks: 12,
        ..WorldLimits::default()
    };
    let mut app = app(generator.clone(), limits);
    open_other(&mut app, generator);
    add_stream(&mut app, SMALL, HERE);
    add_stream_in(&mut app, number(), HERE);
    // A column of three layers of each: both are as near.
    tick(&mut app);
    assert_eq!(
        (making(&app, RealmId::MAIN), making(&app, number())),
        (3, 3)
    );
    for _ in 0..5 {
        tick(&mut app);
        assert!(in_progress(&app) <= 12, "{}", in_progress(&app));
    }
    assert_eq!(in_progress(&app), 12);
    gate.open();
}

/// A player of one realm keeps nothing being made at the same place of another.
#[test]
fn a_chunk_is_wanted_by_the_players_of_its_realm_alone() {
    let (generator, gate, _) = gated();
    let mut app = app(generator.clone(), WorldLimits::default());
    open_other(&mut app, generator);
    let leaves = add_stream(&mut app, SMALL, HERE);
    add_stream_in(&mut app, number(), HERE);
    tick_until(&mut app, |app| {
        making(app, RealmId::MAIN) > 0 && making(app, number()) > 0
    });
    app.world_mut().despawn(leaves);
    tick(&mut app);
    assert_eq!(making(&app, RealmId::MAIN), 0);
    assert!(making(&app, number()) > 0);
    gate.open();
}

/// Each realm unloads what none of its own players wants: one at the same place of another keeps nothing.
#[test]
fn a_chunk_is_unloaded_from_the_realm_its_players_left() {
    let limits = WorldLimits {
        unload_delay_ticks: 5,
        ..WorldLimits::default()
    };
    let (generator, _) = counting();
    let mut app = app(generator.clone(), limits);
    let other = open_other(&mut app, generator);
    let leaves = add_stream(&mut app, SMALL, HERE);
    let stays = add_stream_in(&mut app, number(), HERE);
    let wanted = SMALL.wanted(HERE);
    let all = |app: &App, realm| (wanted.iter()).all(|&pos| blocks_of(app, realm, pos).is_some());
    tick_until(&mut app, |app| {
        loaded(app).len() == wanted.len() && all(app, other)
    });
    app.world_mut().despawn(leaves);
    tick_until(&mut app, |app| loaded(app).is_empty());
    assert!(all(&app, other));
    app.world_mut().despawn(stays);
    tick_until(&mut app, |app| {
        let blocks = app.world().get::<RealmBlocks>(other).unwrap();
        blocks.chunk_positions().next().is_none()
    });
}

/// Everything is near for who comes to a realm: it would all go before what is far from who walks elsewhere. It has a quarter of
/// the places, to the end of a column, while somebody else waits, and all that are left once nobody does.
#[test]
fn arrivals_leave_places_to_who_walks_elsewhere() {
    let (generator, gate, _) = gated();
    let limits = WorldLimits {
        generation_tasks_per_tick: 12,
        generation_max_tasks: 12,
        ..WorldLimits::default()
    };
    let mut app = app(generator.clone(), limits);
    open_other(&mut app, generator);
    let walks = add_stream(&mut app, SMALL, HERE);
    gate.open();
    tick_until(&mut app, |app| {
        loaded(app).len() == SMALL.wanted(HERE).len() && in_progress(app) == 0
    });
    gate.0.store(false, Ordering::SeqCst);

    let arrives = |app: &mut App| {
        let comes = add_stream_in(app, number(), HERE);
        let mut stream = app.world_mut().get_mut::<ChunkStream>(comes).unwrap();
        let shown = stream.of_next_land();
        *stream = shown;
        stream.chunks_mut().set_centre(HERE);
        assert!(stream.is_arriving());
        comes
    };
    let comes = arrives(&mut app);
    let mut stream = app.world_mut().get_mut::<ChunkStream>(walks).unwrap();
    stream.chunks_mut().set_centre(ChunkPos::new(2, 0, 0));
    tick(&mut app);
    assert_eq!(in_progress(&app), 12);
    let theirs = making(&app, number());
    assert!((3..6).contains(&theirs), "{theirs}");

    // Once nobody walks any more, they have every place.
    gate.open();
    tick_until(&mut app, |app| {
        let stream = app.world().get::<ChunkStream>(comes).unwrap();
        !stream.is_arriving() && in_progress(app) == 0
    });
    app.world_mut().despawn(comes);
    gate.0.store(false, Ordering::SeqCst);
    let world = app.world_mut();
    let realm = crate::realm::entity_of(world, number()).unwrap();
    world.entity_mut(realm).insert(RealmBlocks::default());
    arrives(&mut app);
    tick(&mut app);
    assert_eq!(making(&app, number()), 12);
    gate.open();
}
