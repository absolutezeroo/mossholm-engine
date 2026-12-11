//! `Request::CommitTick` on a real file: journal rows, checkpoints, rollback, `seq` across a
//! reopen.

use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

use crate::database::Database;
use crate::test_support::{
    TempDir, block_on, checkpoint, commit, edit, key, open, try_commit, uniform_checkpoint,
};
use crate::{ChunkBlob, ChunkKey, DbError, Outcome, Request, SavedChunk, TickBatch};

/// The journal: `(chunk, seq, revision, local, block)` rows in key order.
async fn journal(db: &Database) -> Vec<(i64, i64, i64, i64, i64)> {
    sqlx::query_as("SELECT chunk, seq, revision, local, block FROM chunk_edits ORDER BY chunk, seq")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// A chunk's checkpoint row, decoded, with its revision.
async fn stored(db: &Database, chunk: ChunkKey) -> Option<(u32, ChunkStorage)> {
    let row: Option<(i64, i64, Option<i64>, i64, Vec<u8>)> =
        sqlx::query_as("SELECT format, codec, dict_id, revision, data FROM chunk WHERE key = ?1")
            .bind(chunk.get())
            .fetch_optional(db.writer())
            .await
            .unwrap();
    row.map(|(format, codec, dict_id, revision, data)| {
        let blob = ChunkBlob::from_db(format, codec, dict_id, data).unwrap();
        (u32::try_from(revision).unwrap(), blob.decode().unwrap())
    })
}

#[test]
fn a_tick_commits_its_journal_then_its_checkpoints() {
    let temp = TempDir::new("commit-tick");
    block_on(async {
        let db = open(&temp).await;
        let mut built = ChunkStorage::Uniform(BlockId(1));
        built.set(LocalPos::from_index(5).unwrap(), BlockId(2));
        built.compact();
        let saved = commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 1, 7, 3), edit(key(1), 2, 8, 0)],
                checkpoints: vec![checkpoint(key(2), 4, &built)],
                ..Default::default()
            },
        )
        .await;
        assert_eq!(
            saved,
            [SavedChunk {
                chunk: key(2),
                revision: ChunkRevision(4),
            }]
        );
        let k1 = key(1).get();
        assert_eq!(journal(&db).await, [(k1, 1, 1, 7, 3), (k1, 2, 2, 8, 0)]);
        assert_eq!(stored(&db, key(2)).await, Some((4, built)));
        assert_eq!(stored(&db, key(1)).await, None);
        // An empty tick writes nothing.
        assert!(commit(&db, TickBatch::default()).await.is_empty());
        db.close().await.unwrap();
    });
}

#[test]
fn a_checkpoint_deletes_every_journal_row_of_its_chunk_only() {
    let temp = TempDir::new("checkpoint-deletes");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 1, 0, 2), edit(key(3), 1, 0, 2)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        // The next tick edits chunk 1 again and checkpoints it: its bytes hold both edits.
        let at_end = ChunkStorage::Uniform(BlockId(2));
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 1, 2)],
                checkpoints: vec![checkpoint(key(1), 2, &at_end)],
                ..Default::default()
            },
        )
        .await;
        assert_eq!(journal(&db).await, [(key(3).get(), 2, 1, 0, 2)]);
        assert_eq!(stored(&db, key(1)).await, Some((2, at_end)));
        // A later checkpoint replaces the row.
        let later = ChunkStorage::Uniform(BlockId(0));
        commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![checkpoint(key(1), 3, &later)],
                ..Default::default()
            },
        )
        .await;
        assert_eq!(stored(&db, key(1)).await, Some((3, later)));
        db.close().await.unwrap();
    });
}

#[test]
fn a_failed_tick_writes_nothing_and_halts_the_journal() {
    let temp = TempDir::new("failed-tick");
    block_on(async {
        let db = open(&temp).await;
        // A row in the way of the batch's second edit (seq 2): its insert fails.
        sqlx::query(
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) VALUES (?1, 2, 9, 0, 0)",
        )
        .bind(key(5).get())
        .execute(db.writer())
        .await
        .unwrap();
        let failed = try_commit(
            &db,
            TickBatch {
                edits: vec![edit(key(5), 1, 0, 1), edit(key(5), 2, 1, 1)],
                checkpoints: vec![checkpoint(key(6), 1, &ChunkStorage::Uniform(BlockId(1)))],
                ..Default::default()
            },
        )
        .await;
        assert!(matches!(failed, Err(DbError::Sql(_))), "{failed:?}");
        assert_eq!(journal(&db).await, [(key(5).get(), 2, 9, 0, 0)]);
        assert_eq!(stored(&db, key(6)).await, None);
        // The next tick, already queued by a server that assumed the failed one committed,
        // is refused: committing it would leave a hole in the history.
        let next = try_commit(
            &db,
            TickBatch {
                edits: vec![edit(key(5), 3, 2, 1)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        assert!(matches!(next, Err(DbError::JournalHalted)), "{next:?}");
        assert_eq!(journal(&db).await, [(key(5).get(), 2, 9, 0, 0)]);
        // Other requests still work.
        assert_eq!(db.handle(Request::Flush).await.unwrap(), Outcome::Flushed);
        db.close().await.unwrap();
    });
}

#[test]
fn a_failure_after_a_checkpoint_rolls_back_its_row_and_its_journal_deletion() {
    let temp = TempDir::new("failed-checkpoint");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 1, 0, 2)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        // Any checkpoint at revision 999 is refused by the database itself.
        sqlx::query(
            "CREATE TEMP TRIGGER refuse BEFORE INSERT ON chunk WHEN NEW.revision = 999 \
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .execute(db.writer())
        .await
        .unwrap();
        let failed = try_commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![
                    checkpoint(key(1), 1, &ChunkStorage::Uniform(BlockId(2))),
                    checkpoint(key(2), 999, &ChunkStorage::Uniform(BlockId(2))),
                ],
                ..Default::default()
            },
        )
        .await;
        assert!(matches!(failed, Err(DbError::Sql(_))), "{failed:?}");
        // The first checkpoint's row and its deletion of chunk 1's journal are undone.
        assert_eq!(stored(&db, key(1)).await, None);
        assert_eq!(journal(&db).await, [(key(1).get(), 1, 1, 0, 2)]);
        db.close().await.unwrap();
    });
}

