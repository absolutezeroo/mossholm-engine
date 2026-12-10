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
    Checkpoint, ChunkBlob, ChunkKey, ChunkLoads, DbError, DbSettings, JournalEdit, LoadResult,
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

/// Waits (real time, bounded) for the next load answer.
fn next_load(loads: &ChunkLoads) -> LoadResult {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = loads.try_recv().unwrap() {
            return result;
        }
        assert!(Instant::now() < deadline, "no load answer");
        std::thread::sleep(Duration::from_millis(2));
    }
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
        },
        TickBatch {
            edits: vec![edit(key(2), 2, 9, 7), edit(key(2), 3, 9, 0)],
            checkpoints: Vec::new(),
        },
    ] {
        client.call_blocking(Request::CommitTick(batch)).unwrap();
    }
    loads.try_load(key(1)).unwrap();
    let found = next_load(&loads);
    assert_eq!(found.chunk, key(1));
    let stored = found.result.unwrap().unwrap();
    assert_eq!(stored.revision, ChunkRevision(4));
    assert!(stored.edits.is_empty());
    assert_eq!(
        stored.blob.decode().unwrap(),
        ChunkStorage::Uniform(BlockId(5))
    );

    loads.try_load(key(2)).unwrap();
    let StoredChunk {
        revision, edits, ..
    } = next_load(&loads).result.unwrap().unwrap();
    assert_eq!(revision, ChunkRevision(1));
    assert_eq!(edits, [edit(key(2), 2, 9, 7), edit(key(2), 3, 9, 0)]);

    loads.try_load(key(9)).unwrap();
    assert_eq!(next_load(&loads).result.unwrap(), None);

    // Journal rows without a checkpoint: corruption to quarantine, never "absent".
    loads.try_load(key(3)).unwrap();
    let corrupt = next_load(&loads).result;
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
        }))
        .unwrap();
    // ...and a load still answers (before this step, loads queued behind writes).
    loads.try_load(key(1)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let loaded = loop {
        if let Some(result) = loads.try_recv().unwrap() {
            break result;
        }
        assert!(Instant::now() < deadline, "the load waited for the write");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(loaded.result.unwrap().unwrap().revision, ChunkRevision(1));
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
            },
        )
        .await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 4, 6)],
                checkpoints: Vec::new(),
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

#[test]
fn shutdown_ends_with_full_load_queues_nobody_reads() {
    let temp = TempDir::new("load-shutdown");
    let settings = DbSettings {
        queue_capacity: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open(&temp, settings);
    // Fill the load queue; the readers answer into a result queue nobody reads, then wait.
    for x in 0..8 {
        let _ = loads.try_load(key(x));
        std::thread::sleep(Duration::from_millis(20));
    }
    let (done_tx, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done_tx.send(writer.shutdown());
    });
    let ended = done.recv_timeout(Duration::from_secs(10));
    assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    drop(loads);
}
