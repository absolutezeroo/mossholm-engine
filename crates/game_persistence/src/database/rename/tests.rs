//! Names written otherwise on a real file: every column that holds one, two rows that cannot both stay, what stacks
//! carry, a failure half-way, a halted journal.

use super::*;
use crate::test_support::{TempDir, Value, block_on, execute, open};
use crate::{Outcome, Request};

fn rename(kind: KeptName, from: &str, to: &str) -> Rename {
    Rename {
        kind,
        from: from.to_owned(),
        to: to.to_owned(),
    }
}

fn names(names: Vec<Rename>) -> Renaming {
    Renaming {
        names,
        carried: Vec::new(),
    }
}

/// Runs each of `all`, which hold no value of a test's own.
async fn rows(db: &Database, all: &[&'static str]) {
    for sql in all {
        execute(db, sql, Vec::new()).await.unwrap();
    }
}

async fn texts(db: &Database, sql: &'static str) -> Vec<String> {
    sqlx::query_scalar(sql)
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// Two players, and a row under `m:old` in every table that names what packs bring.
async fn a_world(db: &Database) {
    rows(
        db,
        &[
            "INSERT INTO player (id, created_ms) VALUES (1, 0), (2, 0)",
            "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot, wear, data) VALUES \
             (1, 'm:old', 3, 0, 1, 0, 7, X'0A'), (2, 'm:other', 1, 0, 1, 1, 0, NULL), \
             (3, 'm:old', 1, 2, 2, 0, 0, NULL)",
            "INSERT INTO item_events (at_ms, op, item_id, delta, quantity, owner_kind, owner_id, slot, type_name) \
             VALUES (0, 0, 1, 3, 3, 0, 1, 0, 'm:old')",
            "INSERT INTO owed (chunk, place, local, type_name, quantity) \
             VALUES (5, 0, 0, 'm:old', 2), (5, 1, 0, NULL, 0)",
            "INSERT INTO block_fluid (chunk, local, fluid, amount) VALUES (5, 0, 'm:old', 500)",
            "INSERT INTO player_cooldown (player, name, left_ticks, lasts_ticks) VALUES (1, 'm:old', 2, 3)",
            "INSERT INTO creature (creature_id, chunk, kind, x, y, z, yaw, born, saved) \
             VALUES (1, 5, 'm:old', 0, 0, 0, 0, 0, 0)",
            "INSERT INTO creature_gauge (creature, gauge, value) VALUES (1, 'm:old', 7000)",
            "INSERT INTO creature_status (creature, status, times) VALUES (1, 'm:old', 1)",
            "INSERT INTO creature_land (spawn, piece) VALUES ('m:old', 5)",
            "INSERT INTO creature_lack (spawn, region, lack, gone, since) VALUES ('m:old', 5, 10, 1, 0)",
            "INSERT INTO player_gauge (player, gauge, value) VALUES (1, 'm:old', 12000)",
            "INSERT INTO player_status (player, status, times) VALUES (1, 'm:old', 2)",
            "INSERT INTO player_mode (player, mode, holds) VALUES (1, 'm:old', 'm:old'), (2, NULL, '')",
            "INSERT INTO player_inventory (player, number, name) VALUES (2, 1, 'm:old')",
            "INSERT INTO world_meta (key, value) VALUES ('danger', 'm:old'), ('content_hash', 'm:old')",
            "INSERT INTO realm_land (id, hash, format, data) VALUES (1, zeroblob(32), 1, X'00')",
            "INSERT INTO realm (name, key, seed, land, generator, state, made) VALUES ('m:old', '', 0, 1, 3, 0, 0)",
            "INSERT INTO realm_meta (realm, key, value) VALUES (1, 'danger', 'm:old')",
            "INSERT INTO realm_share (realm, type_name, player, brought) VALUES (1, 'm:old', 1, 3)",
            "INSERT INTO waiting (item_id, realm, until, given) VALUES (2, 'm:old', 9, 0)",
        ],
    )
    .await;
}

/// Every name there is, each with where it is.
const ALL_NAMES: &str = "\
    SELECT 'item ' || type_name FROM item UNION ALL SELECT 'owed ' || type_name FROM owed WHERE type_name IS NOT NULL \
    UNION ALL SELECT 'fluid ' || fluid FROM block_fluid UNION ALL SELECT 'cooldown ' || name FROM player_cooldown UNION ALL SELECT 'creature ' || kind FROM creature \
    UNION ALL SELECT 'creature status ' || status FROM creature_status UNION ALL SELECT 'land ' || spawn FROM creature_land \
    UNION ALL SELECT 'lack ' || spawn FROM creature_lack UNION ALL SELECT 'gauge ' || gauge FROM player_gauge \
    UNION ALL SELECT 'creature gauge ' || gauge FROM creature_gauge \
    UNION ALL SELECT 'status ' || status FROM player_status \
    UNION ALL SELECT 'mode ' || mode FROM player_mode WHERE mode IS NOT NULL \
    UNION ALL SELECT 'holds ' || holds FROM player_mode UNION ALL SELECT 'aside ' || name FROM player_inventory \
    UNION ALL SELECT 'share ' || type_name FROM realm_share UNION ALL SELECT 'left in ' || realm FROM waiting \
    UNION ALL SELECT 'realm ' || name FROM realm UNION ALL SELECT 'its ' || key || ' ' || value FROM realm_meta \
    UNION ALL SELECT key || ' ' || value FROM world_meta WHERE key IN ('danger', 'content_hash')";

const KINDS: [KeptName; 11] = [
    KeptName::Fluid,
    KeptName::Item,
    KeptName::Creature,
    KeptName::Spawn,
    KeptName::Gauge,
    KeptName::CreatureGauge,
    KeptName::Status,
    KeptName::Mode,
    KeptName::Inventory,
    KeptName::Danger,
    KeptName::Realm,
];

#[test]
fn a_name_is_written_as_it_is_today_wherever_it_is() {
    let temp = TempDir::new("rename-all");
    block_on(async {
        let db = open(&temp).await;
        a_world(&db).await;
        let before = texts(&db, ALL_NAMES).await;
        let asked = names(KINDS.map(|kind| rename(kind, "m:old", "m:new")).into());
        let Outcome::Renamed(changed) = db.handle(Request::Rename(asked.clone())).await.unwrap()
        else {
            panic!("another answer");
        };
        // Two stacks, one row of each of the seventeen other places, and a share, which is written and taken out.
        assert_eq!(changed, 21);
        // What is no name of a pack is left as it is, as is the history.
        let expected = before.iter().map(|name| match name.as_str() {
            "content_hash m:old" => name.clone(),
            name => name.replace("m:old", "m:new"),
        });
        assert_eq!(texts(&db, ALL_NAMES).await, expected.collect::<Vec<_>>());
        let told = texts(&db, "SELECT type_name FROM item_events").await;
        assert_eq!(told, ["m:old"]);
        // The stack is the same one otherwise.
        let stack: (i64, i64, i64, Vec<u8>) =
            sqlx::query_as("SELECT quantity, slot, wear, data FROM item WHERE item_id = 1")
                .fetch_one(db.writer())
                .await
                .unwrap();
        assert_eq!(stack, (3, 0, 7, vec![0x0A]));
        // As at each opening from then on.
        assert_eq!(db.rename(&asked).await.unwrap(), 0);
    });
}

/// A kind's names are its own: two kinds may have had the same one.
#[test]
fn a_name_is_followed_for_its_kind_alone() {
    let temp = TempDir::new("rename-kind");
    block_on(async {
        let db = open(&temp).await;
        a_world(&db).await;
        let only = names(vec![
            rename(KeptName::Gauge, "m:old", "m:new"),
            rename(KeptName::Item, "m:gone", "m:new"),
        ]);
        assert_eq!(db.rename(&only).await.unwrap(), 1);
        let all = texts(&db, ALL_NAMES).await;
        let renamed: Vec<&String> = all.iter().filter(|name| name.ends_with("m:new")).collect();
        assert_eq!(renamed, ["gauge m:new"]);
    });
}

/// A world that a build without the former names wrote has both: what is under today's name was written last. No stack
/// is lost: a set of slots that cannot take the name keeps the one it has.
#[test]
fn what_is_known_under_both_names_stays_once() {
    let temp = TempDir::new("rename-both");
    block_on(async {
        let db = open(&temp).await;
        a_world(&db).await;
        rows(
            &db,
            &[
                "INSERT INTO player_gauge (player, gauge, value) VALUES (1, 'm:new', 5000), (2, 'm:old', 9000)",
                "INSERT INTO player_status (player, status, times) VALUES (1, 'm:new', 1)",
                "INSERT INTO player_cooldown (player, name, left_ticks, lasts_ticks) VALUES (1, 'm:new', 1, 1)",
                "INSERT INTO creature_gauge (creature, gauge, value) VALUES (1, 'm:new', 3000)",
                "INSERT INTO creature_status (creature, status, times) VALUES (1, 'm:new', 4)",
                "INSERT INTO creature_land (spawn, piece) VALUES ('m:new', 5), ('m:old', 6)",
                "INSERT INTO creature_lack (spawn, region, lack, gone, since) VALUES ('m:new', 5, 20, 2, 0)",
                "INSERT INTO player_inventory (player, number, name) VALUES (1, 1, 'm:new'), (2, 2, 'm:new')",
                "INSERT INTO realm_share (realm, type_name, player, brought) VALUES (1, 'm:new', 1, 4)",
            ],
        )
        .await;
        db.rename(&names(
            KINDS.map(|kind| rename(kind, "m:old", "m:new")).into(),
        ))
        .await
        .unwrap();
        let gauges: Vec<(i64, String, i64)> =
            sqlx::query_as("SELECT player, gauge, value FROM player_gauge ORDER BY player")
                .fetch_all(db.writer())
                .await
                .unwrap();
        let new = "m:new".to_owned();
        assert_eq!(gauges, [(1, new.clone(), 5000), (2, new.clone(), 9000)]);
        for (sql, expected) in [
            ("SELECT times FROM player_status", vec![1]),
            ("SELECT value FROM creature_gauge", vec![3000]),
            ("SELECT times FROM creature_status", vec![4]),
            ("SELECT left_ticks FROM player_cooldown", vec![1]),
            ("SELECT piece FROM creature_land ORDER BY piece", vec![5, 6]),
            ("SELECT lack FROM creature_lack", vec![20]),
            // What is owed is not lost with a name.
            ("SELECT brought FROM realm_share", vec![7]),
        ] {
            let found: Vec<i64> = sqlx::query_scalar(sql)
                .fetch_all(db.writer())
                .await
                .unwrap();
            assert_eq!(found, expected, "{sql}");
        }
        let sets: Vec<(i64, i64, String)> = sqlx::query_as(
            "SELECT player, 0, holds FROM player_mode UNION ALL \
             SELECT player, number, name FROM player_inventory ORDER BY 1, 2",
        )
        .fetch_all(db.writer())
        .await
        .unwrap();
        let old = "m:old".to_owned();
        assert_eq!(
            sets,
            [
                (1, 0, old.clone()),
                (1, 1, new.clone()),
                (2, 0, String::new()),
                (2, 1, old),
                (2, 2, new),
            ]
        );
    });
}

#[test]
fn what_stacks_carry_is_found_by_its_bytes_and_written_otherwise() {
    let temp = TempDir::new("rename-carried");
    block_on(async {
        let db = open(&temp).await;
        rows(
            &db,
            &[
                "INSERT INTO player (id, created_ms) VALUES (1, 0)",
                "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot, data) VALUES \
                 (1, 'm:a', 1, 0, 1, 0, X'00036D3A6101'), (2, 'm:a', 1, 0, 1, 1, X'036D3A62'), \
                 (3, 'm:036D3A61', 1, 0, 1, 2, NULL)",
                "INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
                 VALUES (5, 0, 0, 'm:a', 2, X'036D3A61'), (5, 1, 0, 'm:a', 2, X'FF')",
            ],
        )
        .await;
        // A byte of zero does not end what is looked for, nor what is looked at.
        let wanted = b"\x03m:a".to_vec();
        let found = db
            .carrying(&[wanted.clone(), b"m:a".to_vec(), Vec::new()])
            .await
            .unwrap();
        let (stack, owed) = (CarriedBy::Stack(1), CarriedBy::Owed { chunk: 5, place: 0 });
        let carried = |by, data: &[u8]| Carried {
            by,
            data: data.to_vec(),
        };
        assert_eq!(
            found,
            [carried(stack, b"\x00\x03m:a\x01"), carried(owed, &wanted)]
        );
        let written = Renaming {
            names: Vec::new(),
            carried: vec![carried(stack, b"one"), carried(owed, b"two")],
        };
        assert_eq!(db.rename(&written).await.unwrap(), 2);
        let all: Vec<Option<Vec<u8>>> =
            sqlx::query_scalar("SELECT data FROM item UNION ALL SELECT data FROM owed")
                .fetch_all(db.writer())
                .await
                .unwrap();
        let bytes = |data: &[u8]| Some(data.to_vec());
        assert_eq!(
            all,
            [
                bytes(b"one"),
                bytes(b"\x03m:b"),
                None,
                bytes(b"two"),
                bytes(b"\xFF")
            ]
        );
    });
}

/// More stacks than are read at once: none is passed over, nor told twice.
#[test]
fn every_stack_that_carries_it_is_found() {
    let temp = TempDir::new("rename-pages");
    block_on(async {
        let db = open(&temp).await;
        rows(
            &db,
            &[
                "INSERT INTO player (id, created_ms) VALUES (1, 0)",
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2500) \
                 INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot, data) \
                 SELECT i, 'm:a', 1, 2, i, 0, CASE i % 2 WHEN 0 THEN X'036D3A61' ELSE X'036D3A62' END FROM n",
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2500) \
                 INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
                 SELECT i / 100, i % 100, 0, 'm:a', 1, X'036D3A61' FROM n",
            ],
        )
        .await;
        let found = db.carrying(&[b"\x03m:a".to_vec()]).await.unwrap();
        let by: BTreeSet<CarriedBy> = found.iter().map(|one| one.by).collect();
        assert_eq!((found.len(), by.len()), (1_250 + 2_500, 1_250 + 2_500));
    });
}

