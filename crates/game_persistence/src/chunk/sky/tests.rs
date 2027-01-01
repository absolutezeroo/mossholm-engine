//! Stored sky columns (ADR 0042): the masks' bytes, the tick's writes, the schema's
//! checks and the column load, on a real file.

use std::time::Duration;

use game_voxel::{ChunkPos, chunk::ColumnMask};
use proptest::prelude::*;

use super::{MASK_BYTES, column_from, mask_from_db, mask_to_db};
use crate::test_support::Value;
use crate::test_support::{TempDir, block_on, commit, execute, open, open_world, try_commit};
use crate::{ChunkKey, ChunkLoads, DbError, DbSettings, SkyAnswer, SkyRow, SkyWrite, TickBatch};

fn mask(rows: [u32; 32]) -> ColumnMask {
    ColumnMask::from_rows(rows)
}

fn at(x: i32, y: i32, z: i32) -> ChunkKey {
    ChunkKey::main(ChunkPos::new(x, y, z)).unwrap()
}

fn row(columns: u32, generated: u32) -> SkyRow {
    SkyRow {
        columns: mask([columns; 32]),
        generated: mask([generated; 32]),
    }
}

fn set(chunk: ChunkKey, row: SkyRow) -> SkyWrite {
    SkyWrite {
        chunk,
        row: Some(row),
    }
}

fn batch(sky: Vec<SkyWrite>) -> TickBatch {
    TickBatch {
        sky,
        ..Default::default()
    }
}

/// Loads `chunk`'s column on another thread and waits (real time, bounded) for its answer.
fn load_sky(loads: &ChunkLoads, chunk: ChunkKey) -> SkyAnswer {
    let loads = loads.clone();
    let (answer_tx, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer_tx.send(loads.load_sky_blocking(chunk));
    });
    answer
        .recv_timeout(Duration::from_secs(10))
        .expect("no sky answer")
}

proptest! {
    #[test]
    fn a_mask_goes_through_its_bytes(rows in prop::array::uniform32(any::<u32>())) {
        let bytes = mask_to_db(mask(rows));
        prop_assert_eq!(bytes.len(), MASK_BYTES);
        prop_assert_eq!(mask_from_db(&bytes).unwrap(), mask(rows));
    }
}

#[test]
fn a_mask_of_another_length_is_corrupt() {
    for len in [0, 127, 129] {
        assert!(matches!(
            mask_from_db(&vec![0; len]),
            Err(DbError::Corrupt { .. })
        ));
    }
    // Row z, bit x: little-endian words in row order.
    let mut bytes = vec![0; MASK_BYTES];
    bytes[4] = 0b10;
    let mut expected = ColumnMask::EMPTY;
    expected.insert(1, 1);
    assert_eq!(mask_from_db(&bytes).unwrap(), expected);
}

/// The key range of a column: from the chunk to the world's top layer, the same `x` and `z`.
#[test]
fn a_column_runs_from_its_chunk_to_the_worlds_top() {
    let (first, last) = column_from(at(3, -5, -7));
    assert_eq!(first, at(3, -5, -7).get());
    assert_eq!(last, at(3, 15, -7).get());
    assert!(ChunkKey::main(ChunkPos::new(3, 16, -7)).is_none());
    // Every key between is a chunk of that column.
    for raw in first..=last {
        let pos = ChunkKey::from_raw(raw).unwrap().pos();
        assert_eq!((pos.x, pos.z), (3, -7));
    }
}

