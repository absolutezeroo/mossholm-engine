//! Realms made and found again on a real file: once whoever asks, each with the land it was made from, nothing left of one
//! that is refused, and the names their packs gave up.

use super::*;
use crate::test_support::{TempDir, Value, block_on, execute, ints, open, open_world, realm_rows};
use crate::{DbSettings, KeptName, Outcome, RealmRows, Rename, Renaming, Request, TickBatch};

fn asked(name: &str, key: &str, land: &[u8]) -> NewRealm {
    NewRealm {
        name: name.to_owned(),
        key: key.to_owned(),
        // The highest bit too: a column holds it as a negative number.
        seed: u64::MAX - 4,
        land: StoredLand {
            format: 1,
            data: land.into(),
        },
        generator: 3,
        made: 70,
        ends: None,
        members: None,
        belongs_to: None,
        may_make: true,
    }
}

async fn count(db: &Database, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(db.writer())
        .await
        .unwrap()
}

const REALMS: &str = "SELECT count(*) FROM realm";
const LANDS: &str = "SELECT count(*) FROM realm_land";

/// Of what is asked the second time, the name and the key alone count: the pack may have changed all the rest.
#[test]
fn a_realm_is_made_once_and_stays_as_it_was_made() {
    let temp = TempDir::new("realm-once");
    block_on(async {
        let db = open(&temp).await;
        let first = asked("ns:deep", "", b"the first land");
        let (made, new) = db.open_realm(first.clone()).await.unwrap();
        assert!(new && !made.id.is_main());
        let kept = StoredRealm {
            id: made.id,
            name: first.name,
            key: first.key,
            seed: first.seed,
            land: first.land,
            generator: first.generator,
            made: first.made,
            ends: None,
            members: Vec::new(),
        };
        assert_eq!(made, kept);
        db.close().await.unwrap();

        let db = open(&temp).await;
        let changed = NewRealm {
            seed: 1,
            generator: 9,
            made: 900,
            ..asked("ns:deep", "", b"another land")
        };
        assert_eq!(db.open_realm(changed).await.unwrap(), (kept, false));
        // Nor is the land that was only asked for kept.
        assert_eq!((count(&db, REALMS).await, count(&db, LANDS).await), (1, 1));
        assert_eq!(realm_rows(&db, made.id).await, RealmRows::default());
        db.close().await.unwrap();
    });
}

#[test]
fn realms_of_one_land_share_it() {
    let temp = TempDir::new("realm-land");
    block_on(async {
        let db = open(&temp).await;
        let mut numbers = Vec::new();
        for (name, key) in [("ns:deep", ""), ("ns:deep", "player/1"), ("ns:high", "")] {
            let (realm, made) = db.open_realm(asked(name, key, b"a land")).await.unwrap();
            assert!(made, "{name} {key}");
            assert_eq!(&*realm.land.data, b"a land");
            numbers.push(realm.id);
        }
        numbers.dedup();
        assert_eq!(numbers.len(), 3);
        assert_eq!(count(&db, LANDS).await, 1);
        // The same bytes mean something else in another format.
        let mut other = asked("ns:low", "", b"a land");
        other.land.format = 2;
        let (realm, _) = db.open_realm(other).await.unwrap();
        assert_eq!((realm.land.format, count(&db, LANDS).await), (2, 2));
        db.close().await.unwrap();
    });
}

/// One whose rows are being deleted is no realm to enter: the next of its name has another number, and its land is there
/// still for both.
#[test]
fn a_realm_that_ends_is_not_opened_again() {
    let temp = TempDir::new("realm-ending");
    block_on(async {
        let db = open(&temp).await;
        let deep = || asked("ns:deep", "", b"a land");
        let (first, _) = db.open_realm(deep()).await.unwrap();
        execute(&db, "UPDATE realm SET state = 1", Vec::new())
            .await
            .unwrap();
        let (second, made) = db.open_realm(deep()).await.unwrap();
        assert!(made && second.id > first.id);
        assert_eq!((count(&db, REALMS).await, count(&db, LANDS).await), (2, 1));
        db.close().await.unwrap();
    });
}

/// The player a realm is made for is alone to enter it from the first moment, and who finds it changes nothing of whom it lets in.
#[test]
fn a_realm_made_for_a_player_is_theirs_alone() {
    let temp = TempDir::new("realm-owned");
    block_on(async {
        let db = open(&temp).await;
        execute(
            &db,
            "INSERT INTO player (id, created_ms) VALUES (1, 0), (2, 0)",
            vec![],
        )
        .await
        .unwrap();
        let player = |number| PlayerId::new(number).unwrap();
        let opens = |by: u32, members: Option<Vec<PlayerId>>| {
            let asked = NewRealm {
                members,
                belongs_to: Some(player(by)),
                ..asked("ns:trial", "player/1", b"a land")
            };
            async { db.open_realm(asked).await.unwrap().0.members }
        };
        assert_eq!(opens(1, None).await, [player(1)]);
        // Its owner let another in since: the block that leads there does not put that one out.
        let both = vec![player(1), player(2)];
        assert_eq!(opens(1, Some(both.clone())).await, both);
        assert_eq!(opens(1, None).await, both);
        assert_eq!(opens(2, None).await, both);
        db.close().await.unwrap();
    });
}

