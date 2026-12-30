//! A removal cut short, and packs that come and go around it.

use game_persistence::{TickBatch, WorldProbe};
use game_voxel::{BlockId, ChunkStorage};

use super::{
    EXTRAS, backups, checkpoint, commit, content, local, opened, read, removed, sql, store,
    world_with_extras,
};
use crate::opening::missing_content::marker::removed_text;
use crate::opening::missing_content::*;
use crate::test_support::{TempDir, worlds_config};

/// A crash after the marker was written: the next open resumes, asks nothing, makes no second
/// backup, and ends as an uninterrupted removal.
#[test]
fn an_interrupted_removal_resumes_without_asking_or_a_new_backup() {
    let worlds = TempDir::new("missing", "resumed");
    let (_, _, stone) = world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    // What a crash right after the marker leaves.
    let world = opened(&worlds);
    let plan = check_missing_content(&world, &core, Some(&token)).unwrap();
    let RemovalPlan(Plan::Remove { marker, .. }) = plan else {
        panic!("{plan:?}")
    };
    let OpenedStore { mut world, closer } = open_world_database(
        &worlds_config(&worlds.0).world_store_settings(),
        world,
        &core,
    )
    .unwrap();
    world
        .database
        .0
        .set_meta_blocking(MetaKey::ContentRemoval, marker_text(&marker))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    assert_eq!(backups(&worlds).len(), 1);

    let OpenedStore { world, closer } = store(&worlds, &core, None).unwrap();
    let blocks = read(&world, 0).0;
    assert_eq!(
        (blocks.get(local(1)), blocks.get(local(2))),
        (BlockId::AIR, stone)
    );
    assert_eq!(read(&world, 2).0.get(local(9)), BlockId::AIR);
    drop(world);
    closer.close().unwrap();
    assert_eq!(backups(&worlds).len(), 1, "no second backup");
}

/// A pack back after its blocks were removed gets its ids back, not its blocks, and its ids
/// leave `removed_blocks`: losing it again asks again.
#[test]
fn a_pack_back_after_a_removal_leaves_the_removed_ids_and_asks_again_if_lost() {
    let worlds = TempDir::new("missing", "back");
    let (aaa, _, _) = world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    let OpenedStore { world, closer } = store(&worlds, &core, Some(&token)).unwrap();
    drop(world);
    closer.close().unwrap();

    // The packs back: same ids, no block came back, the ids no longer removed.
    let with = content(&EXTRAS);
    let OpenedStore { mut world, closer } = store(&worlds, &with, None).unwrap();
    assert_eq!(world.registry.id_of("mossholm_survival:aaa"), Some(aaa));
    assert_eq!(read(&world, 0).0.get(local(1)), BlockId::AIR);
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::RemovedBlocks)
            .unwrap(),
        Some(removed_text(&removed(1, &[])))
    );
    // A block of it placed again, then the pack lost again: missing content again.
    let mut chunk = ChunkStorage::default();
    chunk.set(local(5), aaa);
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![checkpoint(7, &chunk, None, 1)],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    let again = store(&worlds, &core, None).unwrap_err();
    assert_eq!(
        again.needs_consent_for().unwrap().0.block_names(),
        ["mossholm_survival:aaa", "mossholm_survival:zzz"]
    );
    // The token of the first removal, still in a service's command line: refused, the same
    // set though it is (Forge 1.12's sticky flag).
    assert!(matches!(
        store(&worlds, &core, Some(&token)).unwrap_err(),
        MissingContentError::WrongToken { .. }
    ));
}

/// A crash between batches (the second batch's transaction refused by a trigger, as a crash
/// before its commit leaves it): the next open resumes from the first batch's cursor, asks
/// nothing, makes no second backup, and ends as an uninterrupted removal.
#[test]
fn a_removal_interrupted_between_batches_resumes_from_its_cursor() {
    let worlds = TempDir::new("missing", "between");
    let (aaa, zzz, stone) = world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    let world = opened(&worlds);
    let plan = check_missing_content(&world, &core, Some(&token)).unwrap();
    let OpenedStore { mut world, closer } = open_world_database(
        &worlds_config(&worlds.0).world_store_settings(),
        world,
        &core,
    )
    .unwrap();
    sql(
        &worlds,
        &[
            "CREATE TABLE crash_hits (n INTEGER)",
            "CREATE TRIGGER crash_second_batch BEFORE UPDATE ON world_meta \
             WHEN NEW.key = 'content_removal' BEGIN \
             INSERT INTO crash_hits VALUES (1); \
             SELECT RAISE(ABORT, 'crash') WHERE (SELECT count(*) FROM crash_hits) >= 2; END",
        ],
    );
    // Batches of one chunk: the first commits with its cursor, the second is refused.
    assert!(matches!(
        apply_removal(plan, &mut world, 1),
        Err(MissingContentError::Removal { .. })
    ));
    let marker = world
        .database
        .0
        .meta_blocking(MetaKey::ContentRemoval)
        .unwrap()
        .unwrap();
    let marker = parse_marker(&marker).unwrap();
    assert!(
        marker.cursor.is_some(),
        "a batch committed before the crash"
    );
    drop(world);
    closer.close().unwrap();
    sql(
        &worlds,
        &["DROP TRIGGER crash_second_batch", "DROP TABLE crash_hits"],
    );

    let OpenedStore { mut world, closer } = store(&worlds, &core, None).unwrap();
    let blocks = read(&world, 0).0;
    assert_eq!(
        (blocks.get(local(1)), blocks.get(local(2))),
        (BlockId::AIR, stone)
    );
    assert_eq!(read(&world, 2).0.get(local(9)), BlockId::AIR);
    assert_eq!(read(&world, 1).2, 1, "a clean chunk is never written");
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::RemovedBlocks)
            .unwrap(),
        Some(removed_text(&removed(1, &[aaa, zzz])))
    );
    drop(world);
    closer.close().unwrap();
    assert_eq!(backups(&worlds).len(), 1, "no second backup");
}

