//! What mods keep, on a real file: written with a tick, read whole, and refused.

use std::num::NonZeroU16;

use game_protocol::{ItemId, PlayerId};

use crate::database::Database;
use crate::test_support::{TempDir, block_on, commit, execute, open, try_commit};
use crate::{
    DbError, ItemOp, ItemOwner, ItemSlot, MAX_MOD_KEY_LEN, MAX_MOD_PACK_LEN, MAX_MOD_VALUE_LEN,
    ModEntry, ModSpace, ModWrite, Outcome, Request, TickBatch,
};

fn set(pack: &str, key: &str, value: &[u8]) -> ModWrite {
    ModWrite {
        pack: pack.to_owned(),
        space: ModSpace::Storage,
        key: key.to_owned(),
        value: Some(value.to_vec()),
    }
}

fn forget(pack: &str, key: &str) -> ModWrite {
    ModWrite {
        value: None,
        ..set(pack, key, &[])
    }
}

fn entry(pack: &str, key: &str, value: &[u8]) -> ModEntry {
    ModEntry {
        pack: pack.to_owned(),
        space: ModSpace::Storage,
        key: key.to_owned(),
        value: value.to_vec(),
    }
}

fn of(mod_data: Vec<ModWrite>) -> TickBatch {
    TickBatch {
        mod_data,
        ..Default::default()
    }
}

async fn kept(db: &Database) -> Result<Vec<ModEntry>, DbError> {
    match db.handle(Request::ModData).await? {
        Outcome::ModData(entries) => Ok(entries),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_tick_sets_changes_and_forgets_values() {
    block_on(async {
        let temp = TempDir::new("mod_data");
        let db = open(&temp).await;
        assert_eq!(kept(&db).await.unwrap(), []);
        let first = vec![
            set("zz", "a", b"1"),
            set("ns", "b\0é", b""),
            set("ns", "a", b"2"),
            // Set and forgotten within one tick: nothing was ever there.
            forget("ns", "gone"),
        ];
        commit(&db, of(first)).await;
        assert_eq!(
            kept(&db).await.unwrap(),
            [
                entry("ns", "a", b"2"),
                entry("ns", "b\0é", b""),
                entry("zz", "a", b"1"),
            ]
        );
        commit(&db, of(vec![set("ns", "a", b"3"), forget("zz", "a")])).await;
        assert_eq!(
            kept(&db).await.unwrap(),
            [entry("ns", "a", b"3"), entry("ns", "b\0é", b"")]
        );
        let longest = vec![set(
            &"p".repeat(MAX_MOD_PACK_LEN),
            &"k".repeat(MAX_MOD_KEY_LEN),
            &vec![7; MAX_MOD_VALUE_LEN],
        )];
        commit(&db, of(longest)).await;
        assert_eq!(kept(&db).await.unwrap().len(), 3);
    });
}

#[test]
fn a_write_no_server_means_refuses_the_tick() {
    let long_value = set("ns", "a", &vec![0; MAX_MOD_VALUE_LEN + 1]);
    for refused in [
        vec![set("", "a", b"")],
        vec![set(&"p".repeat(MAX_MOD_PACK_LEN + 1), "a", b"")],
        vec![set("ns", "", b"")],
        vec![set("ns", &"k".repeat(MAX_MOD_KEY_LEN + 1), b"")],
        vec![long_value],
        vec![set("ns", "a", b"1"), forget("ns", "a")],
    ] {
        block_on(async {
            let temp = TempDir::new("mod_data_refused");
            let db = open(&temp).await;
            let mut batch = of(refused.clone());
            batch.mod_data.insert(0, set("ns", "first", b"1"));
            let answer = try_commit(&db, batch).await;
            assert!(
                matches!(answer, Err(DbError::InvalidBatch(_))),
                "{answer:?}"
            );
            assert_eq!(kept(&db).await.unwrap(), []);
        });
    }
}

/// What a mod noted of an event and what the event did to items are one: neither without the
/// other.
#[test]
fn a_tick_that_fails_leaves_no_value() {
    block_on(async {
        let temp = TempDir::new("mod_data_atomic");
        let db = open(&temp).await;
        let nowhere = ItemOp::Destroy {
            from: crate::Stack {
                item: ItemId::new(9).unwrap(),
                at: ItemSlot {
                    owner: ItemOwner::Player(PlayerId::new(1).unwrap()),
                    slot: 0,
                },
                quantity: NonZeroU16::MIN,
            },
            count: NonZeroU16::MIN,
        };
        let batch = TickBatch {
            items: vec![nowhere],
            ..of(vec![set("ns", "given", b"1")])
        };
        assert!(try_commit(&db, batch).await.is_err());
        assert_eq!(kept(&db).await.unwrap(), []);
    });
}

#[test]
fn a_row_past_its_bounds_is_corrupt() {
    block_on(async {
        let temp = TempDir::new("mod_data_corrupt");
        let db = open(&temp).await;
        execute(&db, "PRAGMA ignore_check_constraints = 1", Vec::new())
            .await
            .unwrap();
        execute(
            &db,
            "INSERT INTO mod_data (pack, space, key, value) VALUES ('ns', 0, 'a', zeroblob(70000))",
            Vec::new(),
        )
        .await
        .unwrap();
        let answer = kept(&db).await;
        assert!(matches!(answer, Err(DbError::Corrupt { .. })), "{answer:?}");
    });
}

#[test]
fn a_timer_and_a_value_of_the_same_key_are_two_rows() {
    block_on(async {
        let temp = TempDir::new("mod_data_spaces");
        let db = open(&temp).await;
        let timer = |value: Option<&[u8]>| ModWrite {
            space: ModSpace::Timers,
            value: value.map(<[u8]>::to_vec),
            ..set("ns", "a", b"")
        };
        commit(&db, of(vec![set("ns", "a", b"1"), timer(Some(b"2"))])).await;
        assert_eq!(
            kept(&db).await.unwrap(),
            [
                entry("ns", "a", b"1"),
                ModEntry {
                    space: ModSpace::Timers,
                    ..entry("ns", "a", b"2")
                },
            ]
        );
        commit(&db, of(vec![timer(None)])).await;
        assert_eq!(kept(&db).await.unwrap(), [entry("ns", "a", b"1")]);
    });
}
