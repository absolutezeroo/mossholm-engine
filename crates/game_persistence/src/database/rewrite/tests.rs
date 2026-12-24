//! The chunk key walk and rewrites on a real file: pages, what a rewrite writes and deletes,
//! refusals, a failure half-way, a halted journal, the stored surfaces of rewritten columns.

use super::*;
use crate::chunk::mask_to_db;
use crate::test_support::{
    TempDir, Value, block_on, commit, edit, execute, key, open, uniform_checkpoint,
};
use crate::{MetaKey, Outcome, Request, SkyRow, SkyWrite, SurfaceEntry, SurfaceWrite, TickBatch};
use game_voxel::ColumnMask;

/// Chunk keys of the journal rows, in order.
async fn journal_chunks(db: &Database) -> Vec<i64> {
    sqlx::query_scalar("SELECT chunk FROM chunk_edits ORDER BY chunk, seq")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

async fn chunk_rows(db: &Database) -> Vec<(i64, i64)> {
    sqlx::query_as("SELECT key, revision FROM chunk ORDER BY key")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

async fn meta(db: &Database, key: MetaKey) -> Option<String> {
    match db.handle(Request::GetMeta(key)).await.unwrap() {
        Outcome::Meta(value) => value,
        other => panic!("{other:?}"),
    }
}

fn set(key: MetaKey, value: &str) -> MetaChange {
    MetaChange {
        key,
        value: Some(value.to_owned()),
    }
}

/// Six saved chunks, the first two with two journal rows each.
async fn saved_chunks(db: &Database) {
    commit(
        db,
        TickBatch {
            checkpoints: (0..6).map(|x| uniform_checkpoint(key(x), 1, 1)).collect(),
            ..TickBatch::default()
        },
    )
    .await;
    commit(
        db,
        TickBatch {
            edits: vec![
                edit(key(0), 2, 3, 2),
                edit(key(0), 3, 4, 2),
                edit(key(1), 2, 3, 2),
                edit(key(1), 3, 4, 2),
            ],
            ..TickBatch::default()
        },
    )
    .await;
}

#[test]
fn the_saved_chunks_are_walked_page_by_page_in_key_order() {
    let temp = TempDir::new("rewrite-keys");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        let mut expected: Vec<ChunkKey> = (0..6).map(key).collect();
        expected.sort();
        // A damaged row whose key is no chunk of the world: listed apart, the walk goes on.
        let bad = i64::MAX - 1;
        assert!(ChunkKey::from_raw(bad).is_none());
        execute(
            &db,
            "INSERT INTO chunk (key, format, codec, dict_id, revision, data, parts_codec, parts) \
             SELECT ?1, format, codec, dict_id, revision, data, parts_codec, parts \
             FROM chunk WHERE key = ?2",
            vec![Value::Int(bad), Value::Int(key(0).get())],
        )
        .await
        .unwrap();
        let mut walked = Vec::new();
        let mut invalid = Vec::new();
        let mut after = None;
        loop {
            let page = db.chunk_keys(after, 4).await.unwrap();
            assert!(page.rows <= 4);
            assert_eq!(page.rows, page.keys.len() + page.invalid.len());
            let Some(last) = page.last else { break };
            walked.extend(page.keys);
            invalid.extend(page.invalid);
            after = Some(last);
        }
        assert_eq!(walked, expected);
        assert_eq!(invalid, [bad]);
        assert_eq!(db.chunk_keys(None, 0).await.unwrap().rows, 0);
        // Past the cap, one page still answers.
        assert_eq!(db.chunk_keys(None, u32::MAX).await.unwrap().keys, expected);
        let through_request = db
            .handle(Request::ChunkKeys {
                after: Some(expected[3].get()),
                limit: 10,
            })
            .await
            .unwrap();
        let Outcome::ChunkKeys(page) = through_request else {
            panic!("{through_request:?}")
        };
        assert_eq!(page.keys, expected[4..].to_vec());
    });
}

