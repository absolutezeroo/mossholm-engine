//! The records of the cells time changes (ADR 0053): their rows, the tick's writes, the schema's
//! checks and what a load answers, on a real file.

use std::time::Duration;

use game_voxel::LocalPos;
use proptest::prelude::*;

use super::{record_from_db, record_to_db};
use crate::test_support::{
    TempDir, block_on, commit, execute, ints, key, open, open_world, try_commit, uniform_checkpoint,
};
use crate::{
    ChunkKey, ChunkLoads, DbError, DbSettings, StoredTimed, TickBatch, TimedRecord, TimedRelease,
    TimedWrite,
};

fn cell(index: u16) -> LocalPos {
    LocalPos::from_index(index).unwrap()
}

fn record(anchor: u64) -> TimedRecord {
    TimedRecord {
        anchor,
        progress: 7,
        speed: 1024,
        seed: u64::MAX - anchor,
    }
}

fn write(chunk: ChunkKey, index: u16, record: Option<TimedRecord>) -> TimedWrite {
    TimedWrite {
        chunk,
        local: cell(index),
        record,
    }
}

fn release(chunk: ChunkKey, at: Option<u64>) -> TimedRelease {
    TimedRelease { chunk, at }
}

/// Loads `chunk` on another thread and waits (real time, bounded) for what its cells keep.
fn load(loads: &ChunkLoads, chunk: ChunkKey) -> StoredTimed {
    let loads = loads.clone();
    let (answer_tx, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer_tx.send(loads.load_blocking(chunk));
    });
    let stored = answer
        .recv_timeout(Duration::from_secs(10))
        .expect("no load answer");
    stored.unwrap().expect("the chunk was saved").timed
}

proptest! {
    #[test]
    fn a_record_goes_through_its_row(
        index in 0_u16..32_768,
        anchor in 0..=i64::MAX.unsigned_abs(),
        progress in 0..=i64::MAX.unsigned_abs(),
        speed in any::<u16>(),
        seed in any::<u64>(),
    ) {
        let record = TimedRecord { anchor, progress, speed, seed };
        prop_assert_eq!(
            record_from_db(i64::from(index), record_to_db(record)),
            Some((cell(index), record))
        );
    }

    #[test]
    fn any_row_is_read_or_left_out(
        local in any::<i64>(),
        anchor in any::<i64>(),
        progress in any::<i64>(),
        speed in any::<i64>(),
        seed in any::<i64>(),
    ) {
        let fits = (0..32_768).contains(&local)
            && anchor >= 0
            && progress >= 0
            && (0..=65_535).contains(&speed);
        prop_assert_eq!(
            record_from_db(local, (anchor, progress, speed, seed)).is_some(),
            fits
        );
    }
}

/// Past what SQLite holds: the largest it does, which the next load reads.
#[test]
fn a_number_past_what_the_table_holds_is_written_as_its_largest() {
    let record = TimedRecord {
        anchor: u64::MAX,
        progress: u64::MAX,
        speed: u16::MAX,
        seed: u64::MAX,
    };
    let row = record_to_db(record);
    assert_eq!(row, (i64::MAX, i64::MAX, 65_535, -1));
    let (_, back) = record_from_db(0, row).unwrap();
    assert_eq!(back.anchor, i64::MAX.unsigned_abs());
    assert_eq!(back.seed, u64::MAX);
}

/// A tick sets rows, replaces and deletes them; a load answers its chunk's own, in cell order, and
/// since when it has been out of the world.
#[test]
fn a_tick_sets_replaces_and_deletes_records() {
    let temp = TempDir::new("timed_rows");
    let world = open_world(&temp, DbSettings::default());
    let mut client = world.client;
    let mut tick = |batch: TickBatch| {
        let committed = client.call_blocking(crate::Request::CommitTick(batch));
        assert!(committed.is_ok(), "{committed:?}");
    };
    tick(TickBatch {
        checkpoints: vec![
            uniform_checkpoint(key(1), 0, 1),
            uniform_checkpoint(key(2), 0, 1),
        ],
        timed: vec![
            write(key(1), 9, Some(record(10))),
            write(key(1), 3, Some(record(11))),
            write(key(1), 5, Some(record(12))),
            write(key(3), 0, Some(record(13))),
        ],
        ..Default::default()
    });
    assert_eq!(
        load(&world.loads, key(1)),
        StoredTimed {
            cells: vec![
                (cell(3), record(11)),
                (cell(5), record(12)),
                (cell(9), record(10)),
            ],
            released: None,
            unreadable: 0,
        }
    );
    assert_eq!(load(&world.loads, key(2)), StoredTimed::default());

    tick(TickBatch {
        timed: vec![
            write(key(1), 3, Some(record(20))),
            write(key(1), 5, None),
            // No row there: nothing to delete is no error.
            write(key(1), 6, None),
        ],
        released: vec![release(key(1), Some(50)), release(key(2), Some(50))],
        ..Default::default()
    });
    let stored = load(&world.loads, key(1));
    assert_eq!(stored.cells, [(cell(3), record(20)), (cell(9), record(10))]);
    assert_eq!(stored.released, Some(50));
    // Without a cell there is nothing to say since when.
    assert_eq!(load(&world.loads, key(2)), StoredTimed::default());

    // Left again later, then back.
    tick(TickBatch {
        released: vec![release(key(1), Some(80))],
        ..Default::default()
    });
    assert_eq!(load(&world.loads, key(1)).released, Some(80));
    tick(TickBatch {
        released: vec![release(key(1), None)],
        ..Default::default()
    });
    assert_eq!(load(&world.loads, key(1)).released, None);
    // The chunk never saved: its cells wait for it.
    assert_eq!(world.loads.load_blocking(key(3)).unwrap(), None);
    world.writer.shutdown().unwrap();
}

