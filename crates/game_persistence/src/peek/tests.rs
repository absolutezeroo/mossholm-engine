//! Peeking at a world's `world_meta` on real files: absent, closed, open, not a database.

use std::fs;

use super::*;
use crate::DbSettings;
use crate::test_support::{TempDir, open_world};

/// The names of the files in `temp`'s folder, sorted.
fn files(temp: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(&temp.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_world_never_started_has_no_value_and_gets_no_file() {
    let temp = TempDir::new("peek-absent");
    assert_eq!(peek_meta(&temp.db(), MetaKey::CheatsUsed).unwrap(), None);
    assert!(!temp.db().exists());
}

#[test]
fn a_closed_world_is_read_and_left_as_it_was() {
    let temp = TempDir::new("peek-closed");
    let mut world = open_world(&temp, DbSettings::default());
    world
        .client
        .set_meta_blocking(MetaKey::CheatsUsed, "2026-12-13T10:00:00Z".to_owned())
        .unwrap();
    world.writer.shutdown().unwrap();
    let before = files(&temp);
    assert_eq!(
        peek_meta(&temp.db(), MetaKey::CheatsUsed)
            .unwrap()
            .as_deref(),
        Some("2026-12-13T10:00:00Z")
    );
    assert_eq!(peek_meta(&temp.db(), MetaKey::ContentHash).unwrap(), None);
    assert_eq!(files(&temp), before, "a peek leaves no file behind");
}

#[test]
fn an_open_world_is_read_while_its_writer_runs() {
    let temp = TempDir::new("peek-open");
    let mut world = open_world(&temp, DbSettings::default());
    assert_eq!(peek_meta(&temp.db(), MetaKey::CheatsUsed).unwrap(), None);
    world
        .client
        .set_meta_blocking(MetaKey::CheatsUsed, "yes".to_owned())
        .unwrap();
    assert_eq!(
        peek_meta(&temp.db(), MetaKey::CheatsUsed)
            .unwrap()
            .as_deref(),
        Some("yes")
    );
    // The writer still works after the peek.
    world
        .client
        .set_meta_blocking(MetaKey::ContentHash, "h".to_owned())
        .unwrap();
    world.writer.shutdown().unwrap();
}

#[test]
fn a_file_that_is_not_a_database_is_an_error_and_untouched() {
    let temp = TempDir::new("peek-garbage");
    fs::write(temp.db(), b"not a database at all, just text").unwrap();
    assert!(peek_meta(&temp.db(), MetaKey::CheatsUsed).is_err());
    assert_eq!(
        fs::read(temp.db()).unwrap(),
        b"not a database at all, just text"
    );
}

/// From inside an async runtime it refuses instead of panicking (INV-03).
#[test]
fn a_call_from_inside_a_runtime_is_refused_not_a_panic() {
    let temp = TempDir::new("peek-runtime");
    let world = open_world(&temp, DbSettings::default());
    world.writer.shutdown().unwrap();
    let path = temp.db();
    let answer = crate::test_support::block_on(async { peek_meta(&path, MetaKey::CheatsUsed) });
    assert!(answer.is_err());
    assert_eq!(peek_meta(&path, MetaKey::CheatsUsed).unwrap(), None);
}
