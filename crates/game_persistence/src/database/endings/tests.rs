//! Realms that end, on a real file: what players brought there waits for them and nothing else does, whatever they did with it
//! meanwhile; nothing is left of the realm, nor is anything taken from another; and a stop between two steps changes nothing.

use game_voxel::{BlockPos, ChunkPos, SubBlockPos};
use proptest::prelude::*;

use super::super::shares::shared;
use super::*;
use crate::kill_harness::{ChildEnd, child_parameters, park_at, run_and_kill};
use crate::test_support::{TempDir, Value, block_on, commit, execute, ints, open, try_commit};
use crate::{
    DbSettings, IdentityKey, LeftRealms, NewPlayer, NewRealm, PlayerSnapshot, RealmEnds, Request,
    StoredLand, TickBatch,
};

const STONE: &str = "ns:stone";
const ROD: &str = "ns:rod";
const LASTS: u64 = 100;
const HELD_FOR: u64 = 1000;

fn player(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn count(raw: u16) -> NonZeroU16 {
    NonZeroU16::new(raw).unwrap()
}

fn stack(item: u64, owner: ItemOwner, slot: u16, quantity: u16) -> Stack {
    Stack {
        item: game_protocol::ItemId::new(item).unwrap(),
        at: ItemSlot { owner, slot },
        quantity: count(quantity),
    }
}

fn hands(of: u32) -> ItemOwner {
    ItemOwner::Player(player(of))
}

/// A container of `realm`.
fn chest(realm: RealmId) -> ItemOwner {
    ItemOwner::Block(realm, BlockPos::new(3, 20, -4))
}

fn ground(realm: RealmId) -> ItemOwner {
    ItemOwner::Lying(realm, ChunkPos::new(0, 1, 0))
}

fn create(stack: Stack, name: &str) -> ItemOp {
    ItemOp::Create {
        stack,
        name: name.to_owned(),
    }
}

fn moved(from: Stack, owner: ItemOwner, slot: u16) -> ItemOp {
    ItemOp::Move {
        from,
        to: ItemSlot { owner, slot },
    }
}

async fn done(db: &Database, items: Vec<ItemOp>) {
    commit(
        db,
        TickBatch {
            items,
            ..TickBatch::default()
        },
    )
    .await;
}

/// A world with players 1 to 3 and the ids 1 to 100 reserved.
async fn world(temp: &TempDir) -> Database {
    let db = open(temp).await;
    let new_players = (1..=3)
        .map(|raw| NewPlayer {
            player: player(raw),
            identity: IdentityKey::dev_client(u64::from(raw)),
            snapshot: PlayerSnapshot {
                realm: RealmId::MAIN,
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
        })
        .collect();
    let batch = TickBatch {
        new_players,
        ..TickBatch::default()
    };
    commit(&db, batch).await;
    let ids = Request::ReserveItemIds {
        count: NonZeroU32::new(100).unwrap(),
    };
    db.handle(ids).await.unwrap();
    db
}

fn asked(key: &str, ends: Option<Brought>) -> NewRealm {
    NewRealm {
        name: "ns:deep".to_owned(),
        key: key.to_owned(),
        seed: 1,
        land: StoredLand {
            format: 1,
            data: b"a land".as_slice().into(),
        },
        generator: 3,
        made: 5,
        ends: ends.map(|brought| RealmEnds {
            lasts: LASTS,
            brought,
        }),
        members: None,
        belongs_to: None,
        may_make: true,
    }
}

async fn opened(db: &Database, key: &str, ends: Option<Brought>) -> RealmId {
    db.open_realm(asked(key, ends)).await.unwrap().0.id
}

/// Goes through the steps of all that ends at `now`: what was held meanwhile, and the realms that ended.
async fn end_all(db: &Database, now: u64) -> (Vec<(u32, u64, u16)>, Vec<RealmId>) {
    let (mut held, mut ended) = (Vec::new(), Vec::new());
    for _ in 0..1000 {
        let step = db.end_realms(now).await.unwrap();
        let Some(realm) = step.realm else {
            return (held, ended);
        };
        ended.extend(step.ended.then_some(realm.id));
        held.extend(step.waits.into_iter().map(|(player, held)| {
            let WaitingStack { stack, .. } = held;
            (player.get(), stack.item.get(), stack.quantity.get())
        }));
    }
    panic!("it never ends");
}

/// What is held for player `of`: the type and the number of each stack.
async fn held(db: &Database, of: u32) -> Vec<(String, u16)> {
    let held = db.waiting(player(of)).await.unwrap();
    (held.into_iter())
        .map(|held| (held.stack.name, held.stack.quantity.get()))
        .collect()
}

async fn number(db: &Database, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(db.writer())
        .await
        .unwrap()
}

/// Every stack of the ledger holds what its rows say, and no row of it is wrong.
async fn is_whole(db: &Database) {
    let unbalanced = "SELECT count(*) FROM (SELECT item_id, sum(delta) AS held FROM item_events \
                      GROUP BY item_id) AS told LEFT JOIN item ON item.item_id = told.item_id \
                      WHERE held <> coalesce(quantity, 0)";
    assert_eq!(number(db, unbalanced).await, 0);
    let orphans = "SELECT count(*) FROM item WHERE owner_kind = 2 \
                   AND owner_id NOT IN (SELECT item_id FROM item)";
    assert_eq!(number(db, orphans).await, 0);
}

/// Two bring stones, a third takes some away, and what is left is shared as it was brought; that very tool goes back to who brought
/// it, with what nobody else can claim; the treasure nobody brought goes with the realm.
#[test]
fn what_players_brought_waits_for_them() {
    let temp = TempDir::new("ends-brought");
    block_on(async {
        let db = world(&temp).await;
        let held_for = Brought::Held { ticks: HELD_FOR };
        let realm = opened(&db, "", Some(held_for)).await;
        let there = chest(realm);
        let named = stack(3, hands(1), 2, 1);
        let all = stack(1, there, 0, 40);
        done(
            &db,
            vec![
                create(stack(1, hands(1), 0, 30), STONE),
                create(stack(2, hands(2), 0, 10), STONE),
                create(named, ROD),
                ItemOp::SetData {
                    from: named,
                    data: Some(b"its name".as_slice().into()),
                },
                create(stack(4, there, 5, 7), ROD),
                create(stack(5, ground(realm), 0, 2), "ns:gem"),
                moved(stack(1, hands(1), 0, 30), there, 0),
                ItemOp::Merge {
                    from: stack(2, hands(2), 0, 10),
                    into: stack(1, there, 0, 30),
                    count: count(10),
                },
                moved(named, there, 1),
                ItemOp::Split {
                    from: all,
                    count: count(20),
                    into: game_protocol::ItemId::new(6).unwrap(),
                    to: ItemSlot {
                        owner: hands(3),
                        slot: 0,
                    },
                },
            ],
        )
        .await;
        db.leave_realms(&LeftRealms::One(realm), 50, false)
            .await
            .unwrap();
        assert_eq!(end_all(&db, 50 + LASTS - 1).await, (vec![], vec![]));
        let (given, ended) = end_all(&db, 50 + LASTS).await;
        assert_eq!(ended, [realm]);
        assert_eq!(given.len(), 3);
        let stones = |count| (STONE.to_owned(), count);
        assert_eq!(held(&db, 1).await, [stones(15), (ROD.to_owned(), 1)]);
        assert_eq!(held(&db, 2).await, [stones(5)]);
        assert_eq!(held(&db, 3).await, []);
        let waits = db.waiting(player(1)).await.unwrap();
        assert_eq!(waits[1].stack.data.as_deref(), Some(b"its name".as_slice()));
        assert!(waits.iter().all(|held| {
            held.until == 50 + LASTS + HELD_FOR && !held.given && held.realm == "ns:deep"
        }));
        assert_eq!(number(&db, "SELECT count(*) FROM item").await, 4);
        is_whole(&db).await;

        // Taken, it waits no more, and nobody but the writer puts anything there.
        let waiting = stack(
            waits[0].stack.item.get(),
            ItemOwner::Waiting(player(1)),
            0,
            15,
        );
        done(&db, vec![moved(waiting, hands(1), 0)]).await;
        assert_eq!(held(&db, 1).await, [(ROD.to_owned(), 1)]);
        assert_eq!(number(&db, "SELECT count(*) FROM waiting").await, 2);
        let back = TickBatch {
            items: vec![moved(
                stack(6, hands(3), 0, 20),
                ItemOwner::Waiting(player(3)),
                0,
            )],
            ..TickBatch::default()
        };
        let refused = try_commit(&db, back).await;
        assert!(matches!(refused, Err(DbError::InvalidBatch(_))));
        db.close().await.unwrap();
    });
}

/// A stack taken back is owed to nobody, nor is more than was brought to who takes the treasure and dies.
#[test]
fn what_was_taken_back_is_owed_no_more() {
    let temp = TempDir::new("ends-taken");
    block_on(async {
        let db = world(&temp).await;
        let realm = opened(&db, "", Some(Brought::GivenBack { ticks: 9 })).await;
        let (there, ground) = (chest(realm), ground(realm));
        done(
            &db,
            vec![
                create(stack(1, hands(1), 0, 8), STONE),
                create(stack(2, there, 1, 5), STONE),
                moved(stack(1, hands(1), 0, 8), ground, 0),
                // Somebody else takes what 1 threw: it is theirs, and 1 is owed what is left of it.
                moved(stack(1, ground, 0, 8), hands(2), 0),
                // And 1 the treasure, more than was brought, then leaves it behind.
                moved(stack(2, there, 1, 5), hands(1), 0),
                moved(stack(2, hands(1), 0, 5), ground, 0),
            ],
        )
        .await;
        let share = "SELECT sum(brought) FROM realm_share";
        assert_eq!(number(&db, share).await, 8);
        db.leave_realms(&LeftRealms::One(realm), 0, true)
            .await
            .unwrap();
        let (given, _) = end_all(&db, 0).await;
        assert_eq!(given, [(1, 2, 5)]);
        assert!(db.waiting(player(1)).await.unwrap()[0].given);
        db.close().await.unwrap();
    });
}

/// A stack that holds others goes with them, be it held or destroyed.
#[test]
fn a_holder_takes_what_it_holds_with_it() {
    for (brought, left) in [(Brought::Held { ticks: 1 }, 2), (Brought::Destroyed, 0)] {
        let temp = TempDir::new("ends-holder");
        block_on(async {
            let db = world(&temp).await;
            let realm = opened(&db, "", Some(brought)).await;
            let bag = stack(1, hands(1), 0, 1);
            let inside = ItemOwner::Item(bag.item);
            done(
                &db,
                vec![
                    create(bag, "ns:bag"),
                    create(stack(2, inside, 0, 6), STONE),
                    moved(bag, chest(realm), 0),
                ],
            )
            .await;
            db.leave_realms(&LeftRealms::One(realm), 0, true)
                .await
                .unwrap();
            end_all(&db, 0).await;
            assert_eq!(number(&db, "SELECT count(*) FROM item").await, left);
            let waits = db.waiting(player(1)).await.unwrap();
            let inner: Vec<_> = (waits.iter().flat_map(|held| &held.stack.inside))
                .map(|stack| stack.quantity.get())
                .collect();
            assert_eq!(inner, if left == 0 { vec![] } else { vec![6] });
            is_whole(&db).await;
            db.close().await.unwrap();
        });
    }
}

/// A stack like no other is whose it was after it is cut in two there, and what becomes one there, by a name or by a wear, is still
/// one of the items that somebody brought.
#[test]
fn a_stack_changed_there_is_still_owed() {
    let temp = TempDir::new("ends-changed");
    block_on(async {
        let db = world(&temp).await;
        let realm = opened(&db, "", Some(Brought::Held { ticks: 1 })).await;
        let (there, ground) = (chest(realm), ground(realm));
        let id = |raw| game_protocol::ItemId::new(raw).unwrap();
        let named = |from| ItemOp::SetData {
            from,
            data: Some(b"its name".as_slice().into()),
        };
        let split = |from, into, to: ItemOwner, slot| ItemOp::Split {
            from,
            count: count(3),
            into: id(into),
            to: ItemSlot { owner: to, slot },
        };
        done(
            &db,
            vec![
                // 1 brings ten that carry a name; three go to another slot, three to the ground.
                create(stack(1, hands(1), 0, 10), STONE),
                named(stack(1, hands(1), 0, 10)),
                moved(stack(1, hands(1), 0, 10), there, 0),
                split(stack(1, there, 0, 10), 2, there, 1),
                split(stack(1, there, 0, 7), 3, ground, 0),
                // And become one again.
                ItemOp::Merge {
                    from: stack(2, there, 1, 3),
                    into: stack(1, there, 0, 4),
                    count: count(3),
                },
                // 2 brings a tool like any other, which a script names there; 3 brings another and takes it back once it is named.
                create(stack(4, hands(2), 0, 1), ROD),
                moved(stack(4, hands(2), 0, 1), there, 2),
                named(stack(4, there, 2, 1)),
                create(stack(5, hands(3), 0, 1), ROD),
                moved(stack(5, hands(3), 0, 1), there, 3),
                named(stack(5, there, 3, 1)),
                moved(stack(5, there, 3, 1), hands(3), 0),
            ],
        )
        .await;
        db.leave_realms(&LeftRealms::One(realm), 0, true)
            .await
            .unwrap();
        end_all(&db, 0).await;
        let stones = |count| (STONE.to_owned(), count);
        assert_eq!(held(&db, 1).await, [stones(7), stones(3)]);
        assert_eq!(held(&db, 2).await, [(ROD.to_owned(), 1)]);
        assert_eq!(held(&db, 3).await, []);
        is_whole(&db).await;
        db.close().await.unwrap();
    });
}

/// What is put in a holder that lies there goes with it, to who brought that one: it is counted for nobody, and takes nothing from
/// what others are owed.
#[test]
fn what_is_in_a_holder_is_whose_it_is() {
    let temp = TempDir::new("ends-inside");
    block_on(async {
        let db = world(&temp).await;
        let realm = opened(&db, "", Some(Brought::Held { ticks: 1 })).await;
        let there = chest(realm);
        let bag = stack(1, hands(1), 0, 1);
        let inside = ItemOwner::Item(bag.item);
        done(
            &db,
            vec![
                create(bag, "ns:bag"),
                create(stack(2, inside, 0, 2), STONE),
                moved(bag, there, 0),
                create(stack(3, hands(1), 0, 6), STONE),
                moved(stack(3, hands(1), 0, 6), inside, 1),
                create(stack(4, hands(2), 0, 6), STONE),
                moved(stack(4, hands(2), 0, 6), there, 1),
                // Out of the bag and in the chest, it is still of who brought the bag.
                moved(stack(2, inside, 0, 2), there, 2),
            ],
        )
        .await;
        db.leave_realms(&LeftRealms::One(realm), 0, true)
            .await
            .unwrap();
        end_all(&db, 0).await;
        let mut first = held(&db, 1).await;
        first.sort_unstable();
        assert_eq!(first, [("ns:bag".to_owned(), 1), (STONE.to_owned(), 2)]);
        let waits = db.waiting(player(1)).await.unwrap();
        let inner: Vec<_> = (waits.iter().flat_map(|held| &held.stack.inside))
            .map(|stack| stack.quantity.get())
            .collect();
        assert_eq!(inner, [6]);
        let second = held(&db, 2).await;
        assert!(second.iter().all(|(name, _)| name == STONE));
        assert_eq!(second.iter().map(|(_, count)| count).sum::<u16>(), 6);
        is_whole(&db).await;
        db.close().await.unwrap();
    });
}

/// One that is kept, that somebody opened again or that has not lasted enough does not end; at a start, one that was left open does.
#[test]
fn a_realm_ends_once_it_was_left_long_enough() {
    let temp = TempDir::new("ends-when");
    block_on(async {
        let db = world(&temp).await;
        let kept = opened(&db, "kept", None).await;
        let ends = Some(Brought::Destroyed);
        let [again, left] = [
            opened(&db, "again", ends).await,
            opened(&db, "left", ends).await,
        ];
        db.leave_realms(&LeftRealms::One(kept), 0, true)
            .await
            .unwrap();
        db.leave_realms(&LeftRealms::One(again), 0, false)
            .await
            .unwrap();
        assert_eq!(opened(&db, "again", ends).await, again);
        assert_eq!(end_all(&db, u64::from(u32::MAX)).await.1, []);
        // The server stopped with both open.
        db.leave_realms(&LeftRealms::Open, 30, false).await.unwrap();
        db.leave_realms(&LeftRealms::One(left), 20, false)
            .await
            .unwrap();
        assert_eq!(end_all(&db, 20 + LASTS).await.1, [left]);
        assert_eq!(end_all(&db, 30 + LASTS).await.1, [again]);
        assert_eq!(number(&db, "SELECT count(*) FROM realm").await, 1);
        assert_eq!(
            number(&db, "SELECT count(*) FROM realm_land").await,
            1,
            "the land of the one that is kept stays"
        );
        db.close().await.unwrap();
    });
}

/// Who may enter is who was said last, and a realm that is ending leaves its name and key to another.
#[test]
fn a_realm_is_for_its_members_and_another_takes_its_key() {
    let temp = TempDir::new("ends-members");
    block_on(async {
        let db = world(&temp).await;
        let party = |members: Option<&[u32]>| NewRealm {
            members: members.map(|all| all.iter().map(|&raw| player(raw)).collect()),
            ..asked("party", Some(Brought::Destroyed))
        };
        let (first, _) = db.open_realm(party(Some(&[2, 1, 2, 99]))).await.unwrap();
        assert_eq!(first.members, [player(1), player(2)]);
        let (same, made) = db.open_realm(party(None)).await.unwrap();
        assert_eq!((same.id, made), (first.id, false));
        assert_eq!(same.members, first.members);
        assert_eq!(same.ends, first.ends);
        let (same, _) = db.open_realm(party(Some(&[]))).await.unwrap();
        assert_eq!(same.members, []);
        let many: Vec<u32> = (1..=65).collect();
        let refused = db.open_realm(party(Some(&many))).await;
        assert!(matches!(refused, Err(DbError::InvalidBatch(_))));

        // Nor is it opened to all when nobody is left of its list.
        let unknown = db.open_realm(party(Some(&[99]))).await;
        assert!(matches!(unknown, Err(DbError::InvalidBatch(_))));

        // Said of the list alone.
        db.let_in(first.id, &[player(3)]).await.unwrap();
        let (same, _) = db.open_realm(party(None)).await.unwrap();
        assert_eq!(same.members, [player(3)]);

        // While it is open, its name ends nothing.
        let named = LeftRealms::Named {
            name: first.name.clone(),
            key: first.key.clone(),
        };
        db.leave_realms(&named, 0, true).await.unwrap();
        assert_eq!(db.end_realms(0).await.unwrap().realm, None);
        db.leave_realms(&LeftRealms::One(first.id), 0, false)
            .await
            .unwrap();
        // Ended by who made it: its name is another's at once, whatever is left to take out.
        db.leave_realms(&named, 0, true).await.unwrap();
        let only_found = NewRealm {
            may_make: false,
            ..party(None)
        };
        let none = db.open_realm(only_found).await;
        assert!(matches!(none, Err(DbError::NoRealm)));
        let (other, made) = db.open_realm(party(None)).await.unwrap();
        assert!(made && other.id != first.id);
        assert_eq!(end_all(&db, 0).await.1, [first.id]);
        db.close().await.unwrap();
    });
}

/// One row, at least, in each table that a realm has rows in, and one more than a step takes in some.
async fn fill(db: &Database, realm: RealmId) {
    let chunk = |x| ChunkKey::of(realm, ChunkPos::new(x, 1, 2)).unwrap().get();
    for x in 0..70 {
        for statement in [
            "INSERT INTO chunk (key, format, codec, revision, data) VALUES (?1, 1, 0, 1, x'00')",
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) VALUES (?1, 1, 1, 1, 1)",
            "INSERT INTO chunk_sky (key, columns, generated) VALUES (?1, zeroblob(128), zeroblob(128))",
            "INSERT INTO timed_cell (chunk, local, anchor, progress, speed, seed) VALUES (?1, 1, 1, 1, 1, 1)",
            "INSERT INTO timed_chunk (chunk, released) VALUES (?1, 1)",
            "INSERT INTO cell_data (chunk, local, data) VALUES (?1, 1, x'01')",
            "INSERT INTO block_work (chunk, local, recipe, done, burning, burns, at) VALUES (?1, 1, '', 0, 0, 0, 0)",
            "INSERT INTO block_fluid (chunk, local, fluid, amount) VALUES (?1, 1, 'ns:water', 1)",
            "INSERT INTO owed (chunk, place, local, quantity) VALUES (?1, 0, 1, 0)",
            "INSERT INTO creature (kind, chunk, x, y, z, yaw, born, saved) VALUES ('ns:hen', ?1, 0, 0, 0, 0, 0, 0)",
        ] {
            execute(db, statement, ints(&[chunk(x)])).await.unwrap();
        }
    }
    let (column, _) = ColumnKey::range(realm);
    let of = i64::from(realm.get());
    for (statement, values) in [
        (
            "INSERT INTO column_surface (key, surface) VALUES (?1, zeroblob(6))",
            ints(&[column]),
        ),
        (
            "INSERT INTO creature_land (spawn, piece) VALUES ('ns:field', ?1)",
            ints(&[column]),
        ),
        (
            "INSERT INTO creature_lack (spawn, region, lack, gone, since) VALUES ('ns:field', ?1, 1, 0, 0)",
            ints(&[column]),
        ),
        (
            "INSERT INTO realm_meta (realm, key, value) VALUES (?1, 'danger', 'ns:calm')",
            ints(&[of]),
        ),
        (
            "INSERT INTO realm_member (realm, player) VALUES (?1, 1)",
            ints(&[of]),
        ),
    ] {
        execute(db, statement, values).await.unwrap();
    }
}

/// How many rows there are in the tables that [`fill`] writes, and in those of stacks.
async fn rows(db: &Database) -> Vec<i64> {
    let mut all = Vec::new();
    for sql in [
        "SELECT count(*) FROM chunk",
        "SELECT count(*) FROM chunk_edits",
        "SELECT count(*) FROM chunk_sky",
        "SELECT count(*) FROM timed_cell",
        "SELECT count(*) FROM timed_chunk",
        "SELECT count(*) FROM cell_data",
        "SELECT count(*) FROM block_work",
        "SELECT count(*) FROM block_fluid",
        "SELECT count(*) FROM owed",
        "SELECT count(*) FROM creature",
        "SELECT count(*) FROM column_surface",
        "SELECT count(*) FROM creature_land",
        "SELECT count(*) FROM creature_lack",
        "SELECT count(*) FROM realm_meta",
        "SELECT count(*) FROM realm_member",
        "SELECT count(*) FROM realm_share",
        "SELECT count(*) FROM realm_bearer",
        "SELECT count(*) FROM lying",
        "SELECT count(*) FROM item",
        "SELECT count(*) FROM realm",
    ] {
        all.push(number(db, sql).await);
    }
    all
}

/// Nothing of a realm is left, and all of the realms whose numbers are beside its own, with a stop after each step.
#[test]
fn all_of_it_goes_and_nothing_of_another() {
    let temp = TempDir::new("ends-rows");
    block_on(async {
        let mut db = world(&temp).await;
        let ends = Some(Brought::Held { ticks: 1 });
        let [before, realm, after] = [
            opened(&db, "1", ends).await,
            opened(&db, "2", ends).await,
            opened(&db, "3", ends).await,
        ];
        fill(&db, before).await;
        fill(&db, after).await;
        let puts = |realm, item| {
            [
                create(stack(item, hands(1), 0, 4), STONE),
                moved(stack(item, hands(1), 0, 4), chest(realm), 0),
                create(stack(item + 1, ground(realm), 0, 1), ROD),
            ]
        };
        done(&db, puts(before, 1).into()).await;
        done(&db, puts(after, 3).into()).await;
        let others = rows(&db).await;
        fill(&db, realm).await;
        for (key, of) in [(1, before), (2, realm), (3, RealmId::MAIN)] {
            // As the server writes an area: its format, its rules, the number of its realm.
            let mut value = vec![2, 0];
            value.extend(of.get().to_le_bytes());
            value.extend([7; 24]);
            let values = vec![Value::Int(key), Value::Blob(value)];
            let area =
                "INSERT INTO mod_data (pack, space, key, value) VALUES ('ns', 2, ?1 || '', ?2)";
            execute(&db, area, values).await.unwrap();
        }
        let more = [
            create(stack(7, hands(2), 0, 300), STONE),
            moved(stack(7, hands(2), 0, 300), ground(realm), 3),
        ];
        done(&db, puts(realm, 5).into()).await;
        done(&db, more.into()).await;
        db.leave_realms(&LeftRealms::One(realm), 0, true)
            .await
            .unwrap();
        let (mut steps, mut ended) = (0, false);
        while !ended {
            let step = db.end_realms(0).await.unwrap();
            assert_eq!(step.realm.map(|realm| realm.id), Some(realm));
            ended = step.ended;
            steps += 1;
            db.close().await.unwrap();
            db = open(&temp).await;
        }
        assert!(steps > 15, "a few rows at a time");
        assert_eq!(held(&db, 1).await, [(STONE.to_owned(), 4)]);
        assert_eq!(held(&db, 2).await, [(STONE.to_owned(), 300)]);
        execute(
            &db,
            "DELETE FROM item WHERE owner_kind = ?1",
            ints(&[WAITING]),
        )
        .await
        .unwrap();
        // The last count is that of the realms: its own row is gone.
        let mut left = others;
        *left.last_mut().unwrap() -= 1;
        assert_eq!(rows(&db).await, left);
        let areas: Vec<String> = sqlx::query_scalar("SELECT key FROM mod_data ORDER BY key")
            .fetch_all(db.writer())
            .await
            .unwrap();
        assert_eq!(areas, ["1", "3"]);
        assert_eq!(db.end_realms(0).await.unwrap(), EndingStep::default());
        db.close().await.unwrap();
    });
}

/// The child: takes out what ends of the world it is given, parked at the asked pass of a kill point.
#[test]
#[ignore = "the child process of the endings' kill test, started by it"]
fn ending_child() {
    let Some(parameters) = child_parameters() else {
        return;
    };
    let mut words = parameters.splitn(3, ' ');
    let mut word = || words.next().unwrap();
    let (point, pass, path) = (word().to_owned(), word().parse().unwrap(), word());
    assert!(park_at(point, pass));
    block_on(async {
        let settings = DbSettings::default();
        let (db, _) = Database::open(path.as_ref(), &settings).await.unwrap();
        end_all(&db, 0).await;
        db.close().await.unwrap();
    });
}

/// Killed at any moment of any step, the server goes on with it at its next start, and nothing is given twice nor lost.
#[test]
fn kills_at_each_step_give_each_their_own_once() {
    for point in [
        failpoints::ENDING_BEFORE_COMMIT,
        failpoints::ENDING_COMMITTED,
    ] {
        let mut kills = 0;
        loop {
            let temp = TempDir::new(&format!("ends-kill-{}-{kills}", point.replace('.', "-")));
            let realm = block_on(async {
                let db = world(&temp).await;
                let realm = opened(&db, "", Some(Brought::Held { ticks: 5 })).await;
                fill(&db, realm).await;
                let puts = (1..=3).flat_map(|of: u32| {
                    let (item, slot) = (u64::from(of), u16::try_from(of).unwrap());
                    [
                        create(stack(item, hands(of), 0, 9), STONE),
                        moved(stack(item, hands(of), 0, 9), chest(realm), slot),
                        create(stack(item + 10, ground(realm), slot, 1), ROD),
                    ]
                });
                done(&db, puts.collect()).await;
                let burnt = ItemOp::Destroy {
                    from: stack(3, chest(realm), 3, 9),
                    count: count(6),
                };
                done(&db, vec![burnt]).await;
                db.leave_realms(&LeftRealms::One(realm), 0, true)
                    .await
                    .unwrap();
                db.close().await.unwrap();
                realm
            });
            let parameters = format!("{point} {} {}", kills + 1, temp.db().display());
            let end = run_and_kill("database::endings::tests::ending_child", &parameters).unwrap();
            block_on(async {
                let db = open(&temp).await;
                let ended = end_all(&db, 0).await.1;
                assert!(ended.is_empty() || ended == [realm]);
                for of in 1..=3 {
                    let held = held(&db, of).await;
                    assert!(held.iter().all(|(name, _)| name == STONE));
                    let all: u16 = held.iter().map(|(_, count)| count).sum();
                    assert_eq!(all, 7, "player {of}, {point} #{kills}");
                }
                let left = [
                    "SELECT count(*) FROM realm",
                    "SELECT count(*) FROM chunk",
                    "SELECT count(*) FROM item WHERE owner_kind <> 5",
                ];
                for sql in left {
                    assert_eq!(number(&db, sql).await, 0, "{sql}");
                }
                is_whole(&db).await;
                db.close().await.unwrap();
            });
            if end == ChildEnd::Finished {
                break;
            }
            kills += 1;
        }
        assert!(kills > 5, "{kills} kills at {point}");
    }
}

proptest! {
    /// All that is left is shared when it was all brought, never more than each brought, and nobody gains by what another takes.
    #[test]
    fn what_is_left_is_shared_as_it_was_brought(
        brought in proptest::collection::vec(1_i64..5_000, 1..9),
        left in 0_i64..30_000,
    ) {
        let due = shared(&brought, left);
        prop_assert_eq!(due.len(), brought.len());
        prop_assert!(due.iter().zip(&brought).all(|(due, brought)| (0..=*brought).contains(due)));
        let all: i64 = brought.iter().sum();
        prop_assert_eq!(due.iter().sum::<i64>(), left.min(all));
        for (due, brought) in due.iter().zip(&brought) {
            let part = brought * left.min(all) / all;
            prop_assert!((part..=part + 1).contains(due));
        }
    }
}
