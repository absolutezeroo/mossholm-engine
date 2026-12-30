//! A started world whose database is gone, on real folders: refused everywhere without a file
//! made or deleted, opened again once the file is back; a new world and an interrupted creation
//! still open.

use std::fs;

use game_content::missing::MissingContent;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions as _, Connection as _};

use super::*;
use crate::opening::missing_content::tests::{content, opened, store};
use crate::opening::{
    ContentStatus, MissingContentError, OpenedStore, WorldCheckError, WorldDatabaseError,
    check_world, content_status,
};
use crate::test_support::TempDir;

/// Opens the world of `worlds` as both binaries do, and closes it.
fn start(worlds: &TempDir) -> Result<bool, MissingContentError> {
    let OpenedStore { world, closer } = store(worlds, &content(&[]), None)?;
    let created = world.report.created;
    drop(world);
    closer.close().unwrap();
    Ok(created)
}

/// Checks that the world list, `world-check` and the open all refuse the world in `dir`, and
/// that its folder is left as it was.
fn assert_lost(worlds: &TempDir, dir: &Path, traces: &[&str]) {
    let files = || {
        let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, fs::read(entry.path()).unwrap())
            })
            .collect();
        files.sort();
        files
    };
    let before = files();
    let core = content(&[]);
    let listed = content_status(dir, &core).unwrap_err();
    assert!(
        matches!(checked(dir), Err(WorldCheckError::Lost(_))),
        "world-check"
    );
    let started = start(worlds).unwrap_err();
    for error in [listed, started] {
        let MissingContentError::Database(WorldDatabaseError::Lost(lost)) = &error else {
            panic!("{error}");
        };
        assert_eq!(lost.traces, traces);
        let text = error.to_string();
        assert!(
            text.contains(DATABASE_FILE) && text.contains(traces[0]),
            "{text}"
        );
    }
    assert_eq!(files(), before, "nothing made, nothing deleted");
}

fn checked(dir: &Path) -> Result<MissingContent, WorldCheckError> {
    check_world(dir, &content(&[])).map(|check| check.missing)
}

/// Failed before: the world opened with a new, empty database, and one `info` line
/// said "created".
#[test]
fn a_started_world_without_its_database_is_refused_until_the_file_is_back() {
    let worlds = TempDir::new("started", "lost");
    let dir = worlds.0.join("default");
    assert!(start(&worlds).unwrap(), "a new world");
    assert!(dir.join(STARTED_FILE).is_file());
    let database = dir.join(DATABASE_FILE);
    let bytes = fs::read(&database).unwrap();

    fs::remove_file(&database).unwrap();
    assert_lost(&worlds, &dir, &[STARTED_FILE]);
    // A copy that stopped before its first byte.
    fs::write(&database, b"").unwrap();
    assert_lost(&worlds, &dir, &[STARTED_FILE]);

    fs::write(&database, bytes).unwrap();
    assert!(!start(&worlds).unwrap(), "the world as it was");
}

/// A world last started by a build without the mark: its `-wal` says it was. SQLite would
/// delete that file when it makes the database again.
#[test]
fn a_wal_left_without_its_database_refuses_an_unmarked_world() {
    let worlds = TempDir::new("started", "wal");
    let dir = worlds.0.join("default");
    start(&worlds).unwrap();
    fs::remove_file(dir.join(STARTED_FILE)).unwrap();
    fs::remove_file(dir.join(DATABASE_FILE)).unwrap();
    let wal = format!("{DATABASE_FILE}-wal");
    fs::write(dir.join(&wal), b"commits").unwrap();
    assert_lost(&worlds, &dir, &[wal.as_str()]);
}

/// A world of an older build has no mark: it opens as before and gets one.
#[test]
fn an_older_world_is_marked_at_its_next_start() {
    let worlds = TempDir::new("started", "older");
    let dir = worlds.0.join("default");
    start(&worlds).unwrap();
    fs::remove_file(dir.join(STARTED_FILE)).unwrap();
    assert!(!start(&worlds).unwrap());
    assert!(dir.join(STARTED_FILE).is_file());
}

/// The person chose to lose what the world held: with the mark deleted too, it starts again.
#[test]
fn deleting_the_mark_too_starts_the_world_again() {
    let worlds = TempDir::new("started", "again");
    let dir = worlds.0.join("default");
    start(&worlds).unwrap();
    for file in [STARTED_FILE, DATABASE_FILE] {
        fs::remove_file(dir.join(file)).unwrap();
    }
    assert!(start(&worlds).unwrap(), "created again");
}

/// A first start killed while it made the database: the file is empty, or has a first page and
/// no table. The next start goes on with it. Failed before for the second: "no such table",
/// at every start.
#[test]
fn a_first_start_interrupted_while_making_the_database_goes_on() {
    for with_a_page in [false, true] {
        let worlds = TempDir::new("started", "interrupted");
        let dir = worlds.0.join("default");
        // The folder and its `world.ron`, as the first start makes them.
        drop(opened(&worlds));
        let database = dir.join(DATABASE_FILE);
        if with_a_page {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(async {
                    SqliteConnectOptions::new()
                        .filename(&database)
                        .create_if_missing(true)
                        .journal_mode(SqliteJournalMode::Wal)
                        .connect()
                        .await
                        .unwrap()
                        .close()
                        .await
                        .unwrap();
                });
            assert!(fs::metadata(&database).unwrap().len() > 0);
        } else {
            fs::write(&database, b"").unwrap();
        }
        assert_eq!(
            content_status(&dir, &content(&[])).unwrap(),
            ContentStatus::Complete
        );
        start(&worlds).unwrap();
        assert!(dir.join(STARTED_FILE).is_file());
    }
}