/// Each page starts at its key instead of reading the table again from its first row. Failed
/// before (audit A48): the plan was `SCAN chunk`, and walking 400,000 chunks took 7.9 s instead
/// of 0.5 s.
#[test]
fn a_page_of_the_key_walk_starts_at_its_key() {
    const PLAN: &str =
        "EXPLAIN QUERY PLAN SELECT key FROM chunk WHERE key > ?1 ORDER BY key LIMIT ?2";
    assert_eq!(
        PLAN.strip_prefix("EXPLAIN QUERY PLAN "),
        Some(CHUNK_KEY_PAGE)
    );
    let temp = TempDir::new("rewrite-plan");
    block_on(async {
        let db = open(&temp).await;
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(PLAN)
            .bind(7_i64)
            .bind(4_i64)
            .fetch_all(db.writer())
            .await
            .unwrap();
        let steps: Vec<&str> = plan.iter().map(|(.., step)| step.as_str()).collect();
        assert_eq!(steps, ["SEARCH chunk USING INTEGER PRIMARY KEY (rowid>?)"]);
    });
}

#[test]
fn a_rewrite_replaces_its_chunks_deletes_their_journal_and_changes_meta() {
    let temp = TempDir::new("rewrite-writes");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        db.handle(Request::SetMeta {
            key: MetaKey::ContentRemoval,
            value: "marker".to_owned(),
        })
        .await
        .unwrap();
        let rewrite = Rewrite {
            checkpoints: vec![
                uniform_checkpoint(key(0), 4, 0),
                uniform_checkpoint(key(5), 2, 0),
            ],
            meta: vec![
                MetaChange {
                    key: MetaKey::ContentRemoval,
                    value: None,
                },
                set(MetaKey::RemovedBlocks, "2"),
            ],
            ..Rewrite::default()
        };
        let outcome = db.handle(Request::Rewrite(rewrite)).await.unwrap();
        let Outcome::Rewritten(saved) = outcome else {
            panic!("{outcome:?}")
        };
        assert_eq!(
            saved
                .iter()
                .map(|s| (s.chunk, s.revision.0))
                .collect::<Vec<_>>(),
            [(key(0), 4), (key(5), 2)]
        );
        // Chunk 0's journal is gone, chunk 1's stays.
        assert_eq!(journal_chunks(&db).await, [key(1).get(), key(1).get()]);
        let rows = chunk_rows(&db).await;
        assert_eq!(rows.len(), 6);
        assert!(rows.contains(&(key(0).get(), 4)) && rows.contains(&(key(5).get(), 2)));
        assert!(rows.contains(&(key(1).get(), 1)));
        assert_eq!(meta(&db, MetaKey::ContentRemoval).await, None);
        assert_eq!(
            meta(&db, MetaKey::RemovedBlocks).await.as_deref(),
            Some("2")
        );
        // Deleting a key that is not there is no error.
        let again = Rewrite {
            meta: vec![MetaChange {
                key: MetaKey::ContentRemoval,
                value: None,
            }],
            ..Rewrite::default()
        };
        assert_eq!(db.rewrite(&again).await.unwrap(), []);
    });
}

/// A forgotten chunk (ADR 0037, the repair of unreadable chunks) leaves nothing behind: a
/// journal row left would be damage, or be replayed over the chunk generated in its place.
#[test]
fn a_rewrite_deletes_a_forgotten_chunk_with_all_that_is_stored_about_it() {
    let temp = TempDir::new("rewrite-forgotten");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        for x in [0, 1] {
            execute(
                &db,
                "INSERT INTO chunk_sky (key, columns, generated) \
                 VALUES (?1, zeroblob(128), zeroblob(128))",
                vec![Value::Int(key(x).get())],
            )
            .await
            .unwrap();
            for insert in [
                "INSERT INTO timed_cell (chunk, local, anchor, progress, speed, seed) \
                 VALUES (?1, 3, 0, 0, 1024, 7)",
                "INSERT INTO timed_chunk (chunk, released) VALUES (?1, 20)",
            ] {
                execute(&db, insert, vec![Value::Int(key(x).get())])
                    .await
                    .unwrap();
            }
        }
        let rewrite = Rewrite {
            // One of them was never saved: nothing to delete is no error.
            forgotten: vec![key(0), key(9)],
            meta: vec![set(MetaKey::ChunkRepairs, "1")],
            ..Rewrite::default()
        };
        assert_eq!(db.rewrite(&rewrite).await.unwrap(), []);
        assert_eq!(journal_chunks(&db).await, [key(1).get(), key(1).get()]);
        let rows = chunk_rows(&db).await;
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|&(row, _)| row != key(0).get()));
        let sky: Vec<i64> = sqlx::query_scalar("SELECT key FROM chunk_sky")
            .fetch_all(db.writer())
            .await
            .unwrap();
        assert_eq!(sky, [key(1).get()]);
        for left in [
            "SELECT chunk FROM timed_cell",
            "SELECT chunk FROM timed_chunk",
        ] {
            let chunks: Vec<i64> = sqlx::query_scalar(left)
                .fetch_all(db.writer())
                .await
                .unwrap();
            assert_eq!(chunks, [key(1).get()], "{left}");
        }
        assert_eq!(meta(&db, MetaKey::ChunkRepairs).await.as_deref(), Some("1"));
    });
}