#[test]
fn a_failure_half_way_writes_no_name() {
    let temp = TempDir::new("rename-fails");
    block_on(async {
        let db = open(&temp).await;
        a_world(&db).await;
        let before = texts(&db, ALL_NAMES).await;
        // No such stack: after all the names.
        let asked = Renaming {
            names: KINDS.map(|kind| rename(kind, "m:old", "m:new")).into(),
            carried: vec![Carried {
                by: CarriedBy::Stack(99),
                data: vec![1],
            }],
        };
        let refused = db.rename(&asked).await;
        assert!(
            matches!(refused, Err(DbError::InvalidBatch(_))),
            "{refused:?}"
        );
        // No item has so long a name.
        let long = names(vec![rename(
            KeptName::Item,
            "m:old",
            &format!("m:{}", "a".repeat(200)),
        )]);
        assert!(matches!(db.rename(&long).await, Err(DbError::Sql(_))));
        assert_eq!(texts(&db, ALL_NAMES).await, before);
    });
}

#[test]
fn names_that_hang_on_their_order_and_a_halted_journal_are_refused() {
    let temp = TempDir::new("rename-refused");
    block_on(async {
        let db = open(&temp).await;
        a_world(&db).await;
        let item = |from: &str, to: &str| rename(KeptName::Item, from, to);
        for asked in [
            vec![item("m:old", "m:new"), item("m:new", "m:newer")],
            vec![item("m:old", "m:new"), item("m:old", "m:other")],
            vec![item("m:old", "m:old")],
            vec![item("", "m:new")],
            vec![item("m:old", "")],
        ] {
            let refused = db.rename(&names(asked.clone())).await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{asked:?}"
            );
        }
        // Two things made one, and one name of two kinds, hang on nothing.
        let both = names(vec![
            item("m:old", "m:new"),
            item("m:other", "m:new"),
            rename(KeptName::Gauge, "m:new", "m:old"),
        ]);
        db.journal_halted.store(true, Ordering::Relaxed);
        assert!(matches!(
            db.rename(&both).await,
            Err(DbError::JournalHalted)
        ));
        db.journal_halted.store(false, Ordering::Relaxed);
        db.rename(&both).await.unwrap();
        let items = texts(&db, "SELECT type_name FROM item").await;
        assert_eq!(items, ["m:new"; 3]);
    });
}

/// What no server writes is no reason to refuse a world here: who reads it says so.
#[test]
fn a_bad_name_in_the_world_is_left_alone() {
    let temp = TempDir::new("rename-bad");
    block_on(async {
        let db = open(&temp).await;
        execute(
            &db,
            "INSERT INTO owed (chunk, place, local, type_name, quantity) VALUES (5, 0, 0, ?1, 1)",
            vec![Value::Text("not a name at all")],
        )
        .await
        .unwrap();
        let asked = names(vec![rename(KeptName::Item, "m:old", "m:new")]);
        assert_eq!(db.rename(&asked).await.unwrap(), 0);
        let all = texts(&db, "SELECT type_name FROM owed").await;
        assert_eq!(all, ["not a name at all"]);
    });
}