/// The world opens again: the chunks left loaded are out of it since then, once, whatever stopped the
/// run; those that had left before keep their time, and those without a cell have none.
#[test]
fn chunks_left_loaded_are_released_when_the_world_opens() {
    let temp = TempDir::new("timed_open");
    let world = open_world(&temp, DbSettings::default());
    let mut client = world.client;
    client.release_timed_blocking(5).unwrap();
    let chunks = [1, 2, 3, 4].map(key);
    let committed = client.call_blocking(crate::Request::CommitTick(TickBatch {
        checkpoints: chunks.map(|chunk| uniform_checkpoint(chunk, 0, 1)).to_vec(),
        timed: vec![
            write(key(1), 0, Some(record(10))),
            write(key(1), 9, Some(record(10))),
            write(key(2), 3, Some(record(10))),
            write(key(4), 3, Some(record(10))),
        ],
        released: vec![release(key(2), Some(50))],
        ..Default::default()
    }));
    assert!(committed.is_ok(), "{committed:?}");
    for at in [80, 90] {
        client.release_timed_blocking(at).unwrap();
        let released = chunks.map(|chunk| load(&world.loads, chunk).released);
        assert_eq!(released, [Some(80), Some(50), None, Some(80)]);
    }
    drop(client);
    world.writer.shutdown().unwrap();
}

/// Two writes of one cell, or two releases of one chunk, have no meaning: refused before anything is
/// written.
#[test]
fn a_cell_and_a_chunk_are_written_once_a_tick() {
    let temp = TempDir::new("timed_twice");
    block_on(async {
        for batch in [
            TickBatch {
                timed: vec![write(key(1), 3, Some(record(1))), write(key(1), 3, None)],
                ..Default::default()
            },
            TickBatch {
                released: vec![release(key(1), Some(3)), release(key(1), None)],
                ..Default::default()
            },
        ] {
            // A refused batch halts the journal: a database for each.
            let db = open(&temp).await;
            let twice = try_commit(&db, batch).await;
            assert!(matches!(twice, Err(DbError::InvalidBatch(_))), "{twice:?}");
            db.close().await.unwrap();
        }
        // The same cell of two chunks is two cells.
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                timed: vec![
                    write(key(1), 3, Some(record(1))),
                    write(key(2), 3, Some(record(1))),
                ],
                ..Default::default()
            },
        )
        .await;
        db.close().await.unwrap();
    });
}

/// The schema holds no row a load would leave out.
#[test]
fn the_schema_checks_the_timed_rows() {
    let temp = TempDir::new("timed_schema");
    block_on(async {
        let db = open(&temp).await;
        let insert = "INSERT INTO timed_cell (chunk, local, anchor, progress, speed, seed) \
                      VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
        assert!(
            execute(&db, insert, ints(&[1, 32_767, 0, 0, 65_535, -1]))
                .await
                .is_ok()
        );
        for values in [
            [-1, 0, 0, 0, 0, 0],
            [1, -1, 0, 0, 0, 0],
            [1, 32_768, 0, 0, 0, 0],
            [1, 0, -1, 0, 0, 0],
            [1, 0, 0, -1, 0, 0],
            [1, 0, 0, 0, -1, 0],
            [1, 0, 0, 0, 65_536, 0],
        ] {
            assert!(
                execute(&db, insert, ints(&values)).await.is_err(),
                "{values:?}"
            );
        }
        let release = "INSERT INTO timed_chunk (chunk, released) VALUES (?1, ?2)";
        assert!(execute(&db, release, ints(&[1, 0])).await.is_ok());
        for values in [[-1, 0], [2, -1]] {
            assert!(execute(&db, release, ints(&values)).await.is_err());
        }
        db.close().await.unwrap();
    });
}

/// A row damaged by hand is left out and counted: the chunk still loads, with its other cells.
#[test]
fn a_damaged_row_never_costs_its_chunk() {
    let temp = TempDir::new("timed_damaged");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                checkpoints: vec![uniform_checkpoint(key(1), 4, 5)],
                timed: vec![
                    write(key(1), 3, Some(record(1))),
                    write(key(1), 4, Some(record(2))),
                ],
                released: vec![release(key(1), Some(9))],
                ..Default::default()
            },
        )
        .await;
        for (sql, values) in [
            ("PRAGMA ignore_check_constraints = ON", Vec::new()),
            (
                "UPDATE timed_cell SET speed = 65536 WHERE local = ?1",
                ints(&[3]),
            ),
            ("UPDATE timed_chunk SET released = ?1", ints(&[-1])),
        ] {
            execute(&db, sql, values).await.unwrap();
        }
        db.close().await.unwrap();
    });
    // `quick_check` would refuse the file at open: off, the load itself judges the rows.
    let world = open_world(
        &temp,
        DbSettings {
            quick_check: false,
            ..DbSettings::default()
        },
    );
    assert_eq!(
        load(&world.loads, key(1)),
        StoredTimed {
            cells: vec![(cell(4), record(2))],
            released: None,
            unreadable: 2,
        }
    );
    world.writer.shutdown().unwrap();
}
