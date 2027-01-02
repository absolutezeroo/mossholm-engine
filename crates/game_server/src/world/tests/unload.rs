//! Unloading: an idle chunk goes after its delay, never a pinned one, never before everything
//! about it is on disk (its first save, its journal rows confirmed), never a modified one once
//! the saves halted; the full alert of the modified chunks' cap.

use crate::mechanisms::EditRecord;
use crate::realm::RealmBlocks;
use game_persistence::{ChunkKey, DbSettings, RealmId, WorldDb};
use game_voxel::{BlockPos, ChunkRevision, LocalPos};

use super::*;
use crate::test_support::{TempDir, WriteLock, shipped_generator};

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
    let mut app = app(ChunkGenerator::new(Arc::new(shipped_generator())), limits);
    let home = ChunkPos::new(0, 2, 0);
    let pinned = ChunkPos::new(0, 2, 1);
    app.insert_main(ChunkResidency::pinned([pinned].into_iter().collect()));
    let stream = add_stream(&mut app, SMALL, home);
    let first = SMALL.wanted(home);
    tick_until(&mut app, |app| loaded(app).len() == first.len());
    let original = app.world().main_state::<ChunkMessages>().unwrap().clone();

    // An edit in `home`: the block changes, the cached message is re-encoded at revision 1.
    let edited_block = home.block(LocalPos::new(1, 2, 3).unwrap());
    // As the edit handler does: marked modified first, then the cache bumped.
    let world = app.world_mut();
    let mut residency = world.main_state_mut::<ChunkResidency>().unwrap();
    residency.mark_modified(home);
    set_and_bump(world, edited_block, BlockId(1)).unwrap();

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
    let world = app.world().main_state::<RealmBlocks>().unwrap();
    assert!(
        unwanted.iter().all(|&p| world.chunk(p).is_some()),
        "too early"
    );
    tick_until(&mut app, |app| {
        let world = app.world().main_state::<RealmBlocks>().unwrap();
        unwanted.iter().all(|&p| world.chunk(p).is_none())
    });
    let world = app.world().main_state::<RealmBlocks>().unwrap();
    assert_eq!(world.block(edited_block), Some(BlockId(1)), "edited: kept");
    assert!(world.chunk(pinned).is_some(), "pinned: kept");
    let messages = app.world().main_state::<ChunkMessages>().unwrap();
    assert_eq!(messages.revision(home), Some(ChunkRevision(1)));
    assert!(unwanted.iter().all(|&p| !messages.0.contains_key(&p)));
    assert!(app.world().main_state::<ChunkResidency>().unwrap().unloaded >= unwanted.len() as u64);

    // Back home: regenerated, identical bytes; the edit is still there.
    move_stream(&mut app, stream, home);
    tick_until(&mut app, |app| {
        let world = app.world().main_state::<RealmBlocks>().unwrap();
        first.iter().all(|&p| world.chunk(p).is_some())
    });
    let messages = app.world().main_state::<ChunkMessages>().unwrap();
    for &pos in &unwanted {
        assert_eq!(messages.0.get(&pos), original.0.get(&pos), "{pos:?}");
    }
    assert_eq!(
        app.world()
            .main_state::<RealmBlocks>()
            .unwrap()
            .block(edited_block),
        Some(BlockId(1))
    );
}

/// An idle chunk is never unloaded before everything about it is confirmed on
/// disk. The writer is stalled by a write lock another connection holds: the explored chunks
/// nobody wants any more stay loaded past the delay, waiting for their first save; once the
/// writer commits them, they are unloaded, and the database holds them.
#[test]
fn an_idle_chunk_waits_for_its_saves_before_it_is_unloaded() {
    let temp = TempDir::new("world", "unload");
    let path = temp.db();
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
    // Readers go on (WAL): the chunks are looked up, found missing and generated.
    let blocker = WriteLock::hold(&path);

    let delay = 5;
    let limits = WorldLimits {
        unload_delay_ticks: delay,
        ..WorldLimits::default()
    };
    let (generator, _calls) = counting();
    let mut app = app(generator, limits);
    app.insert_resource(WorldDatabase(client))
        .insert_resource(WorldLoads(loads.clone()))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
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
            .all(|&pos| saves.of(RealmId::MAIN).needs_first_save(pos)
                || saves.of(RealmId::MAIN).is_unconfirmed(pos))
    );
    assert_eq!(
        app.world().main_state::<ChunkResidency>().unwrap().unloaded,
        0
    );

    // The writer commits: the confirmed chunks are unloaded.
    blocker.release();
    tick_until(&mut app, |app| loaded(app).is_empty());
    for &pos in &wanted {
        let stored = loads
            .load_blocking(ChunkKey::main(pos).unwrap())
            .unwrap()
            .unwrap_or_else(|| panic!("{pos:?} unloaded but not saved"));
        assert_eq!(stored.blob.decode().unwrap(), uniform_at(pos), "{pos:?}");
    }
    drop(app);
    writer.shutdown().unwrap();
}

