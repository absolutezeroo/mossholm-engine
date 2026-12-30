//! Copies on a real file system: what they hold, what they leave when they fail or are killed.

use std::path::PathBuf;

use game_persistence::kill_harness::ChildEnd;
use game_persistence::{DbSettings, WorldDb};

use super::super::tests::{kill_store, new_world, start};
use super::super::{DELETING_FILE, LOCK_FILE, create, list, rename};
use super::*;
use crate::opening::BACKUPS_DIR;
use crate::test_support::{TempDir, shipped_content};
use crate::world::{NAME_FILE, PREVIEW_FILE};

/// A world started and closed, whose database holds `value`; its folder.
fn started_world(temp: &TempDir, name: &str, value: &str) -> PathBuf {
    let content = shipped_content();
    let id = create(&new_world(&temp.0, name, Some(42), &content)).unwrap();
    let dir = temp.0.join(&id);
    let mut db = WorldDb::open(&dir.join(DATABASE_FILE), DbSettings::default()).unwrap();
    db.client
        .set_meta_blocking(MetaKey::CheatsUsed, value.to_owned())
        .unwrap();
    db.writer.shutdown().unwrap();
    started::write_mark(&dir, &dir.join(STARTED_FILE)).unwrap();
    dir
}

/// What the database of the world in `dir` holds.
fn value(dir: &Path) -> Option<String> {
    let mut probe = WorldProbe::open(&dir.join(DATABASE_FILE)).unwrap().unwrap();
    probe.meta(MetaKey::CheatsUsed).unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn folders(temp: &TempDir) -> Vec<String> {
    files(&temp.0)
}

#[test]
fn a_copy_holds_the_world_and_a_name_of_its_own() {
    let temp = TempDir::new("copy", "whole");
    let dir = started_world(&temp, "Home", "then");
    fs::write(dir.join(PREVIEW_FILE), b"picture").unwrap();
    fs::create_dir_all(dir.join(BACKUPS_DIR).join("old")).unwrap();
    fs::write(dir.join("notes.txt"), b"mine").unwrap();
    let before = files(&dir);

    let made = copy(&temp.0, "home").unwrap();
    assert_eq!(
        (made.id.as_str(), made.name.as_str()),
        ("home-2", "Home (2)")
    );
    let new_dir = temp.0.join(&made.id);
    assert_eq!(
        files(&new_dir),
        [
            PREVIEW_FILE,
            LOCK_FILE,
            NAME_FILE,
            WORLD_FILE,
            DATABASE_FILE,
            STARTED_FILE
        ]
    );
    assert_eq!(value(&new_dir).as_deref(), Some("then"));
    assert_eq!(fs::read(new_dir.join(PREVIEW_FILE)).unwrap(), b"picture");
    for file in [WORLD_FILE, STARTED_FILE] {
        assert_eq!(
            fs::read(new_dir.join(file)).unwrap(),
            fs::read(dir.join(file)).unwrap()
        );
    }
    assert_eq!(files(&dir), before, "the world copied is only read");
    let worlds = list(&temp.0).unwrap();
    assert_eq!(worlds.len(), 2);
    assert_eq!(worlds[0].name, "Home (2)", "played last: just made");

    // It opens as any world, and lives apart.
    let content = shipped_content();
    let opened = start(&temp.0, &made.id, &content).unwrap();
    assert_eq!((opened.created, opened.meta.seed), (false, 42));
    assert_eq!(opened.meta.name, "Home (2)");
    drop(opened);
    rename(&temp.0, &made.id, "Away").unwrap();
    assert_eq!(copy(&temp.0, "home").unwrap().name, "Home (2)");
    assert_eq!(copy(&temp.0, &made.id).unwrap().name, "Away (2)");
}

#[test]
fn a_world_never_started_is_copied_without_a_database() {
    let temp = TempDir::new("copy", "new");
    let content = shipped_content();
    create(&new_world(&temp.0, "New", Some(42), &content)).unwrap();
    let made = copy(&temp.0, "new").unwrap();
    let dir = temp.0.join(&made.id);
    assert!(!dir.join(DATABASE_FILE).exists() && !dir.join(STARTED_FILE).exists());
    assert_eq!(start(&temp.0, &made.id, &content).unwrap().meta.seed, 42);
}

#[test]
fn what_cannot_be_copied_leaves_nothing() {
    let temp = TempDir::new("copy", "refused");
    let dir = started_world(&temp, "Home", "then");
    let refused = |temp: &TempDir| {
        let error = copy(&temp.0, "home").unwrap_err();
        assert_eq!(folders(temp), ["home"], "{error}");
        error
    };
    let held = folder::lock(&dir, "home").unwrap();
    assert!(matches!(
        refused(&temp),
        StoreError::Folder(WorldFolderError::Locked { .. })
    ));
    drop(held);
    for id in ["gone", "../home"] {
        assert!(copy(&temp.0, id).is_err());
    }

    // A database that is none: found once the copy was begun, or before.
    let database = fs::read(dir.join(DATABASE_FILE)).unwrap();
    fs::write(dir.join(DATABASE_FILE), vec![7; 8192]).unwrap();
    refused(&temp);
    // Damaged in its middle: the copy is read back.
    let mut damaged = database.clone();
    let middle = damaged.len() / 2;
    damaged[middle..].fill(7);
    fs::write(dir.join(DATABASE_FILE), damaged).unwrap();
    refused(&temp);
    fs::remove_file(dir.join(DATABASE_FILE)).unwrap();
    assert!(matches!(refused(&temp), StoreError::Lost(_)));
    fs::write(dir.join(DATABASE_FILE), &database).unwrap();

    let marker = game_persistence::set_meta_before_open;
    marker(&dir.join(DATABASE_FILE), MetaKey::ContentRemoval, "()").unwrap();
    assert!(matches!(refused(&temp), StoreError::RemovalInterrupted));
}

/// The game killed at each step of a copy: a whole world or none, the world copied as it was, and nothing left once the
/// worlds are read again.
#[test]
fn a_kill_during_a_copy_leaves_a_whole_world_or_none() {
    let content = shipped_content();
    for (point, made) in [
        (COPY_MARKED, false),
        (game_persistence::failpoints::BACKUP_COPIED, false),
        (label::NAME_WRITTEN, false),
        (folder::SETTINGS_WRITTEN, false),
        (folder::SETTINGS_RENAMED, true),
        (COPY_DONE, true),
    ] {
        let temp = TempDir::new("copy", "kill");
        let dir = started_world(&temp, "Killed", "then");
        assert_eq!(
            kill_store("copy", point, 1, &temp.0),
            ChildEnd::Killed,
            "{point}"
        );
        let copy_dir = temp.0.join("killed-2");
        assert_eq!(
            list(&temp.0).unwrap().len(),
            1 + usize::from(made),
            "{point}"
        );
        if !made {
            let opened = start(&temp.0, "killed-2", &content);
            assert!(
                matches!(opened, Err(WorldFolderError::NotAWorld { .. })),
                "{point}: {opened:?}"
            );
        }
        remove_stale_copies(&temp.0);
        assert_eq!(copy_dir.exists(), made, "{point}");
        if made {
            assert!(!copy_dir.join(COPYING_FILE).exists(), "{point}");
            assert_eq!(value(&copy_dir).as_deref(), Some("then"), "{point}");
            assert!(!start(&temp.0, "killed-2", &content).unwrap().created);
        }
        assert_eq!(value(&dir).as_deref(), Some("then"), "{point}");
        assert!(
            !start(&temp.0, "killed", &content).unwrap().created,
            "{point}"
        );
    }
}

/// Only what a copy left goes: never a folder without its marker, one being filled by another game, nor a world.
#[test]
fn only_what_a_copy_left_is_removed() {
    let temp = TempDir::new("copy", "stale");
    started_world(&temp, "Home", "then");
    for id in ["mine", "held", "left", "deleting"] {
        fs::create_dir(temp.0.join(id)).unwrap();
        fs::write(temp.0.join(id).join(DATABASE_FILE), b"data").unwrap();
    }
    for id in ["held", "left"] {
        fs::write(temp.0.join(id).join(COPYING_FILE), b"").unwrap();
    }
    fs::write(temp.0.join("deleting").join(DELETING_FILE), b"").unwrap();
    // A folder of that name says nothing.
    fs::create_dir(temp.0.join("mine").join(COPYING_FILE)).unwrap();
    let held = folder::lock(&temp.0.join("held"), "held").unwrap();
    remove_stale_copies(&temp.0);
    assert_eq!(folders(&temp), ["deleting", "held", "home", "mine"]);
    drop(held);
    remove_stale_copies(&temp.0);
    assert_eq!(folders(&temp), ["deleting", "home", "mine"]);
    remove_stale_copies(&temp.0.join("nowhere"));
}

#[test]
fn a_copy_is_numbered_after_the_others() {
    let taken = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    for (name, names, expected) in [
        ("Home", &["Home"][..], "Home (2)"),
        ("Home", &["Home", "Home (2)", "Home (4)"], "Home (3)"),
        ("Home (2)", &["Home", "Home (2)"], "Home (3)"),
        ("Home (2)", &["Home (2)", "Home (3)"], "Home (4)"),
        // No number of a copy.
        ("Year (1984)", &["Year (1984)"], "Year (1984) (2)"),
        ("Home (1)", &["Home (1)"], "Home (1) (2)"),
        ("(2)", &["(2)"], "(2) (2)"),
    ] {
        assert_eq!(name_of_a_copy(name, &taken(names)), expected, "{name}");
    }
    let long = "é".repeat(MAX_DISPLAY_NAME_CHARS);
    let copied = name_of_a_copy(&long, &taken(&[]));
    assert_eq!(copied.chars().count(), MAX_DISPLAY_NAME_CHARS);
    assert!(copied.ends_with(" (2)"));
    assert!(super::super::validate_display_name(&copied).is_ok());
}
