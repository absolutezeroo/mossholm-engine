//! Chunk loads through a real writer thread and file: answers, corruption, loads served while
//! a write is stalled, one snapshot per load, shutdown with full queues, reader PRAGMAs.

use std::time::{Duration, Instant};

use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use super::load_with;
use crate::database::Database;
use crate::database::reader_options;
use crate::database::tests::{TempDir, block_on};
use crate::{
    Checkpoint, ChunkBlob, ChunkKey, ChunkLoads, DbError, DbSettings, JournalEdit, LoadAnswer,
    Outcome, Request, StoredChunk, TickBatch, WorldDb,
};

fn key(x: i32) -> ChunkKey {
    ChunkKey::of(ChunkPos::new(x, 1, x)).unwrap()
}

fn edit(chunk: ChunkKey, revision: u32, index: u16, block: u16) -> JournalEdit {
    JournalEdit {
        chunk,
        revision: ChunkRevision(revision),
        local: LocalPos::from_index(index).unwrap(),
        block: BlockId(block),
    }
}

fn uniform_checkpoint(chunk: ChunkKey, revision: u32, block: u16) -> Checkpoint {
    Checkpoint {
        chunk,
        revision: ChunkRevision(revision),
        blob: ChunkBlob::from_payload(&game_protocol::ChunkPayload::Uniform(BlockId(block)))
            .unwrap(),
    }
}

fn open(temp: &TempDir, settings: DbSettings) -> WorldDb {
    WorldDb::open(&temp.db(), settings).unwrap()
}

/// Loads `chunk` on another thread and waits (real time, bounded) for its answer.
fn load(loads: &ChunkLoads, chunk: ChunkKey) -> LoadAnswer {
    let loads = loads.clone();
    let (answer_tx, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer_tx.send(loads.load_blocking(chunk));
    });
    answer
        .recv_timeout(Duration::from_secs(10))
        .expect("no load answer")
}

#[test]
fn a_load_answers_the_checkpoint_and_journal_nothing_or_corruption() {
    let temp = TempDir::new("loads");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open(&temp, DbSettings::default());
    let batch = TickBatch {
        edits: vec![edit(key(2), 1, 0, 1), edit(key(3), 1, 0, 1)],
        checkpoints: vec![uniform_checkpoint(key(1), 4, 5)],
        ..Default::default()
    };
    assert!(matches!(
        client.call_blocking(Request::CommitTick(batch)),
        Ok(Outcome::TickCommitted(_))
    ));
    // Chunk 2 gets its first checkpoint, then two more edits (in two ticks).
    for batch in [
        TickBatch {
            edits: Vec::new(),
            checkpoints: vec![uniform_checkpoint(key(2), 1, 1)],
            ..Default::default()
        },
        TickBatch {
            edits: vec![edit(key(2), 2, 9, 7), edit(key(2), 3, 9, 0)],
            checkpoints: Vec::new(),
            ..Default::default()
        },
    ] {
        client.call_blocking(Request::CommitTick(batch)).unwrap();
    }
    let stored = load(&loads, key(1)).unwrap().unwrap();
    assert_eq!(stored.revision, ChunkRevision(4));
    assert!(stored.edits.is_empty());
    assert_eq!(
        stored.blob.decode().unwrap(),
        ChunkStorage::Uniform(BlockId(5))
    );

    let StoredChunk {
        revision, edits, ..
    } = load(&loads, key(2)).unwrap().unwrap();
    assert_eq!(revision, ChunkRevision(1));
    assert_eq!(edits, [edit(key(2), 2, 9, 7), edit(key(2), 3, 9, 0)]);

    assert_eq!(load(&loads, key(9)).unwrap(), None);

    // Journal rows without a checkpoint: corruption to quarantine, never "absent".
    let corrupt = load(&loads, key(3));
    assert!(
        matches!(
            corrupt,
            Err(DbError::Corrupt {
                table: "chunk_edits",
                ..
            })
        ),
        "{corrupt:?}"
    );
    writer.shutdown().unwrap();
}