#[test]
fn a_batch_the_server_could_not_mean_is_refused_before_anything_is_written() {
    let uniform = ChunkStorage::Uniform(BlockId(2));
    for (name, batch) in [
        (
            "two-checkpoints",
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![
                    checkpoint(key(1), 2, &uniform),
                    checkpoint(key(1), 1, &uniform),
                ],
                ..Default::default()
            },
        ),
        (
            "stale-checkpoint",
            TickBatch {
                edits: vec![edit(key(1), 1, 0, 2), edit(key(1), 2, 1, 2)],
                checkpoints: vec![checkpoint(key(1), 1, &uniform)],
                ..Default::default()
            },
        ),
    ] {
        let temp = TempDir::new(name);
        block_on(async {
            let db = open(&temp).await;
            let refused = try_commit(&db, batch).await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{name}: {refused:?}"
            );
            assert!(journal(&db).await.is_empty(), "{name}");
            assert_eq!(stored(&db, key(1)).await, None, "{name}");
            // A refused batch halts the journal too: the ticks after it assume it committed.
            let after = try_commit(
                &db,
                TickBatch {
                    edits: vec![edit(key(2), 1, 0, 2)],
                    ..Default::default()
                },
            )
            .await;
            assert!(
                matches!(after, Err(DbError::JournalHalted)),
                "{name}: {after:?}"
            );
            assert!(journal(&db).await.is_empty(), "{name}");
            db.close().await.unwrap();
        });
    }
}

#[test]
fn new_rows_sort_after_the_survivors_when_a_checkpoint_lowered_the_largest_seq() {
    let temp = TempDir::new("seq-lowered");
    block_on(async {
        let db = open(&temp).await;
        // Chunk 1 gets seq 1, chunk 2 seq 2; then chunk 2's checkpoint deletes seq 2.
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 1, 0, 1), edit(key(2), 1, 0, 1)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![checkpoint(key(2), 1, &ChunkStorage::Uniform(BlockId(1)))],
                ..Default::default()
            },
        )
        .await;
        db.close().await.unwrap();
        // Reopened: the next seq is 2 again, still after chunk 1's surviving row.
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 1, 1)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        let k1 = key(1).get();
        assert_eq!(journal(&db).await, [(k1, 1, 1, 0, 1), (k1, 2, 2, 1, 1)]);
        db.close().await.unwrap();
    });
}

#[test]
fn a_reopened_world_numbers_new_journal_rows_after_the_old_ones() {
    let temp = TempDir::new("seq-reopen");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 1, 0, 1), edit(key(2), 1, 0, 1)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        db.close().await.unwrap();

        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 1, 1)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        let k1 = key(1).get();
        // Chunk 1's rows replay in the order the server applied them.
        let rows: Vec<_> = journal(&db)
            .await
            .into_iter()
            .filter(|row| row.0 == k1)
            .collect();
        assert_eq!(rows, [(k1, 1, 1, 0, 1), (k1, 3, 2, 1, 1)]);
        db.close().await.unwrap();
    });
}

/// A journal whose sequence reaches its largest value (a damaged or hand-edited file: no batch
/// can cause it) fails its tick as `Corrupt`, rolls it back and halts the journal; and a file
/// whose largest `seq` is already the largest value is refused at open.
#[test]
fn an_exhausted_journal_sequence_is_corrupt() {
    let temp = TempDir::new("chunk-seq-end");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                checkpoints: vec![uniform_checkpoint(key(1), 1, 3)],
                ..TickBatch::default()
            },
        )
        .await;
        sqlx::query(
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) VALUES (?1, ?2, 2, 0, 3)",
        )
        .bind(key(1).get())
        .bind(i64::MAX - 1)
        .execute(db.writer())
        .await
        .unwrap();
        db.close().await.unwrap();

        // Reopened: the next row would take i64::MAX, the last one, which the writer refuses.
        let db = open(&temp).await;
        let tick = || TickBatch {
            edits: vec![edit(key(1), 3, 1, 4)],
            ..TickBatch::default()
        };
        let exhausted = try_commit(&db, tick()).await;
        assert!(
            matches!(
                exhausted,
                Err(DbError::Corrupt {
                    table: "chunk_edits",
                    ..
                })
            ),
            "{exhausted:?}"
        );
        assert_eq!(journal(&db).await.len(), 1, "the tick rolled back");
        let after = try_commit(&db, tick()).await;
        assert!(matches!(after, Err(DbError::JournalHalted)), "{after:?}");
        sqlx::query("UPDATE chunk_edits SET seq = ?1")
            .bind(i64::MAX)
            .execute(db.writer())
            .await
            .unwrap();
        db.close().await.unwrap();

        let reopened = Database::open(&temp.db(), &crate::DbSettings::default()).await;
        assert!(
            matches!(reopened, Err(crate::OpenError::Corrupt { .. })),
            "{:?}",
            reopened.map(|_| ())
        );
    });
}
