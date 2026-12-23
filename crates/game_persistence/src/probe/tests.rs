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

/// A creation stopped before its first migration was committed: no probe, as for a world never
/// started, and nothing touched, so that the next open goes on with it. Failed before: the
/// probe connected, and its first read answered "no such table", which the server took for a
/// world it cannot open, for ever.
#[test]
fn a_creation_stopped_before_its_first_table_gives_no_probe() {
    let temp = TempDir::new("probe-interrupted");
    // The file just created, with what SQLite would delete if it connected to it.
    fs::write(temp.db(), b"").unwrap();
    let wal = temp.0.join("world.sqlite-wal");
    fs::write(&wal, b"the only thing left").unwrap();
    assert!(WorldProbe::open(&temp.db()).unwrap().is_none());
    assert_eq!(fs::read(&wal).unwrap(), b"the only thing left");
    fs::remove_file(&wal).unwrap();

    // Its first page written, no table; then the migrations' list only.
    for migrations_listed in [false, true] {
        crate::test_support::block_on(async {
            let options = common_options(&temp.db(), &DbSettings::default())
                .create_if_missing(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
            let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
            if migrations_listed {
                MIGRATOR.run_to(0, &mut connection).await.unwrap();
            }
            connection.close().await.unwrap();
        });
        assert!(fs::metadata(temp.db()).unwrap().len() > 0);
        assert!(WorldProbe::open(&temp.db()).unwrap().is_none());
    }
    // The world then opens as a new one.
    closed_world(&temp);
    assert!(WorldProbe::open(&temp.db()).unwrap().is_some());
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

/// The key walk and chunk reads of a closed world, read-only, leaving no file behind.
#[test]
fn a_closed_worlds_chunks_are_walked_and_read() {
    use crate::test_support::{edit, key, uniform_checkpoint};
    use crate::{Outcome, Request, TickBatch};
    let temp = TempDir::new("probe-chunks");
    closed_world(&temp);
    let mut world = open_world(&temp, DbSettings::default());
    for batch in [
        TickBatch {
            checkpoints: (0..3).map(|x| uniform_checkpoint(key(x), 1, 1)).collect(),
            ..TickBatch::default()
        },
        TickBatch {
            edits: vec![edit(key(1), 2, 5, 2)],
            ..TickBatch::default()
        },
    ] {
        assert!(matches!(
            world.client.call_blocking(Request::CommitTick(batch)),
            Ok(Outcome::TickCommitted(_))
        ));
    }
    world.writer.shutdown().unwrap();
    let before = files(&temp);
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    let mut keys = Vec::new();
    let mut after = None;
    while let Some(last) = {
        let page = probe.chunk_keys(after, 2).unwrap();
        keys.extend(page.keys);
        page.last
    } {
        after = Some(last);
    }
    let mut expected: Vec<_> = (0..3).map(key).collect();
    expected.sort();
    assert_eq!(keys, expected);
    assert_eq!(probe.schema_version().unwrap(), latest_schema_version());
    let stored = probe.chunk(key(1)).unwrap().unwrap();
    assert_eq!((stored.revision.0, stored.edits.len()), (1, 1));
    assert!(probe.chunk(key(9)).unwrap().is_none());
    probe.close().unwrap();
    assert_eq!(files(&temp), before);
}

/// The removal marker's write before the world opens: read back by the probe and by the world
/// once opened; nothing created for a world that does not exist.
#[test]
fn a_value_is_set_before_the_world_opens() {
    let temp = TempDir::new("probe-set-before-open");
    assert!(set_meta_before_open(&temp.db(), MetaKey::ContentRemoval, "m").is_err());
    assert!(!temp.db().exists());
    closed_world(&temp);
    set_meta_before_open(&temp.db(), MetaKey::ContentRemoval, "marker").unwrap();
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    assert_eq!(
        probe.meta(MetaKey::ContentRemoval).unwrap().as_deref(),
        Some("marker")
    );
    probe.close().unwrap();
    let mut world = open_world(&temp, DbSettings::default());
    assert_eq!(
        world
            .client
            .meta_blocking(MetaKey::ContentRemoval)
            .unwrap()
            .as_deref(),
        Some("marker")
    );
    world.writer.shutdown().unwrap();
}
