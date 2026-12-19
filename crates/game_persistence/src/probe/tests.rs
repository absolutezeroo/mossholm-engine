//! A probe on real files: absent, closed (left as it was), open in this process, opened by
//! another writer while it reads.

use std::fs;

use super::*;
use crate::test_support::{TempDir, open_world, row};

/// The names of the files in `temp`'s folder, sorted.
pub(crate) fn files(temp: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(&temp.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A closed world whose table holds air and two blocks, and a content hash.
pub(crate) fn closed_world(temp: &TempDir) {
    let mut world = open_world(temp, DbSettings::default());
    world
        .client
        .record_block_names_blocking(vec![
            row(0, "mossholm:air"),
            row(1, "mossholm:stone"),
            row(2, "gone:ore"),
        ])
        .unwrap();
    world
        .client
        .set_meta_blocking(MetaKey::ContentHash, "h1".to_owned())
        .unwrap();
    world.writer.shutdown().unwrap();
}

#[test]
fn a_world_never_started_gives_no_probe_and_no_file() {
    let temp = TempDir::new("probe-absent");
    assert!(WorldProbe::open(&temp.db()).unwrap().is_none());
    assert!(!temp.db().exists());
}

#[test]
fn a_closed_world_is_read_and_left_as_it_was() {
    let temp = TempDir::new("probe-closed");
    closed_world(&temp);
    let before = files(&temp);
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    assert_eq!(
        probe.block_names().unwrap(),
        [
            row(0, "mossholm:air"),
            row(1, "mossholm:stone"),
            row(2, "gone:ore")
        ]
    );
    assert_eq!(
        probe.meta(MetaKey::ContentHash).unwrap().as_deref(),
        Some("h1")
    );
    assert_eq!(probe.meta(MetaKey::CheatsUsed).unwrap(), None);
    probe.close().unwrap();
    assert_eq!(files(&temp), before, "a probe leaves no file behind");
}

#[test]
fn an_open_world_is_read_while_its_writer_runs() {
    let temp = TempDir::new("probe-open");
    let mut world = open_world(&temp, DbSettings::default());
    world
        .client
        .record_block_names_blocking(vec![row(0, "mossholm:air")])
        .unwrap();
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    assert_eq!(probe.block_names().unwrap(), [row(0, "mossholm:air")]);
    world
        .client
        .record_block_names_blocking(vec![row(1, "mossholm:stone")])
        .unwrap();
    // Each read sees the last commit.
    assert_eq!(probe.block_names().unwrap().len(), 2);
    drop(probe);
    world.writer.shutdown().unwrap();
}

/// A world read without its WAL (closed at the probe's start) and opened meanwhile by a
/// writer: the next read goes through the WAL and sees its commits.
#[test]
fn a_world_opened_meanwhile_is_read_through_its_wal() {
    let temp = TempDir::new("probe-opened-meanwhile");
    closed_world(&temp);
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    assert_eq!(
        probe.meta(MetaKey::ContentHash).unwrap().as_deref(),
        Some("h1")
    );
    let mut world = open_world(&temp, DbSettings::default());
    world
        .client
        .set_meta_blocking(MetaKey::ContentHash, "h2".to_owned())
        .unwrap();
    assert_eq!(
        probe.meta(MetaKey::ContentHash).unwrap().as_deref(),
        Some("h2")
    );
    drop(probe);
    world.writer.shutdown().unwrap();
}

#[test]
fn a_file_that_is_not_a_database_is_an_error_and_untouched() {
    let temp = TempDir::new("probe-garbage");
    fs::write(temp.db(), b"not a database at all, just text").unwrap();
    let failed = WorldProbe::open(&temp.db()).and_then(|probe| match probe {
        Some(mut probe) => probe.block_names().map(drop),
        None => Ok(()),
    });
    assert!(failed.is_err());
    assert_eq!(
        fs::read(temp.db()).unwrap(),
        b"not a database at all, just text"
    );
}
