//! `world-check` on real worlds: missing content with its cells, mixed cells with a missing
//! half or no rule, a world never started, a world held elsewhere; nothing written.

use std::fs;

use game_persistence::TickBatch;
use game_voxel::ChunkStorage;

use super::*;
use crate::test_support::TempDir;
use crate::world::OpenedStore;
use crate::world::missing_content::tests::{
    EXTRAS, checkpoint, commit, content, database_bytes, local, opened, store,
};

/// A world made with the extra blocks: chunk 0 holds `aaa` in cell 1, `aaa` under stone in
/// mixed cell 3 and stone over stone in mixed cell 4 (a pair no rule allows).
fn world(worlds: &TempDir) -> BlockId {
    let OpenedStore { mut world, closer } = store(worlds, &content(&EXTRAS), None).unwrap();
    let id = |name: &str| world.registry.id_of(name).unwrap();
    let (aaa, stone) = (id("mossholm:aaa"), id("mossholm:stone"));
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
        ["mossholm:aaa", "mossholm:zzz"]
    );
    assert_eq!(check.cells.get(&aaa), Some(&(2, 1)));
    assert_eq!(check.chunks, 1);
    assert_eq!(check.missing_halves_total, 1);
    assert_eq!(
        (
            check.missing_halves[0].first.as_str(),
            check.missing_halves[0].second.as_str()
        ),
        ("mossholm:aaa", "mossholm:stone")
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
        text.contains("mossholm:aaa (id") && text.contains("action needed"),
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
