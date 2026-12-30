//! `world-check` on real worlds: missing content with its cells, mixed cells with a missing
//! half or no rule, a world never started, a world held elsewhere; nothing written.

use std::fs;

use game_persistence::TickBatch;
use game_voxel::ChunkStorage;

use super::*;
use crate::opening::OpenedStore;
use crate::opening::missing_content::tests::{
    EXTRAS, checkpoint, commit, content, database_bytes, local, opened, store,
};
use crate::test_support::TempDir;

/// A world made with the extra blocks: chunk 0 holds `aaa` in cell 1, `aaa` under stone in
/// mixed cell 3 and stone over stone in mixed cell 4 (a pair no rule allows).
fn world(worlds: &TempDir) -> BlockId {
    let OpenedStore { mut world, closer } = store(worlds, &content(&EXTRAS), None).unwrap();
    let id = |name: &str| world.registry.id_of(name).unwrap();
    let (aaa, stone) = (id("mossholm_survival:aaa"), id("mossholm_survival:stone"));
    let mut blocks = ChunkStorage::default();
    let mut parts = ChunkStorage::default();
    blocks.set(local(1), aaa);
    blocks.set(local(3), aaa);
    parts.set(local(3), stone);
    blocks.set(local(4), stone);
    parts.set(local(4), stone);
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![checkpoint(0, &blocks, Some(&parts), 1)],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    aaa
}

#[test]
fn a_world_with_missing_content_is_reported_with_its_cells_and_token() {
    let worlds = TempDir::new("check", "missing");
    let aaa = world(&worlds);
    let before = database_bytes(&worlds);
    let dir = worlds.0.join("default");
    let core = content(&[]);
    let check = check_world(&dir, &core).unwrap();
    assert_eq!(
        check.missing.block_names(),
        ["mossholm_survival:aaa", "mossholm_survival:zzz"]
    );
    assert_eq!(check.cells.get(&aaa), Some(&(2, 1)));
    assert_eq!(check.chunks, 1);
    assert_eq!(check.missing_halves_total, 1);
    assert_eq!(
        (
            check.missing_halves[0].first.as_str(),
            check.missing_halves[0].second.as_str()
        ),
        ("mossholm_survival:aaa", "mossholm_survival:stone")
    );
    assert_eq!(check.invalid_pairs_total, 1);
    assert!(check.needs_action());
    // The token the server asks for.
    let asked = store(&worlds, &core, None).unwrap_err();
    assert_eq!(
        check.token.as_ref(),
        Some(asked.needs_consent_for().unwrap().1)
    );
    let text = check.to_text();
    assert!(
        text.contains("mossholm_survival:aaa (id") && text.contains("action needed"),
        "{text}"
    );
    assert_eq!(database_bytes(&worlds), before, "nothing written");
    assert!(!dir.join(BACKUPS_DIR).exists());

    // With every pack nothing is missing, and both mixed cells are pairs no rule allows
    // (`aaa` is no slab either).
    let whole = check_world(&dir, &content(&EXTRAS)).unwrap();
    assert!(whole.missing.is_empty() && whole.token.is_none());
    assert_eq!(
        (whole.missing_halves_total, whole.invalid_pairs_total),
        (0, 2)
    );
    assert!(whole.needs_action());
}

