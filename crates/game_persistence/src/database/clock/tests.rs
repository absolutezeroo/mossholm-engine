//! The world's clock on a real file: written with a tick or not at all, never back, and read again
//! as it was.

use super::*;
use crate::test_support::{
    TempDir, block_on, commit, edit, execute, key, open, realm_rows, try_commit,
};
use crate::{Outcome, RealmId, Request};

/// A tick that saves nothing but the clock.
fn at(clock: u64) -> TickBatch {
    TickBatch {
        clock: Some(clock),
        ..Default::default()
    }
}

/// The clock `db` holds.
async fn clock(db: &crate::database::Database) -> u64 {
    match db.handle(Request::GetMeta(MetaKey::WorldClock)).await {
        Ok(Outcome::Meta(stored)) => from_db(stored.as_deref()).unwrap(),
        other => panic!("no answer: {other:?}"),
    }
}

#[test]
fn the_clock_is_written_with_its_tick_and_read_again_after_a_restart() {
    let temp = TempDir::new("clock");
    block_on(async {
        let db = open(&temp).await;
        assert_eq!(clock(&db).await, 0, "a new world has none stored");
        // Text order is not number order: 9 comes before 10, then before 100.
        for ticks in [9, 10, 100, 100] {
            commit(&db, at(ticks)).await;
            assert_eq!(clock(&db).await, ticks);
        }
        // A tick without one leaves it.
        let edits = vec![edit(key(1), 1, 0, 1)];
        commit(
            &db,
            TickBatch {
                edits,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(clock(&db).await, 100);
        db.close().await.unwrap();
        let db = open(&temp).await;
        assert_eq!(clock(&db).await, 100);
        db.close().await.unwrap();
    });
}

/// A clock that would go back is a server that lost it: nothing of its tick is written, nor of the
/// ticks after.
#[test]
fn a_clock_that_would_go_back_halts_the_journal() {
    let temp = TempDir::new("clock-back");
    block_on(async {
        let db = open(&temp).await;
        commit(&db, at(1_000)).await;
        let back = TickBatch {
            edits: vec![edit(key(1), 1, 0, 1)],
            ..at(999)
        };
        let refused = try_commit(&db, back).await;
        assert!(
            matches!(refused, Err(DbError::ClockBack { clock: 999 })),
            "{refused:?}"
        );
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM chunk_edits")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(rows, 0, "the tick is rolled back whole");
        assert_eq!(clock(&db).await, 1_000);
        let after = try_commit(&db, at(1_001)).await;
        assert!(matches!(after, Err(DbError::JournalHalted)), "{after:?}");
        db.close().await.unwrap();
    });
}

#[test]
fn a_clock_past_what_the_database_holds_is_refused_before_anything_is_written() {
    let temp = TempDir::new("clock-end");
    block_on(async {
        let db = open(&temp).await;
        commit(&db, at(MAX_WORLD_CLOCK)).await;
        assert_eq!(clock(&db).await, MAX_WORLD_CLOCK);
        let refused = try_commit(&db, at(MAX_WORLD_CLOCK + 1)).await;
        assert!(
            matches!(refused, Err(DbError::InvalidBatch(_))),
            "{refused:?}"
        );
        db.close().await.unwrap();
    });
}

/// What only another program, or damage, can have written.
#[test]
fn a_clock_this_build_never_writes_is_corrupt_and_never_zero() {
    for text in [
        "",
        " 5",
        "5 ",
        "+5",
        "-5",
        "05",
        "5.0",
        "0x5",
        "noon",
        "9223372036854775808",
        "18446744073709551616",
    ] {
        assert!(
            matches!(
                from_db(Some(text)),
                Err(DbError::Corrupt {
                    table: "world_meta",
                    ..
                })
            ),
            "{text:?}"
        );
    }
    for (text, clock) in [("0", 0), ("5", 5), ("9223372036854775807", MAX_WORLD_CLOCK)] {
        assert_eq!(from_db(Some(text)).unwrap(), clock);
    }
    assert_eq!(from_db(None).unwrap(), 0);
}

#[test]
fn a_database_whose_clock_is_damaged_says_so_through_the_client_and_the_probe() {
    let temp = TempDir::new("clock-damaged");
    block_on(async {
        let db = open(&temp).await;
        let row = "INSERT INTO world_meta (key, value) VALUES ('world_clock', 'noon')";
        execute(&db, row, Vec::new()).await.unwrap();
        db.close().await.unwrap();
    });
    let mut probe = crate::WorldProbe::open(&temp.db()).unwrap().unwrap();
    assert!(matches!(probe.world_clock(), Err(DbError::Corrupt { .. })));
    probe.close().unwrap();
    let mut world = crate::test_support::open_world(&temp, crate::DbSettings::default());
    assert!(matches!(
        world.client.world_clock_blocking(),
        Err(DbError::Corrupt { .. })
    ));
    world.writer.shutdown().unwrap();
}

/// What is counted from the clock is written with it, or not at all.
#[test]
fn what_a_tick_keeps_beside_the_clock_goes_with_it() {
    let day = |text: &str, clock| TickBatch {
        meta: vec![MetaChange {
            key: MetaKey::DayAnchor,
            value: Some(text.to_owned()),
        }],
        ..at(clock)
    };
    let temp = TempDir::new("clock-meta");
    block_on(async {
        let db = open(&temp).await;
        let stored = async |db: &crate::database::Database| match db
            .handle(Request::GetMeta(MetaKey::DayAnchor))
            .await
        {
            Ok(Outcome::Meta(stored)) => stored,
            other => panic!("no answer: {other:?}"),
        };
        assert_eq!(stored(&db).await, None);
        commit(&db, day("one", 10)).await;
        commit(&db, day("two", 20)).await;
        assert_eq!(stored(&db).await.as_deref(), Some("two"));
        // Refused with its tick: nothing of either is written.
        let refused = try_commit(&db, day("back", 5)).await;
        assert!(matches!(refused, Err(DbError::ClockBack { clock: 5 })));
        assert_eq!(stored(&db).await.as_deref(), Some("two"));
        db.close().await.unwrap();
    });
}

#[test]
fn a_tick_writes_only_the_keys_that_are_its_own_and_each_once() {
    let batch = |keys: &[(MetaKey, usize)]| TickBatch {
        meta: (keys.iter())
            .map(|(key, bytes)| MetaChange {
                key: *key,
                value: Some("x".repeat(*bytes)),
            })
            .collect(),
        ..TickBatch::default()
    };
    assert!(check(&batch(&[(MetaKey::DayAnchor, MAX_TICK_META_BYTES)])).is_ok());
    assert!(check(&batch(&[(MetaKey::Weather, 1), (MetaKey::DayAnchor, 1)])).is_ok());
    assert!(
        check(&batch(&[
            (MetaKey::PlayersHarmPlayers, 1),
            (MetaKey::Danger, 1)
        ]))
        .is_ok()
    );
    for refused in [
        &[(MetaKey::DayAnchor, MAX_TICK_META_BYTES + 1)][..],
        &[(MetaKey::DayAnchor, 1), (MetaKey::DayAnchor, 1)],
        &[(MetaKey::WorldClock, 1)],
        &[(MetaKey::ContentHash, 1)],
    ] {
        assert!(matches!(
            check(&batch(refused)),
            Err(DbError::InvalidBatch(_))
        ));
    }
}

/// What a realm has of its own is that realm's alone, and goes with it.
#[test]
fn what_a_realm_has_of_its_own_is_kept_with_it() {
    let change = |realm, key, value: Option<&str>| RealmMetaChange {
        realm: RealmId::new(realm).unwrap(),
        change: MetaChange {
            key,
            value: value.map(str::to_owned),
        },
    };
    let batch = |changes: &[RealmMetaChange]| TickBatch {
        realm_meta: changes.to_vec(),
        ..TickBatch::default()
    };
    let (danger, day) = (MetaKey::Danger, MetaKey::DayAnchor);
    for refused in [
        // The main one's are the world's.
        &[change(0, danger, Some("a:b"))][..],
        &[change(1, MetaKey::WorldClock, Some("5"))],
        &[change(1, danger, Some("a:b")), change(1, danger, None)],
        &[change(1, day, Some(&"x".repeat(MAX_TICK_META_BYTES + 1)))],
    ] {
        let refused = check(&batch(refused));
        assert!(
            matches!(refused, Err(DbError::InvalidBatch(_))),
            "{refused:?}"
        );
    }
    let temp = TempDir::new("realm-meta");
    block_on(async {
        let db = open(&temp).await;
        for sql in [
            "INSERT INTO realm_land (id, hash, format, data) VALUES (1, zeroblob(32), 1, X'0A')",
            "INSERT INTO realm (name, key, seed, land, generator, state, made) \
             VALUES ('ns:deep', '', 0, 1, 0, 0, 0), ('ns:high', '', 0, 1, 0, 0, 0)",
        ] {
            execute(&db, sql, Vec::new()).await.unwrap();
        }
        let first = [
            change(1, danger, Some("a:b")),
            change(1, day, Some("one")),
            change(2, danger, Some("a:c")),
        ];
        commit(&db, batch(&first)).await;
        commit(
            &db,
            batch(&[change(1, danger, Some("a:d")), change(1, day, None)]),
        )
        .await;
        let own = async |realm| realm_rows(&db, RealmId::new(realm).unwrap()).await.meta;
        assert_eq!(own(1).await, [(danger, "a:d".to_owned())]);
        assert_eq!(own(2).await, [(danger, "a:c".to_owned())]);
        assert_eq!(own(0).await, []);
        let main = db.handle(Request::GetMeta(danger)).await;
        assert!(matches!(main, Ok(Outcome::Meta(None))), "{main:?}");
        execute(&db, "DELETE FROM realm WHERE id = 1", Vec::new())
            .await
            .unwrap();
        assert_eq!(own(1).await, []);
        // A realm that is no more: its tick is refused whole.
        let gone = try_commit(&db, batch(&[change(1, danger, Some("a:b"))])).await;
        assert!(gone.is_err(), "{gone:?}");
        db.close().await.unwrap();
    });
}