/// What the schema refuses leaves no land behind it, and the next one is made.
#[test]
fn a_realm_that_cannot_be_made_leaves_nothing() {
    let temp = TempDir::new("realm-refused");
    block_on(async {
        let db = open(&temp).await;
        let long = "k".repeat(65);
        let late = NewRealm {
            land: StoredLand {
                format: 0,
                data: b"a land".as_slice().into(),
            },
            ..asked("ns:deep", "", b"")
        };
        for (refused, why) in [
            (asked("Deep", "", b"a land"), "a name of no pack"),
            (asked("ns:deep", &long, b"a land"), "a key too long"),
            (asked("ns:deep", "", b""), "a land of nothing"),
            (late, "a land in no format"),
        ] {
            let error = db.open_realm(refused).await.unwrap_err();
            assert!(matches!(error, DbError::Sql(_)), "{why}: {error}");
        }
        assert_eq!((count(&db, REALMS).await, count(&db, LANDS).await), (0, 0));
        let deep = asked("ns:deep", "", b"a land");
        assert!(db.open_realm(deep).await.unwrap().1);
        db.close().await.unwrap();
    });
}

/// Built on, a realm whose ground became another's would be lost: it stays shut, and its rows as they are.
#[test]
fn a_realm_whose_land_is_damaged_is_not_opened() {
    let temp = TempDir::new("realm-damaged");
    block_on(async {
        let db = open(&temp).await;
        let deep = || asked("ns:deep", "", b"a land");
        db.open_realm(deep()).await.unwrap();
        let damage = "UPDATE realm_land SET data = ?1";
        execute(&db, damage, vec![Value::Blob(b"a lane".to_vec())])
            .await
            .unwrap();
        let error = db.open_realm(deep()).await.unwrap_err();
        assert!(matches!(error, DbError::Corrupt { .. }), "{error}");
        assert_eq!((count(&db, REALMS).await, count(&db, LANDS).await), (1, 1));
        db.close().await.unwrap();
    });
}

/// Once a tick is lost nothing more is kept: no realm is made that the players would build in for nothing.
#[test]
fn no_realm_opens_once_the_saves_are_halted() {
    let temp = TempDir::new("realm-halted");
    block_on(async {
        let db = open(&temp).await;
        let deep = || asked("ns:deep", "", b"a land");
        db.open_realm(deep()).await.unwrap();
        db.journal_halted.store(true, Ordering::Relaxed);
        let error = db.open_realm(deep()).await.unwrap_err();
        assert!(matches!(error, DbError::JournalHalted), "{error}");
        db.close().await.unwrap();
    });
}

/// Through the writer, as the tick asks: two requests for one realm are answered with one, the first alone having made it,
/// and what is queued after them is served.
#[test]
fn two_who_ask_at_once_are_given_one_realm() {
    let temp = TempDir::new("realm-twice");
    let mut world = open_world(&temp, DbSettings::default());
    let ask = || Request::OpenRealm(asked("ns:deep", "", b"a land"));
    let tick = Request::CommitTick(TickBatch::default());
    for request in [ask(), ask(), tick] {
        world.client.try_send(request).unwrap();
    }
    let mut opened = Vec::new();
    for _ in 0..2 {
        match crate::test_support::next_reply(&mut world.client).result {
            Ok(Outcome::RealmOpened { realm, made }) => opened.push((realm, made)),
            other => panic!("{other:?}"),
        }
    }
    let tick = crate::test_support::next_reply(&mut world.client).result;
    assert!(matches!(tick, Ok(Outcome::TickCommitted(_))), "{tick:?}");
    assert_eq!(opened[0].0, opened[1].0);
    assert_eq!((opened[0].1, opened[1].1), (true, false));
    // Committed before the answer: the readers see it.
    let rows = world.loads.load_realm_blocking(opened[0].0.id).unwrap();
    assert_eq!(rows, RealmRows::default());
    drop(world.client);
    world.writer.shutdown().unwrap();
}

/// A name its pack gave up is today's, but where a realm has that one already: two cannot, and none is lost.
#[test]
fn a_realm_is_found_under_the_name_its_pack_gives_it_today() {
    let temp = TempDir::new("realm-renamed");
    block_on(async {
        let db = open(&temp).await;
        let mut made = Vec::new();
        for (name, key) in [("m:old", ""), ("m:old", "a"), ("m:new", "a")] {
            let realm = db.open_realm(asked(name, key, b"a land")).await.unwrap().0;
            made.push(realm.id);
        }
        let renaming = Renaming {
            names: vec![Rename {
                kind: KeptName::Realm,
                from: "m:old".to_owned(),
                to: "m:new".to_owned(),
            }],
            carried: Vec::new(),
        };
        assert_eq!(db.rename(&renaming).await.unwrap(), 1);
        for (name, key, number) in [
            ("m:new", "", made[0]),
            ("m:old", "a", made[1]),
            ("m:new", "a", made[2]),
        ] {
            let (realm, new) = db.open_realm(asked(name, key, b"a land")).await.unwrap();
            assert_eq!((realm.id, new), (number, false), "{name} {key}");
        }
        // One that ends gives its name to none, and keeps none from it.
        let ends = "UPDATE realm SET state = 1 WHERE id = ?1";
        execute(&db, ends, ints(&[made[2].get().into()]))
            .await
            .unwrap();
        assert_eq!(db.rename(&renaming).await.unwrap(), 1);
        let taken = db.open_realm(asked("m:new", "a", b"a land")).await.unwrap();
        assert_eq!((taken.0.id, taken.1), (made[1], false));
        db.close().await.unwrap();
    });
}