/// A pack back and another missing at the same open: the removal of the second keeps the
/// first's ids out of `removed_blocks`, so losing the first again asks again (review of
/// steps 4-5: they stayed, and came back as unseen placeholders).
#[test]
fn a_pack_back_while_another_is_removed_is_asked_again_when_lost() {
    let worlds = TempDir::new("missing", "back-and-gone");
    let (aaa, _, _) = world_with_extras(&worlds);
    let token = |content: &BlockRegistry| {
        store(&worlds, content, None)
            .unwrap_err()
            .needs_consent_for()
            .unwrap()
            .1
            .clone()
    };
    // aaa removed.
    let without_aaa = content(&["zzz.ron"]);
    let first = token(&without_aaa);
    let OpenedStore { world, closer } = store(&worlds, &without_aaa, Some(&first)).unwrap();
    drop(world);
    closer.close().unwrap();
    // aaa back and zzz missing at the same open: zzz removed.
    let without_zzz = content(&["aaa.ron"]);
    let second = token(&without_zzz);
    let OpenedStore { mut world, closer } = store(&worlds, &without_zzz, Some(&second)).unwrap();
    let zzz = world.registry.id_of("mossholm_survival:zzz").unwrap();
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::RemovedBlocks)
            .unwrap(),
        Some(removed_text(&removed(2, &[zzz])))
    );
    // aaa placed again, then lost again: asked.
    let mut chunk = ChunkStorage::default();
    chunk.set(local(5), aaa);
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![checkpoint(7, &chunk, None, 1)],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    let asked = store(&worlds, &content(&[]), None).unwrap_err();
    assert_eq!(
        asked.needs_consent_for().unwrap().0.block_names(),
        ["mossholm_survival:aaa"]
    );
}

/// A pack lost between a crash and the resumed removal is missing content of its own: the
/// removal finishes, then the world asks again rather than open with its placeholders.
#[test]
fn a_pack_lost_before_a_resumed_removal_is_asked_for() {
    let worlds = TempDir::new("missing", "lost-before-resume");
    world_with_extras(&worlds);
    let without_aaa = content(&["zzz.ron"]);
    let token = store(&worlds, &without_aaa, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    // The crash right after the marker.
    let world = opened(&worlds);
    let RemovalPlan(Plan::Remove { marker, .. }) =
        check_missing_content(&world, &without_aaa, Some(&token)).unwrap()
    else {
        panic!("a removal")
    };
    let OpenedStore { mut world, closer } = open_world_database(
        &worlds_config(&worlds.0).world_store_settings(),
        world,
        &without_aaa,
    )
    .unwrap();
    world
        .database
        .0
        .set_meta_blocking(MetaKey::ContentRemoval, marker_text(&marker))
        .unwrap();
    drop(world);
    closer.close().unwrap();

    // zzz's pack lost too before the next start: aaa's removal finishes, zzz is asked for.
    let asked = store(&worlds, &content(&[]), None).unwrap_err();
    assert_eq!(
        asked.needs_consent_for().unwrap().0.block_names(),
        ["mossholm_survival:zzz"]
    );
    let OpenedStore { mut world, closer } = store(&worlds, &without_aaa, None).unwrap();
    assert_eq!(read(&world, 0).0.get(local(1)), BlockId::AIR, "aaa removed");
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::ContentRemoval)
            .unwrap(),
        None
    );
    drop(world);
    closer.close().unwrap();
}

/// The marker is written right after the backup, before the world opens: an open that fails
/// after it (a migration, a full disk) resumes next time, without asking or backing up again.
#[test]
fn the_marker_is_written_with_the_backup_before_the_world_opens() {
    let worlds = TempDir::new("missing", "marker-first");
    world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    // The check alone, then a crash before the database opens.
    check_missing_content(&opened(&worlds), &core, Some(&token)).unwrap();
    let mut probe = WorldProbe::open(&worlds.0.join("default").join(DATABASE_FILE))
        .unwrap()
        .unwrap();
    assert!(probe.meta(MetaKey::ContentRemoval).unwrap().is_some());
    probe.close().unwrap();
    assert_eq!(backups(&worlds).len(), 1);

    let OpenedStore { world, closer } = store(&worlds, &core, None).unwrap();
    assert_eq!(read(&world, 0).0.get(local(1)), BlockId::AIR);
    drop(world);
    closer.close().unwrap();
    assert_eq!(backups(&worlds).len(), 1, "no second backup");
}
