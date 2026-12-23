//! `Request::CommitTick` on a real file: journal rows, checkpoints, rollback, `seq` in each
//! chunk and across a reopen.

use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

use super::INSERT_EDIT;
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
        assert_eq!(journal(&db).await, [(key(3).get(), 1, 1, 0, 2)]);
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
        // The batch's second edit (revision 2) is refused by the database itself.
        sqlx::query(
            "CREATE TEMP TRIGGER refuse BEFORE INSERT ON chunk_edits WHEN NEW.revision = 2 \
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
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
        assert!(journal(&db).await.is_empty());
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
        assert!(journal(&db).await.is_empty());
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
fn a_chunks_rows_follow_its_own_last_one() {
    let temp = TempDir::new("seq-per-chunk");
    block_on(async {
        let db = open(&temp).await;
        // Each chunk's rows are numbered from 1; chunk 2's checkpoint deletes its own.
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
        // Reopened: chunk 1's new row follows its surviving one, chunk 2's is the first again.
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 1, 1), edit(key(2), 2, 1, 1)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        let (k1, k2) = (key(1).get(), key(2).get());
        let mut expected = [(k1, 1, 1, 0, 1), (k1, 2, 2, 1, 1), (k2, 1, 2, 1, 1)];
        expected.sort_unstable();
        assert_eq!(journal(&db).await, expected);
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
        assert_eq!(rows, [(k1, 1, 1, 0, 1), (k1, 2, 2, 1, 1)]);
        db.close().await.unwrap();
    });
}

/// A chunk's last row is found by the key, never by reading the journal.
#[test]
fn a_journal_row_is_numbered_by_a_key_lookup() {
    let temp = TempDir::new("seq-plan");
    block_on(async {
        let db = open(&temp).await;
        const PLAN: &str = "EXPLAIN QUERY PLAN INSERT INTO chunk_edits \
             (chunk, seq, revision, local, block, second, fluid) \
             VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM chunk_edits WHERE chunk = ?1), \
             ?2, ?3, ?4, ?5, ?6)";
        assert_eq!(PLAN.strip_prefix("EXPLAIN QUERY PLAN "), Some(INSERT_EDIT));
        let mut plan = sqlx::query_as::<_, (i64, i64, i64, String)>(PLAN);
        for value in [key(1).get(), 1, 0, 1, 0, 0] {
            plan = plan.bind(value);
        }
        let steps = plan.fetch_all(db.writer()).await.unwrap();
        assert!(
            steps
                .iter()
                .any(|(.., step)| step == "SEARCH chunk_edits USING PRIMARY KEY (chunk=?)"),
            "{steps:?}"
        );
        assert!(
            steps.iter().all(|(.., step)| !step.contains("SCAN chunk")),
            "{steps:?}"
        );
        db.close().await.unwrap();
    });
}

/// Journal rows numbered up to the end of the type (a damaged or hand-edited file: no batch can
/// cause it) make their own chunk unreadable, so it is never edited, and touch nothing else.
/// Failed before (audit A49): every open read the whole journal for its largest `seq`, and
/// refused the world for this one.
#[test]
fn an_exhausted_sequence_is_damage_of_its_chunk_only() {
    let temp = TempDir::new("chunk-seq-end");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                checkpoints: vec![
                    uniform_checkpoint(key(1), 1, 3),
                    uniform_checkpoint(key(2), 1, 3),
                ],
                ..TickBatch::default()
            },
        )
        .await;
        sqlx::query(
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) VALUES (?1, ?2, 2, 0, 3)",
        )
        .bind(key(1).get())
        .bind(i64::MAX)
        .execute(db.writer())
        .await
        .unwrap();
        db.close().await.unwrap();

        let db = open(&temp).await;
        let mut connection = db.writer().acquire().await.unwrap();
        let damaged = crate::writer::load_chunk(&mut connection, key(1)).await;
        assert!(
            matches!(
                damaged,
                Err(DbError::Corrupt {
                    table: "chunk_edits",
                    ..
                })
            ),
            "{damaged:?}"
        );
        drop(connection);
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(2), 2, 1, 4)],
                ..TickBatch::default()
            },
        )
        .await;
        let k2 = key(2).get();
        assert!(journal(&db).await.contains(&(k2, 1, 2, 1, 4)));
        db.close().await.unwrap();
    });
}