/// The clock is said, and one that cannot be read is an error that names it: the world would not
/// open (ADR 0052).
#[test]
fn the_clock_is_read_or_said_unreadable() {
    let worlds = TempDir::new("check", "clock");
    let core = content(&[]);
    let OpenedStore { mut world, closer } = store(&worlds, &core, None).unwrap();
    commit(
        &mut world,
        TickBatch {
            clock: Some(77),
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    let dir = worlds.0.join("default");
    let check = check_world(&dir, &core).unwrap();
    assert_eq!(check.clock, 77);
    assert!(check.to_text().contains("world clock: 77 ticks"));

    let path = dir.join(DATABASE_FILE);
    game_persistence::set_meta_before_open(&path, MetaKey::WorldClock, "noon").unwrap();
    let error = check_world(&dir, &core).unwrap_err().to_string();
    assert!(error.contains("world_clock"), "{error}");
}

#[test]
fn a_world_held_elsewhere_is_refused_and_one_never_started_has_nothing() {
    let worlds = TempDir::new("check", "held");
    world(&worlds);
    let dir = worlds.0.join("default");
    let held = opened(&worlds);
    assert!(matches!(
        check_world(&dir, &content(&[])),
        Err(WorldCheckError::Locked(_))
    ));
    drop(held);
    assert!(check_world(&dir, &content(&[])).is_ok());

    let empty = worlds.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let check = check_world(&empty, &content(&[])).unwrap();
    assert!(check.never_started && !check.needs_action());
    assert!(
        fs::read_dir(&empty).unwrap().next().is_none(),
        "nothing created"
    );
}

/// The token is the server's whatever the path's case (Windows), and a world without a lock
/// file is checked but said unlocked (review of steps 6-7).
#[test]
fn the_token_follows_the_worlds_real_name_and_an_unlocked_check_says_so() {
    let worlds = TempDir::new("check", "names");
    world(&worlds);
    let core = content(&[]);
    let asked = store(&worlds, &core, None).unwrap_err();
    let token = asked.needs_consent_for().unwrap().1.clone();
    let dir = worlds.0.join("default");
    #[cfg(windows)]
    {
        let typed = check_world(&worlds.0.join("DEFAULT"), &core).unwrap();
        assert_eq!(typed.token.as_ref(), Some(&token), "the real folder name");
    }
    let checked = check_world(&dir, &core).unwrap();
    assert_eq!(checked.token.as_ref(), Some(&token));
    assert!(!checked.unlocked);
    fs::remove_file(dir.join(LOCK_FILE)).unwrap();
    let unlocked = check_world(&dir, &core).unwrap();
    assert!(unlocked.unlocked);
    assert!(unlocked.to_text().contains("checked unlocked"));
    assert!(!dir.join(LOCK_FILE).exists(), "never created");
}

/// A block whose support went inside its chunk is counted: it falls at that chunk's next load
/// (ADR 0038).
#[test]
fn the_blocks_that_no_longer_stand_are_counted() {
    let worlds = TempDir::new("check", "falls");
    let mut files: Vec<(String, String)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .map(|(file, src)| ((*file).to_owned(), (*src).to_owned()))
        .collect();
    files.push((
        "zz_pillar.ron".to_owned(),
        "(color: (3, 3, 3), components: [requires_support(side: below)])".to_owned(),
    ));
    files.sort();
    let content = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let OpenedStore { mut world, closer } = store(&worlds, &content, None).unwrap();
    let pillar = world.registry.id_of("mossholm_survival:zz_pillar").unwrap();
    let stone = world.registry.id_of("mossholm_survival:stone").unwrap();
    let mut blocks = ChunkStorage::default();
    // One standing on stone, two in the air (one on the other).
    blocks.set(local(1), stone);
    blocks.set(local(1 + 32 * 32), pillar);
    blocks.set(local(5 + 32 * 32), pillar);
    blocks.set(local(5 + 2 * 32 * 32), pillar);
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![checkpoint(0, &blocks, None, 1)],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    let check = check_world(&worlds.0.join("default"), &content).unwrap();
    // The scan sees the lower floating pillar; the one on it falls in the cascade.
    assert_eq!(check.falls, 1);
    assert!(check.to_text().contains("blocks that no longer stand: 1"));
}

/// A fluid among the blocks, as a type that became one in an update leaves: the load would
/// refuse the chunk, so the check names it.
#[test]
fn a_fluid_among_the_blocks_is_unreadable() {
    let worlds = TempDir::new("check", "fluids");
    let content = content(&[]);
    let OpenedStore { mut world, closer } = store(&worlds, &content, None).unwrap();
    let key = world
        .registry
        .resolve_name("mossholm_survival:water")
        .unwrap();
    let mut blocks = ChunkStorage::default();
    blocks.set(local(1), world.registry.id_of(&key).unwrap());
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![checkpoint(0, &blocks, None, 1)],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    let check = check_world(&worlds.0.join("default"), &content).unwrap();
    assert_eq!(check.unreadable.len(), 1, "{:?}", check.unreadable);
    assert!(check.needs_action());
}