/// As the edit handler does: `cell` set to `block` by the first player (chunk marked modified
/// first, in that player's quota, cache bumped, the edit journaled). Returns the chunk's new
/// revision.
fn edit_cell(app: &mut App, cell: BlockPos, block: BlockId) -> ChunkRevision {
    let world = app.world_mut();
    let mut residency = world.main_state_mut::<ChunkResidency>().unwrap();
    residency.mark_modified_by(cell.chunk(), Some(game_protocol::PlayerId::FIRST));
    let revision = set_and_bump(world, cell, block).unwrap();
    world
        .resource_mut::<ChunkSaves>()
        .of_mut(RealmId::MAIN)
        .record(
            [EditRecord {
                pos: cell,
                revision,
                block,
                second: game_voxel::BlockId::AIR,
                fluid: game_voxel::BlockId::AIR,
            }],
            DEFAULT_CHECKPOINT_EDITS,
            Tick(0),
        );
    revision
}

/// `cell` set to `block`, and the message of its chunk brought up to date: its new revision.
fn set_and_bump(world: &mut World, cell: BlockPos, block: BlockId) -> Option<ChunkRevision> {
    let mut chunks = world.query::<(&mut ChunkMessages, &mut RealmBlocks)>();
    let (mut messages, mut voxels) = chunks.single_mut(world).unwrap();
    voxels.set_block(cell, block);
    crate::edit::bump_cached_chunk(&mut messages, &voxels, cell.chunk())
}

/// An edited chunk nobody wants unloads once its edits are confirmed on disk,
/// never before (the writer is stalled by a write lock another connection holds, so its
/// journal row stays unconfirmed), leaves the modified set, and a player coming back gets it
/// from the database with the edit, without a generator call.
#[test]
fn an_edited_chunk_unloads_once_its_edits_are_on_disk_and_loads_back_edited() {
    let temp = TempDir::new("world", "edited");
    let path = temp.db();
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
        .insert_resource(WorldLoads(loads))
        .insert_resource(crate::world::WorldBlocks(crate::world::SavedBlocks::Any));
    let centre = ChunkPos::new(0, 0, 0);
    let wanted = SMALL.wanted(centre);
    let stream = add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| {
        let saves = app.world().resource::<ChunkSaves>();
        loaded(app).len() == wanted.len()
            && wanted.iter().all(|&pos| {
                !saves.of(RealmId::MAIN).needs_first_save(pos)
                    && !saves.of(RealmId::MAIN).is_unconfirmed(pos)
            })
    });

    // The writer stalls, then a block of the centre chunk is edited: a journal row only (the
    // chunk has its first save), unconfirmed.
    let blocker = WriteLock::hold(&path);
    let cell = centre.block(LocalPos::new(1, 2, 3).unwrap());
    let edited = BlockId(2);
    let revision = edit_cell(&mut app, cell, edited);
    assert_eq!(
        app.world()
            .resource::<ChunkSaves>()
            .of(RealmId::MAIN)
            .journal_rows(centre),
        1
    );
    let quota = |app: &App| {
        app.world()
            .main_state::<ChunkResidency>()
            .unwrap()
            .modified_by(game_protocol::PlayerId::FIRST)
    };
    assert_eq!(quota(&app), 1, "in its first editor's quota");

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
    assert!(
        app.world()
            .resource::<ChunkSaves>()
            .of(RealmId::MAIN)
            .is_unconfirmed(centre)
    );

    // The writer commits: the edited chunk unloads and leaves the modified set.
    blocker.release();
    tick_until(&mut app, |app| loaded(app).is_empty());
    assert_eq!(
        app.world()
            .main_state::<ChunkResidency>()
            .unwrap()
            .modified_len(),
        0
    );
    // Unloaded, it is out of the player's quota too.
    assert_eq!(quota(&app), 0);

    // Back: every chunk loads from the database, the edit with it.
    calls.lock().unwrap().clear();
    add_stream(&mut app, SMALL, centre);
    tick_until(&mut app, |app| loaded(app).len() == wanted.len());
    assert!(calls.lock().unwrap().is_empty(), "nothing generated");
    assert_eq!(
        app.world().main_state::<RealmBlocks>().unwrap().block(cell),
        Some(edited)
    );
    assert_eq!(
        app.world()
            .main_state::<ChunkMessages>()
            .unwrap()
            .revision(centre),
        Some(revision)
    );
    drop(app);
    writer.shutdown().unwrap();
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
            .main_state_mut::<ChunkResidency>()
            .unwrap()
            .mark_modified(centre);
        let mut saves = app.world_mut().resource_mut::<ChunkSaves>();
        saves.of_mut(RealmId::MAIN).mark_on_disk(centre, 0);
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
