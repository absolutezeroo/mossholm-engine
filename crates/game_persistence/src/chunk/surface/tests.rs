//! Stored surfaces (ADR 0046): the rows' bytes, the tick's writes and refusals, the
//! schema's checks, atomicity with the rest of the tick, and the rectangle load, on a real
//! file.

use std::collections::BTreeMap;
use std::time::Duration;

use game_protocol::PlayerId;
use game_voxel::{BlockId, SubBlockPos, Top, WORLD_MAX_Y, WORLD_MIN_Y};
use proptest::prelude::*;

use super::{
    ENTRY_BYTES, MAX_SURFACE_BYTES, SURFACE_COLUMNS, check_entries, entries_from_db, entries_to_db,
};
use crate::test_support::{
    TempDir, Value, block_on, commit, execute, open, open_world, try_commit,
};
use crate::{
    ChunkLoads, ColumnKey, DbError, DbSettings, PlayerSave, PlayerSession, PlayerSnapshot, RealmId,
    Request, SurfaceAnswer, SurfaceEntry, SurfaceWrite, TickBatch,
};

fn entry(index: u16, height: i16, block: u16) -> SurfaceEntry {
    SurfaceEntry {
        index,
        top: Top {
            height,
            block: BlockId(block),
        },
    }
}

fn column(x: i32, z: i32) -> ColumnKey {
    ColumnKey::main(x, z).unwrap()
}

fn write(x: i32, z: i32, entries: Vec<SurfaceEntry>) -> SurfaceWrite {
    SurfaceWrite {
        column: column(x, z),
        entries,
    }
}

fn batch(surface: Vec<SurfaceWrite>) -> TickBatch {
    TickBatch {
        surface,
        ..Default::default()
    }
}

/// Every stored row, in key order.
async fn rows(db: &crate::database::Database) -> Vec<(i64, Vec<u8>)> {
    sqlx::query_as("SELECT key, surface FROM column_surface ORDER BY key")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// Loads the rectangle on another thread and waits (real time, bounded) for its answer.
fn load_surface(loads: &ChunkLoads, min: (i32, i32), max: (i32, i32)) -> SurfaceAnswer {
    let loads = loads.clone();
    let (answer_tx, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer_tx.send(loads.load_surface_blocking(RealmId::MAIN, min, max));
    });
    answer
        .recv_timeout(Duration::from_secs(10))
        .expect("no surface answer")
}

fn sorted_entries() -> impl Strategy<Value = Vec<SurfaceEntry>> {
    prop::collection::btree_map(
        0..SURFACE_COLUMNS,
        (WORLD_MIN_Y..WORLD_MAX_Y, any::<u16>()),
        1..64,
    )
    .prop_map(|columns: BTreeMap<u16, (i32, u16)>| {
        columns
            .into_iter()
            .map(|(index, (height, block))| entry(index, i16::try_from(height).unwrap(), block))
            .collect()
    })
}

proptest! {
    #[test]
    fn entries_go_through_their_bytes(entries in sorted_entries()) {
        prop_assert!(check_entries(&entries).is_ok());
        let bytes = entries_to_db(&entries);
        prop_assert_eq!(bytes.len(), entries.len() * ENTRY_BYTES);
        prop_assert_eq!(entries_from_db(column(-3, 7), &bytes).unwrap(), entries);
    }

    /// Any bytes: entries or `Corrupt`, never a panic.
    #[test]
    fn any_bytes_are_entries_or_corrupt(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        match entries_from_db(column(0, 0), &bytes) {
            Ok(entries) => prop_assert!(check_entries(&entries).is_ok()),
            Err(error) => {
                let corrupt = matches!(error, DbError::Corrupt { table: "column_surface", .. });
                prop_assert!(corrupt);
            }
        }
    }
}

/// The layout: index, height, block, each little endian.
#[test]
fn an_entry_is_six_little_endian_bytes() {
    assert_eq!(
        entries_to_db(&[entry(0x0302, -2, 0x0605)]),
        [0x02, 0x03, 0xFE, 0xFF, 0x05, 0x06]
    );
}