#[test]
fn a_rewrite_naming_a_chunk_or_a_key_twice_is_refused_and_writes_nothing() {
    let temp = TempDir::new("rewrite-refused");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        let before = (chunk_rows(&db).await, journal_chunks(&db).await);
        let two_checkpoints = Rewrite {
            checkpoints: vec![
                uniform_checkpoint(key(0), 4, 0),
                uniform_checkpoint(key(0), 5, 0),
            ],
            ..Rewrite::default()
        };
        let written_and_forgotten = Rewrite {
            checkpoints: vec![uniform_checkpoint(key(0), 4, 0)],
            forgotten: vec![key(0)],
            ..Rewrite::default()
        };
        let two_changes = Rewrite {
            checkpoints: vec![uniform_checkpoint(key(2), 4, 0)],
            meta: vec![
                set(MetaKey::RemovedBlocks, "1"),
                set(MetaKey::RemovedBlocks, "2"),
            ],
            ..Rewrite::default()
        };
        let sky = SkyWrite {
            chunk: key(2),
            row: None,
        };
        let two_skies = Rewrite {
            sky: vec![sky, sky],
            ..Rewrite::default()
        };
        for rewrite in [
            two_checkpoints,
            written_and_forgotten,
            two_changes,
            two_skies,
        ] {
            assert!(matches!(
                db.rewrite(&rewrite).await,
                Err(DbError::InvalidBatch(_))
            ));
        }
        assert_eq!((chunk_rows(&db).await, journal_chunks(&db).await), before);
        assert_eq!(meta(&db, MetaKey::RemovedBlocks).await, None);
    });
}

/// A failure after the checkpoints are written rolls them back with the rest.
#[test]
fn a_rewrite_failing_half_way_writes_nothing() {
    let temp = TempDir::new("rewrite-half-way");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        let before = (chunk_rows(&db).await, journal_chunks(&db).await);
        execute(
            &db,
            "CREATE TRIGGER refuse BEFORE INSERT ON world_meta \
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
            Vec::new(),
        )
        .await
        .unwrap();
        let rewrite = Rewrite {
            checkpoints: vec![uniform_checkpoint(key(0), 4, 0)],
            meta: vec![set(MetaKey::ContentRemoval, "cursor")],
            ..Rewrite::default()
        };
        assert!(matches!(db.rewrite(&rewrite).await, Err(DbError::Sql(_))));
        assert_eq!((chunk_rows(&db).await, journal_chunks(&db).await), before);
        // The journal is not halted by it: ticks still commit.
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(3), 2, 1, 2)],
                ..TickBatch::default()
            },
        )
        .await;
    });
}

#[test]
fn a_halted_journal_refuses_a_rewrite() {
    let temp = TempDir::new("rewrite-halted");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        db.journal_halted.store(true, Ordering::Relaxed);
        let rewrite = Rewrite {
            checkpoints: vec![uniform_checkpoint(key(0), 4, 0)],
            ..Rewrite::default()
        };
        assert!(matches!(
            db.rewrite(&rewrite).await,
            Err(DbError::JournalHalted)
        ));
        assert!(chunk_rows(&db).await.contains(&(key(0).get(), 1)));
    });
}

