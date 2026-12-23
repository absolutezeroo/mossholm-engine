//! A tick commit that fails: tried again while its reason may pass, the journal halted once it
//! lasted or for any other reason.

use std::time::Duration;

use super::{code_may_pass, may_pass};
use crate::database::Database;
use crate::test_support::{
    TempDir, block_on, edit, execute, hold_write_lock, key, release_write_lock, try_commit,
};
use crate::{DbError, DbSettings, Outcome, TickBatch};

/// Long enough for any machine: a test that needs it all fails.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long what refuses the commit lasts in these tests: several attempts.
const TROUBLE: Duration = Duration::from_millis(300);

/// The database of `temp`, its commits tried again for `commit_retry`; a lock is refused at once.
async fn open(temp: &TempDir, commit_retry: Duration) -> Database {
    let settings = DbSettings {
        busy_timeout: Duration::from_millis(1),
        commit_retry,
        ..DbSettings::default()
    };
    Database::open(&temp.db(), &settings).await.unwrap().0
}

/// A tick of `edits` journal rows of one chunk, from revision `from`.
fn tick(from: u32, edits: u16) -> TickBatch {
    TickBatch {
        edits: (0..edits)
            .map(|index| edit(key(1), from + u32::from(index), index, 1))
            .collect(),
        ..Default::default()
    }
}

/// The revisions of the journal rows, in the order they replay.
async fn revisions(db: &Database) -> Vec<i64> {
    sqlx::query_scalar("SELECT revision FROM chunk_edits ORDER BY chunk, seq")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

fn is_committed(answer: &Result<Outcome, DbError>) -> bool {
    matches!(answer, Ok(Outcome::TickCommitted(_)))
}

#[test]
fn a_tick_another_program_locked_out_commits_once_after_the_lock() {
    let temp = TempDir::new("retry-lock");
    block_on(async {
        let db = open(&temp, PATIENCE).await;
        let blocker = hold_write_lock(&temp).await;
        let release = std::thread::spawn(move || {
            std::thread::sleep(TROUBLE);
            block_on(release_write_lock(blocker));
        });
        let answer = try_commit(&db, tick(1, 2)).await;
        release.join().unwrap();
        assert!(is_committed(&answer), "{answer:?}");
        // The ticks queued behind it commit after it, and nothing is written twice.
        let next = try_commit(&db, tick(3, 1)).await;
        assert!(is_committed(&next), "{next:?}");
        assert_eq!(revisions(&db).await, [1, 2, 3]);
        db.close().await.unwrap();
    });
}

#[test]
fn a_tick_a_full_disk_refused_commits_once_there_is_room() {
    let temp = TempDir::new("retry-full");
    block_on(async {
        let db = open(&temp, PATIENCE).await;
        // The file may not grow past its size: SQLite's own "database or disk is full".
        execute(&db, "PRAGMA max_page_count = 1", Vec::new())
            .await
            .unwrap();
        let writer = db.writer().clone();
        // Between two attempts, when the writer's only connection is free: the limit is the
        // connection's own, so it has to be that one, and a task of this runtime gives it back.
        let room = tokio::spawn(async move {
            tokio::time::sleep(TROUBLE).await;
            let more = "PRAGMA max_page_count = 1000000";
            sqlx::query(more).execute(&writer).await.unwrap();
        });
        // Enough rows for several new pages: they fail in the middle of the transaction.
        let rows = 4_000;
        let answer = try_commit(&db, tick(1, rows)).await;
        room.await.unwrap();
        assert!(is_committed(&answer), "{answer:?}");
        let expected: Vec<i64> = (1..=i64::from(rows)).collect();
        assert_eq!(revisions(&db).await, expected);
        db.close().await.unwrap();
    });
}

#[test]
fn a_failure_that_lasts_halts_the_journal() {
    for retry in [Duration::ZERO, Duration::from_millis(200)] {
        let temp = TempDir::new(&format!("retry-lasting-{}", retry.as_millis()));
        block_on(async {
            let db = open(&temp, retry).await;
            let blocker = hold_write_lock(&temp).await;
            let refused = try_commit(&db, tick(1, 1)).await;
            assert!(matches!(refused, Err(DbError::Sql(_))), "{refused:?}");
            release_write_lock(blocker).await;
            // The lock is gone, but the ticks after the lost one assume it committed.
            let after = try_commit(&db, tick(2, 1)).await;
            assert!(matches!(after, Err(DbError::JournalHalted)), "{after:?}");
            assert!(revisions(&db).await.is_empty(), "{retry:?}");
            db.close().await.unwrap();
        });
    }
}

/// A row the database refuses will be refused again: no wait before the halt.
#[test]
fn only_a_refusal_of_the_disk_or_of_a_lock_may_pass() {
    let temp = TempDir::new("retry-which");
    block_on(async {
        let db = open(&temp, PATIENCE).await;
        let row = "INSERT INTO world_meta (key, value) VALUES ('a', NULL)";
        let refused = execute(&db, row, Vec::new()).await.unwrap_err();
        assert!(!may_pass(&DbError::Sql(refused)));
        let blocker = hold_write_lock(&temp).await;
        let row = "INSERT INTO world_meta (key, value) VALUES ('a', 'b')";
        let locked = execute(&db, row, Vec::new()).await.unwrap_err();
        assert!(may_pass(&DbError::Sql(locked)));
        release_write_lock(blocker).await;
        db.close().await.unwrap();
    });
    assert!(!may_pass(&DbError::InvalidBatch("two of one".to_owned())));
    assert!(!may_pass(&DbError::JournalHalted));
    // Extended codes: busy, busy (snapshot), full, I/O (any, write, lock).
    for code in [5, 517, 13, 10, 778, 3_850] {
        assert!(code_may_pass(code), "{code}");
    }
    // A failed sync (file, folder), a damaged file, constraints (any, unique, foreign key), a
    // read-only file.
    for code in [1_034, 1_290, 11, 19, 2_067, 787, 8] {
        assert!(!code_may_pass(code), "{code}");
    }
}