/// A row of another length, unsorted or repeated columns, a column past the chunk column, a
/// height outside the world: `Corrupt`. A full row (every column) is read.
#[test]
fn a_damaged_row_is_corrupt() {
    let corrupt = |bytes: &[u8]| {
        matches!(
            entries_from_db(column(1, 1), bytes),
            Err(DbError::Corrupt {
                table: "column_surface",
                ..
            })
        )
    };
    let full: Vec<SurfaceEntry> = (0..SURFACE_COLUMNS).map(|i| entry(i, 0, 1)).collect();
    let full_bytes = entries_to_db(&full);
    assert_eq!(full_bytes.len(), MAX_SURFACE_BYTES);
    assert_eq!(entries_from_db(column(1, 1), &full_bytes).unwrap(), full);
    let mut past = full_bytes.clone();
    past.extend(entries_to_db(&[entry(0, 0, 1)]));
    for bytes in [
        Vec::new(),
        vec![0; 5],
        vec![0; 7],
        past,
        entries_to_db(&[entry(5, 0, 1), entry(4, 0, 1)]),
        entries_to_db(&[entry(5, 0, 1), entry(5, 1, 1)]),
        entries_to_db(&[entry(SURFACE_COLUMNS, 0, 1)]),
        entries_to_db(&[entry(0, i16::try_from(WORLD_MAX_Y).unwrap(), 1)]),
        entries_to_db(&[entry(0, i16::try_from(WORLD_MIN_Y - 1).unwrap(), 1)]),
    ] {
        assert!(corrupt(&bytes), "{bytes:?}");
    }
    // The world's lowest and highest blocks, and an emptied column (air), are tops.
    let edges = [
        entry(0, i16::try_from(WORLD_MIN_Y).unwrap(), 0),
        entry(1023, i16::try_from(WORLD_MAX_Y - 1).unwrap(), 9),
    ];
    assert_eq!(
        entries_from_db(column(1, 1), &entries_to_db(&edges)).unwrap(),
        edges
    );
}

/// A tick sets rows, replaces them, and deletes one with no entries (deleting a row that is
/// not there is no error).
#[test]
fn a_tick_sets_replaces_and_deletes_surface_rows() {
    let temp = TempDir::new("surface_rows");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            batch(vec![
                write(0, 0, vec![entry(1, 10, 2)]),
                write(-4, 9, vec![entry(0, -3, 3), entry(31, 64, 4)]),
            ]),
        )
        .await;
        commit(&db, batch(vec![write(0, 0, vec![entry(2, 11, 5)])])).await;
        commit(
            &db,
            batch(vec![write(-4, 9, Vec::new()), write(7, 7, Vec::new())]),
        )
        .await;
        assert_eq!(
            rows(&db).await,
            vec![(column(0, 0).get(), entries_to_db(&[entry(2, 11, 5)]))]
        );
        db.close().await.unwrap();
    });
}

/// Two writes of one chunk column, or entries the table cannot hold, are refused before
/// anything of the tick is written (and halt the journal, like any failed tick).
#[test]
fn a_tick_with_an_invalid_surface_write_is_refused_and_writes_nothing() {
    let temp = TempDir::new("surface_refused");
    let invalid = [
        vec![write(2, 2, vec![entry(1, 0, 1)]), write(2, 2, Vec::new())],
        vec![write(2, 2, vec![entry(3, 0, 1), entry(2, 0, 1)])],
        vec![write(2, 2, vec![entry(3, 0, 1), entry(3, 0, 1)])],
        vec![write(2, 2, vec![entry(SURFACE_COLUMNS, 0, 1)])],
        vec![write(
            2,
            2,
            vec![entry(0, i16::try_from(WORLD_MAX_Y).unwrap(), 1)],
        )],
    ];
    for surface in invalid {
        block_on(async {
            let db = open(&temp).await;
            let mut tick = batch(surface);
            tick.surface.push(write(5, 5, vec![entry(0, 0, 1)]));
            let refused = try_commit(&db, tick).await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{refused:?}"
            );
            assert_eq!(rows(&db).await, Vec::new());
            db.close().await.unwrap();
        });
    }
}