/// A rewrite sets and deletes sky rows with its checkpoints, or not at all.
#[test]
fn a_rewrite_changes_the_sky_of_its_chunks_with_them() {
    let temp = TempDir::new("rewrite-sky");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        let mut roof = ColumnMask::EMPTY;
        roof.insert(1, 0);
        let mut both = roof;
        both.insert(2, 0);
        let row = |columns| {
            Some(SkyRow {
                columns,
                generated: ColumnMask::EMPTY,
            })
        };
        let write = |x, row| SkyWrite { chunk: key(x), row };
        commit(
            &db,
            TickBatch {
                sky: vec![
                    write(0, row(both)),
                    write(1, row(both)),
                    write(2, row(both)),
                ],
                ..TickBatch::default()
            },
        )
        .await;
        let stored = async || -> Vec<(i64, Vec<u8>)> {
            sqlx::query_as("SELECT key, columns FROM chunk_sky ORDER BY key")
                .fetch_all(db.writer())
                .await
                .unwrap()
        };
        let before = stored().await;
        let rewrite = Rewrite {
            checkpoints: vec![
                uniform_checkpoint(key(0), 4, 0),
                uniform_checkpoint(key(1), 4, 0),
            ],
            sky: vec![write(0, row(roof)), write(1, None)],
            meta: vec![set(MetaKey::RemovedBlocks, "2")],
            ..Rewrite::default()
        };
        execute(
            &db,
            "CREATE TRIGGER refuse BEFORE INSERT ON world_meta \
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
            Vec::new(),
        )
        .await
        .unwrap();
        assert!(matches!(db.rewrite(&rewrite).await, Err(DbError::Sql(_))));
        assert_eq!(stored().await, before);
        execute(&db, "DROP TRIGGER refuse", Vec::new())
            .await
            .unwrap();
        db.rewrite(&rewrite).await.unwrap();
        let mut expected = vec![
            (key(0).get(), mask_to_db(roof)),
            (key(2).get(), mask_to_db(both)),
        ];
        expected.sort();
        assert_eq!(stored().await, expected);
    });
}

/// The stored surface rows (ADR 0046 step L3), in key order.
async fn surface_columns(db: &Database) -> Vec<i64> {
    sqlx::query_scalar("SELECT key FROM column_surface ORDER BY key")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// A rewrite deletes the stored surface of every chunk column it rewrites a chunk of (a top
/// may name a removed block), and no other; a rewrite that fails deletes none.
#[test]
fn a_rewrite_deletes_the_stored_surface_of_its_chunk_columns() {
    let temp = TempDir::new("rewrite-surface");
    block_on(async {
        let db = open(&temp).await;
        saved_chunks(&db).await;
        let entry = SurfaceEntry {
            index: 3,
            top: game_voxel::Top {
                height: 12,
                block: game_voxel::BlockId(2),
            },
        };
        let columns: Vec<ColumnKey> = [0, 1, 5]
            .into_iter()
            .map(|x| ColumnKey::of_chunk(key(x)))
            .chain(ColumnKey::of(40, 40))
            .collect();
        commit(
            &db,
            TickBatch {
                surface: columns
                    .iter()
                    .map(|&column| SurfaceWrite {
                        column,
                        entries: vec![entry],
                    })
                    .collect(),
                ..TickBatch::default()
            },
        )
        .await;
        let mut all: Vec<i64> = columns.iter().map(|column| column.get()).collect();
        all.sort_unstable();
        assert_eq!(surface_columns(&db).await, all);
        let rewrite = Rewrite {
            checkpoints: vec![
                uniform_checkpoint(key(0), 4, 0),
                uniform_checkpoint(key(5), 2, 0),
            ],
            meta: vec![set(MetaKey::RemovedBlocks, "2")],
            ..Rewrite::default()
        };
        // Failing after its deletions: none of them stays.
        execute(
            &db,
            "CREATE TRIGGER refuse BEFORE INSERT ON world_meta \
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
            Vec::new(),
        )
        .await
        .unwrap();
        assert!(matches!(db.rewrite(&rewrite).await, Err(DbError::Sql(_))));
        assert_eq!(surface_columns(&db).await, all);
        execute(&db, "DROP TRIGGER refuse", Vec::new())
            .await
            .unwrap();
        db.rewrite(&rewrite).await.unwrap();
        let mut kept = vec![
            ColumnKey::of_chunk(key(1)).get(),
            ColumnKey::of(40, 40).unwrap().get(),
        ];
        kept.sort_unstable();
        assert_eq!(surface_columns(&db).await, kept);
    });
}