/// A tick sets rows (replaced when set again) and deletes them; two writes of one chunk in a
/// tick are refused before anything is written.
#[test]
fn a_tick_sets_replaces_and_deletes_sky_rows() {
    let temp = TempDir::new("sky_rows");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            batch(vec![
                set(at(0, 1, 0), row(1, 0)),
                set(at(0, 2, 0), row(2, 0)),
            ]),
        )
        .await;
        commit(&db, batch(vec![set(at(0, 1, 0), row(3, 1))])).await;
        commit(
            &db,
            batch(vec![SkyWrite {
                chunk: at(0, 2, 0),
                row: None,
            }]),
        )
        .await;
        let rows: Vec<(i64, Vec<u8>, Vec<u8>)> =
            sqlx::query_as("SELECT key, columns, generated FROM chunk_sky ORDER BY key")
                .fetch_all(db.writer())
                .await
                .unwrap();
        assert_eq!(
            rows,
            vec![(
                at(0, 1, 0).get(),
                mask_to_db(mask([3; 32])),
                mask_to_db(mask([1; 32]))
            )]
        );
        let twice = try_commit(
            &db,
            batch(vec![
                set(at(5, 0, 5), row(1, 0)),
                set(at(5, 0, 5), row(2, 0)),
            ]),
        )
        .await;
        assert!(matches!(twice, Err(DbError::InvalidBatch(_))), "{twice:?}");
        db.close().await.unwrap();
    });
}

/// The schema refuses a mask of another length and a negative key.
#[test]
fn the_schema_checks_the_sky_rows() {
    let temp = TempDir::new("sky_schema");
    block_on(async {
        let db = open(&temp).await;
        let insert = "INSERT INTO chunk_sky (key, columns, generated) VALUES (?1, ?2, ?3)";
        let good = || Value::Blob(vec![0; MASK_BYTES]);
        assert!(
            execute(&db, insert, vec![Value::Int(1), good(), good()])
                .await
                .is_ok()
        );
        for values in [
            vec![Value::Int(2), Value::Blob(vec![0; 127]), good()],
            vec![Value::Int(3), good(), Value::Blob(vec![0; 129])],
            vec![Value::Int(-1), good(), good()],
            vec![Value::Int(4), Value::Null, good()],
        ] {
            assert!(execute(&db, insert, values).await.is_err());
        }
        db.close().await.unwrap();
    });
}

/// A sky load answers the rows of its chunk's column from it up, bottom first: never a row
/// below it nor of another column; a damaged row is `Corrupt`.
#[test]
fn a_sky_load_answers_its_column_from_the_chunk_up() {
    let temp = TempDir::new("sky_load");
    let world = open_world(&temp, DbSettings::default());
    let mut client = world.client;
    let committed = client.call_blocking(crate::Request::CommitTick(batch(vec![
        set(at(2, -3, 4), row(1, 0)),
        set(at(2, 0, 4), row(2, 0)),
        set(at(2, 15, 4), row(3, 0)),
        set(at(2, 1, 5), row(4, 0)),
        set(at(3, 1, 4), row(5, 0)),
    ])));
    assert!(committed.is_ok(), "{committed:?}");
    assert_eq!(
        load_sky(&world.loads, at(2, -1, 4)).unwrap(),
        vec![(at(2, 0, 4), row(2, 0)), (at(2, 15, 4), row(3, 0))]
    );
    assert_eq!(
        load_sky(&world.loads, at(2, -3, 4)).unwrap().len(),
        3,
        "the chunk's own row counts"
    );
    assert_eq!(load_sky(&world.loads, at(9, 0, 9)).unwrap(), Vec::new());
    world.writer.shutdown().unwrap();

    // A row damaged by hand (its `CHECK`s ignored): refused, never a mask.
    block_on(async {
        let db = open(&temp).await;
        execute(&db, "PRAGMA ignore_check_constraints = ON", Vec::new())
            .await
            .unwrap();
        execute(
            &db,
            "UPDATE chunk_sky SET columns = ?2 WHERE key = ?1",
            vec![Value::Int(at(2, 0, 4).get()), Value::Blob(vec![1; 3])],
        )
        .await
        .unwrap();
        db.close().await.unwrap();
    });
    // `quick_check` would refuse the file at open: off, the load itself must refuse the row.
    let world = open_world(
        &temp,
        DbSettings {
            quick_check: false,
            ..DbSettings::default()
        },
    );
    assert!(matches!(
        load_sky(&world.loads, at(2, 0, 4)),
        Err(DbError::Corrupt { .. })
    ));
    world.writer.shutdown().unwrap();
}