#[test]
fn a_load_is_served_while_a_write_waits_for_the_lock() {
    let temp = TempDir::new("load-beside-write");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        ..DbSettings::default()
    };
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open(&temp, settings);
    client
        .call_blocking(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints: vec![uniform_checkpoint(key(1), 1, 3)],
            ..Default::default()
        }))
        .unwrap();

    // Another connection takes the write lock and keeps it.
    let mut blocker = block_on(async {
        let mut blocker = SqliteConnectOptions::new()
            .filename(temp.db())
            .connect()
            .await
            .unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut blocker)
            .await
            .unwrap();
        blocker
    });
    // The writer now waits for the lock on this tick...
    let write = client
        .try_send(Request::CommitTick(TickBatch {
            edits: vec![edit(key(1), 2, 0, 0)],
            checkpoints: Vec::new(),
            ..Default::default()
        }))
        .unwrap();
    // ...and a load still answers (before this step, loads queued behind writes).
    let loaded = load(&loads, key(1));
    assert_eq!(loaded.unwrap().unwrap().revision, ChunkRevision(1));
    assert!(
        client.try_recv().unwrap().is_none(),
        "the write was not stalled"
    );

    // Released: the write commits.
    block_on(async {
        sqlx::query("COMMIT").execute(&mut blocker).await.unwrap();
        blocker.close().await.unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let reply = loop {
        if let Some(reply) = client.try_recv().unwrap() {
            break reply;
        }
        assert!(Instant::now() < deadline, "the write never committed");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(reply.id, write);
    assert!(reply.result.is_ok(), "{:?}", reply.result);
    writer.shutdown().unwrap();
}

/// Commits `batch` through the database directly (no writer thread).
async fn commit(db: &Database, batch: TickBatch) {
    assert!(matches!(
        db.handle(Request::CommitTick(batch)).await,
        Ok(Outcome::TickCommitted(_))
    ));
}

#[test]
fn a_checkpoint_committed_during_a_load_does_not_reach_it() {
    let temp = TempDir::new("load-snapshot");
    let settings = DbSettings::default();
    block_on(async {
        let (db, _) = Database::open(&temp.db(), &settings).await.unwrap();
        commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![uniform_checkpoint(key(1), 1, 3)],
                ..Default::default()
            },
        )
        .await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 4, 6)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        // Between the load's two statements, the chunk is checkpointed (its journal deleted).
        let loaded = load_with(&mut reader, key(1), async || {
            commit(
                &db,
                TickBatch {
                    edits: Vec::new(),
                    checkpoints: vec![uniform_checkpoint(key(1), 2, 7)],
                    ..Default::default()
                },
            )
            .await;
        })
        .await
        .unwrap()
        .unwrap();
        // The old checkpoint with its journal row: one consistent snapshot, no edit lost.
        assert_eq!(loaded.revision, ChunkRevision(1));
        assert_eq!(loaded.edits, [edit(key(1), 2, 4, 6)]);
        // The next load sees the new checkpoint alone.
        let next = load_with(&mut reader, key(1), async || {})
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next.revision, ChunkRevision(2));
        assert!(next.edits.is_empty());
        assert_eq!(
            next.blob.decode().unwrap(),
            ChunkStorage::Uniform(BlockId(7))
        );
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn rows_a_build_never_writes_are_corrupt() {
    let temp = TempDir::new("load-corrupt");
    let settings = DbSettings::default();
    block_on(async {
        let (db, _) = Database::open(&temp.db(), &settings).await.unwrap();
        commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![
                    uniform_checkpoint(key(1), 1, 3),
                    uniform_checkpoint(key(2), 1, 3),
                ],
                ..Default::default()
            },
        )
        .await;
        // A journal row that skips a revision.
        sqlx::query(
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) VALUES (?1, 90, 5, 0, 0)",
        )
        .bind(key(1).get())
        .execute(db.writer())
        .await
        .unwrap();
        // Data past the bound, written by something that ignored the schema's CHECKs.
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE chunk SET data = zeroblob(65826) WHERE key = ?1")
            .bind(key(2).get())
            .execute(db.writer())
            .await
            .unwrap();
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        for (chunk, table) in [(key(1), "chunk_edits"), (key(2), "chunk")] {
            let result = load_with(&mut reader, chunk, async || {}).await;
            assert!(
                matches!(&result, Err(DbError::Corrupt { table: t, .. }) if *t == table),
                "{result:?}"
            );
        }
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn a_reader_is_read_only_without_a_memory_map() {
    let temp = TempDir::new("reader-pragmas");
    let settings = DbSettings::default();
    block_on(async {
        let (db, _) = Database::open(&temp.db(), &settings).await.unwrap();
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        let mmap: i64 = sqlx::query_scalar("PRAGMA mmap_size")
            .fetch_one(&mut reader)
            .await
            .unwrap();
        assert_eq!(mmap, 0);
        let busy: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&mut reader)
            .await
            .unwrap();
        assert_eq!(busy, settings.busy_timeout.as_millis() as i64);
        let write = sqlx::query("INSERT INTO world_meta (key, value) VALUES ('x', 'y')")
            .execute(&mut reader)
            .await;
        assert!(write.is_err(), "a reader wrote");
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

/// Step S4b-5b, failed before (the reader stopped when an answer could not be delivered): a
/// load whose caller gave up is served and its answer dropped; the only reader goes on.
#[test]
fn a_load_whose_caller_gave_up_does_not_stop_its_reader() {
    let temp = TempDir::new("load-gave-up");
    let settings = DbSettings {
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open(&temp, settings);
    for x in 0..4 {
        let (reply, answer) = async_channel::bounded(1);
        drop(answer);
        loads
            .requests
            .send_blocking(super::LoadRequest {
                chunk: key(x),
                reply,
            })
            .unwrap();
    }
    assert_eq!(
        load(&loads, key(9)).unwrap(),
        None,
        "the reader still serves"
    );
    writer.shutdown().unwrap();
}

/// Shutdown while loads are queued and others wait for room: it ends, and every load still
/// waiting gets `Closed`.
#[test]
fn shutdown_ends_with_loads_queued_and_waiting() {
    let temp = TempDir::new("load-shutdown");
    let settings = DbSettings {
        queue_capacity: 1,
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open(&temp, settings);
    let callers: Vec<_> = (0..8)
        .map(|x| {
            let loads = loads.clone();
            std::thread::spawn(move || {
                // Until the database stops: answers, then `Closed`. Counts the answers.
                let mut answers = 0_usize;
                loop {
                    match loads.load_blocking(key(x)) {
                        Ok(_) => answers += 1,
                        Err(DbError::Closed) => return answers,
                        Err(other) => panic!("{other:?}"),
                    }
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(50));
    let (done_tx, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done_tx.send(writer.shutdown());
    });
    let ended = done.recv_timeout(Duration::from_secs(10));
    assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut answers = 0;
    for caller in callers {
        while !caller.is_finished() {
            assert!(Instant::now() < deadline, "a load never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        answers += caller.join().unwrap();
    }
    // Real answers came back (loads were served), then every caller saw `Closed`.
    assert!(answers > 0);
}

/// An abandoned load is not read: with one reader, 20,000 abandoned loads cost no reads, and
/// the next real load is answered at once.
#[test]
fn an_abandoned_load_is_skipped_unread() {
    let temp = TempDir::new("load-abandoned");
    let settings = DbSettings {
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open(&temp, settings);
    let started = Instant::now();
    for x in 0..20_000 {
        let (reply, answer) = async_channel::bounded(1);
        drop(answer);
        loads
            .requests
            .send_blocking(super::LoadRequest {
                chunk: key(x % 64),
                reply,
            })
            .unwrap();
    }
    assert_eq!(load(&loads, key(9)).unwrap(), None);
    // 20,000 reads would take about 2 s at ~100 µs each (the load bench); skipped, a few
    // milliseconds of channel traffic.
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    writer.shutdown().unwrap();
}