/// A tick that fails after its surface rows are written (a save of a player the database does
/// not hold) leaves none of them, and halts the journal.
#[test]
fn a_failing_tick_leaves_no_surface_row() {
    let temp = TempDir::new("surface_atomic");
    block_on(async {
        let db = open(&temp).await;
        commit(&db, batch(vec![write(1, 1, vec![entry(0, 5, 1)])])).await;
        let mut tick = batch(vec![
            write(1, 1, Vec::new()),
            write(2, 2, vec![entry(4, 6, 2)]),
        ]);
        tick.player_saves.push(PlayerSave {
            player: PlayerId::FIRST,
            session: PlayerSession::FIRST,
            snapshot: PlayerSnapshot {
                realm: RealmId::MAIN,
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
        });
        let failed = try_commit(&db, tick).await;
        assert!(
            matches!(failed, Err(DbError::StaleSession { .. })),
            "{failed:?}"
        );
        assert_eq!(
            rows(&db).await,
            vec![(column(1, 1).get(), entries_to_db(&[entry(0, 5, 1)]))]
        );
        let after = try_commit(&db, batch(vec![write(3, 3, vec![entry(0, 0, 1)])])).await;
        assert!(matches!(after, Err(DbError::JournalHalted)), "{after:?}");
        db.close().await.unwrap();
    });
}

/// The schema refuses an empty row, a partial entry, a row past 1024 entries, a negative key
/// and `NULL`.
#[test]
fn the_schema_checks_the_surface_rows() {
    let temp = TempDir::new("surface_schema");
    block_on(async {
        let db = open(&temp).await;
        let insert = "INSERT INTO column_surface (key, surface) VALUES (?1, ?2)";
        for (key, len) in [(1, ENTRY_BYTES), (2, MAX_SURFACE_BYTES)] {
            assert!(
                execute(
                    &db,
                    insert,
                    vec![Value::Int(key), Value::Blob(vec![0; len])]
                )
                .await
                .is_ok()
            );
        }
        for values in [
            vec![Value::Int(3), Value::Blob(Vec::new())],
            vec![Value::Int(4), Value::Blob(vec![0; ENTRY_BYTES - 1])],
            vec![Value::Int(5), Value::Blob(vec![0; ENTRY_BYTES + 1])],
            vec![
                Value::Int(6),
                Value::Blob(vec![0; MAX_SURFACE_BYTES + ENTRY_BYTES]),
            ],
            vec![Value::Int(-1), Value::Blob(vec![0; ENTRY_BYTES])],
            vec![Value::Int(7), Value::Null],
        ] {
            assert!(execute(&db, insert, values).await.is_err());
        }
        db.close().await.unwrap();
    });
}

/// Through the writer thread and the readers: a rectangle answers exactly its stored columns,
/// in key order, negative coordinates included; a rectangle past the bound or empty is
/// refused; one outside the world answers nothing; a damaged row is `Corrupt`.
#[test]
fn a_surface_load_answers_the_stored_columns_of_its_rectangle() {
    let temp = TempDir::new("surface_load");
    let world = open_world(&temp, DbSettings::default());
    let mut client = world.client;
    let stored = [
        ((-2, -2), vec![entry(0, -40, 1)]),
        ((-2, 1), vec![entry(5, 3, 2), entry(900, 4, 3)]),
        ((-1, -1), vec![entry(1023, 511, 4)]),
        ((0, 0), vec![entry(7, 0, 0)]),
        ((1, -3), vec![entry(2, 2, 5)]),
        ((3, 0), vec![entry(3, 3, 6)]),
        ((0, 2), vec![entry(4, 4, 7)]),
    ];
    let committed = client.call_blocking(Request::CommitTick(batch(
        stored
            .iter()
            .map(|((x, z), entries)| write(*x, *z, entries.clone()))
            .collect(),
    )));
    assert!(committed.is_ok(), "{committed:?}");
    let expected = |keep: &dyn Fn(i32, i32) -> bool| {
        let mut rows: Vec<(ColumnKey, Vec<SurfaceEntry>)> = stored
            .iter()
            .filter(|((x, z), _)| keep(*x, *z))
            .map(|((x, z), entries)| (column(*x, *z), entries.clone()))
            .collect();
        rows.sort_by_key(|(key, _)| *key);
        rows
    };
    // x in -2..=1, z in -2..=1: not (1, -3), (3, 0) nor (0, 2).
    let inside = |x: i32, z: i32| (-2..=1).contains(&x) && (-2..=1).contains(&z);
    let answer = load_surface(&world.loads, (-2, -2), (1, 1)).unwrap();
    assert_eq!(answer, expected(&inside));
    assert_eq!(answer.len(), 4);
    // In key order: x, then z.
    assert!(answer.windows(2).all(|pair| pair[0].0 < pair[1].0));
    // One column; a column without a row; the widest rectangle.
    assert_eq!(
        load_surface(&world.loads, (0, 0), (0, 0)).unwrap(),
        expected(&|x: i32, z: i32| (x, z) == (0, 0))
    );
    assert_eq!(
        load_surface(&world.loads, (9, 9), (9, 9)).unwrap(),
        Vec::new()
    );
    assert_eq!(
        load_surface(&world.loads, (-8, -8), (7, 7)).unwrap(),
        expected(&|_: i32, _: i32| true)
    );
    // Past the bound along either axis, or empty: refused, nothing read.
    for (min, max) in [
        ((-8, -8), (8, 7)),
        ((-8, -8), (7, 8)),
        ((1, 0), (0, 0)),
        ((0, 1), (0, 0)),
        ((i32::MIN, 0), (i32::MAX, 0)),
    ] {
        let refused = load_surface(&world.loads, min, max);
        assert!(
            matches!(refused, Err(DbError::InvalidRead(_))),
            "{min:?}..={max:?}: {refused:?}"
        );
    }
    // Outside the world, or across its edge: what is inside.
    assert_eq!(
        load_surface(&world.loads, (5_000, 0), (5_010, 0)).unwrap(),
        Vec::new()
    );
    assert_eq!(
        load_surface(
            &world.loads,
            (i32::MIN, i32::MIN),
            (i32::MIN + 15, i32::MIN + 15)
        )
        .unwrap(),
        Vec::new()
    );
    world.writer.shutdown().unwrap();

    // Rows damaged by hand (their `CHECK`s ignored): refused, never entries.
    block_on(async {
        let db = open(&temp).await;
        execute(&db, "PRAGMA ignore_check_constraints = ON", Vec::new())
            .await
            .unwrap();
        for (key, bytes) in [
            (column(0, 0), vec![1; 7]),
            (
                column(3, 0),
                entries_to_db(&[entry(5, 0, 1), entry(4, 0, 1)]),
            ),
            (column(0, 2), vec![0; MAX_SURFACE_BYTES + ENTRY_BYTES]),
        ] {
            execute(
                &db,
                "UPDATE column_surface SET surface = ?2 WHERE key = ?1",
                vec![Value::Int(key.get()), Value::Blob(bytes)],
            )
            .await
            .unwrap();
        }
        db.close().await.unwrap();
    });
    // `quick_check` would refuse the file at open: off, the load itself must refuse the rows.
    let world = open_world(
        &temp,
        DbSettings {
            quick_check: false,
            ..DbSettings::default()
        },
    );
    for at in [(0, 0), (3, 0), (0, 2)] {
        let damaged = load_surface(&world.loads, at, at);
        assert!(
            matches!(
                damaged,
                Err(DbError::Corrupt {
                    table: "column_surface",
                    ..
                })
            ),
            "{at:?}: {damaged:?}"
        );
    }
    // The other rows still load.
    assert_eq!(
        load_surface(&world.loads, (-2, -2), (-1, 1)).unwrap().len(),
        3
    );
    world.writer.shutdown().unwrap();
}
