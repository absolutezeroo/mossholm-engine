//! Items in a tick's transaction, on a real file: each operation and its ledger rows, what is
//! refused and what a refusal leaves (nothing of the tick), and the blocks of ids.

use std::num::{NonZeroU16, NonZeroU32};

use game_protocol::{ItemId, PlayerId};
use game_voxel::{LocalPos, SubBlockPos};

use crate::database::Database;
use crate::test_support::{TempDir, block_on, commit, edit, execute, ints, key, open, try_commit};
use crate::{
    DbError, IdentityKey, ItemOp, ItemOwner, ItemSlot, NewPlayer, Outcome, OwedChunk, OwedGive,
    OwedWhat, PlayerSnapshot, RealmId, Request, Stack, TickBatch,
};

const STONE: &str = "ns:stone";
const ROD: &str = "ns:rod";

fn player(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn id(raw: u64) -> ItemId {
    ItemId::new(raw).unwrap()
}

fn count(raw: u16) -> NonZeroU16 {
    NonZeroU16::new(raw).unwrap()
}

/// Slot `slot` of player 1.
fn at(slot: u16) -> ItemSlot {
    ItemSlot {
        owner: ItemOwner::Player(player(1)),
        slot,
    }
}

fn stack(item: u64, slot: u16, quantity: u16) -> Stack {
    Stack {
        item: id(item),
        at: at(slot),
        quantity: count(quantity),
    }
}

fn create(item: u64, name: &str, slot: u16, quantity: u16) -> ItemOp {
    ItemOp::Create {
        stack: stack(item, slot, quantity),
        name: name.to_owned(),
    }
}

fn of(items: Vec<ItemOp>) -> TickBatch {
    TickBatch {
        items,
        ..Default::default()
    }
}

/// A database holding player 1, with the ids 1 to 100 reserved.
async fn world(temp: &TempDir) -> Database {
    let db = open(temp).await;
    let new = NewPlayer {
        player: player(1),
        identity: IdentityKey::dev_client(1),
        snapshot: PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
        },
    };
    let batch = TickBatch {
        new_players: vec![new],
        ..Default::default()
    };
    commit(&db, batch).await;
    assert_eq!(reserve(&db, 100).await, id(1));
    db
}

async fn reserve(db: &Database, many: u32) -> ItemId {
    let count = NonZeroU32::new(many).unwrap();
    match db.handle(Request::ReserveItemIds { count }).await {
        Ok(Outcome::ItemIds(first)) => first,
        other => panic!("no ids: {other:?}"),
    }
}

/// `op` alone is refused by the world of `temp`, which is opened again: a refusal halts the journal, and
/// every tick after it would be refused whatever it holds.
async fn refuses(temp: &TempDir, db: Database, op: ItemOp) -> Database {
    let refused = try_commit(&db, of(vec![op.clone()])).await;
    assert!(refused.is_err(), "{op:?}: {refused:?}");
    db.close().await.unwrap();
    open(temp).await
}

/// Every stack as `(id, type, quantity, slot)`.
async fn stacks(db: &Database) -> Vec<(i64, String, i64, i64)> {
    sqlx::query_as("SELECT item_id, type_name, quantity, slot FROM item ORDER BY item_id")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// The stacks whose ledger does not add up to what they hold.
async fn unbalanced(db: &Database) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT e.item_id FROM item_events e LEFT JOIN item i ON i.item_id = e.item_id \
         GROUP BY e.item_id HAVING sum(e.delta) <> coalesce(i.quantity, 0)",
    )
    .fetch_all(db.writer())
    .await
    .unwrap()
}

fn held(item: i64, name: &str, quantity: i64, slot: i64) -> (i64, String, i64, i64) {
    (item, name.to_owned(), quantity, slot)
}

#[test]
fn each_operation_moves_the_stacks_and_the_ledger_adds_up() {
    let temp = TempDir::new("items-operations");
    block_on(async {
        let db = world(&temp).await;
        commit(&db, of(vec![create(1, STONE, 0, 10), create(2, ROD, 1, 1)])).await;
        let split = ItemOp::Split {
            from: stack(1, 0, 10),
            count: count(4),
            into: id(3),
            to: at(5),
        };
        commit(&db, of(vec![split])).await;
        assert_eq!(
            stacks(&db).await,
            [
                held(1, STONE, 6, 0),
                held(2, ROD, 1, 1),
                held(3, STONE, 4, 5)
            ]
        );
        // Several in one tick, each finding what the one before left.
        commit(
            &db,
            of(vec![
                ItemOp::Merge {
                    from: stack(3, 5, 4),
                    into: stack(1, 0, 6),
                    count: count(1),
                },
                ItemOp::Move {
                    from: stack(3, 5, 3),
                    to: at(7),
                },
                ItemOp::Swap {
                    a: stack(1, 0, 7),
                    b: stack(2, 1, 1),
                },
            ]),
        )
        .await;
        assert_eq!(
            stacks(&db).await,
            [
                held(1, STONE, 7, 1),
                held(2, ROD, 1, 0),
                held(3, STONE, 3, 7)
            ]
        );
        commit(
            &db,
            of(vec![
                ItemOp::Merge {
                    from: stack(3, 7, 3),
                    into: stack(1, 1, 7),
                    count: count(3),
                },
                ItemOp::Destroy {
                    from: stack(1, 1, 10),
                    count: count(2),
                },
                ItemOp::Destroy {
                    from: stack(2, 0, 1),
                    count: count(1),
                },
            ]),
        )
        .await;
        assert_eq!(stacks(&db).await, [held(1, STONE, 8, 1)]);
        let add = ItemOp::Add {
            into: stack(1, 1, 8),
            count: count(5),
        };
        commit(&db, of(vec![add])).await;
        assert_eq!(stacks(&db).await, [held(1, STONE, 13, 1)]);
        assert_eq!(unbalanced(&db).await, Vec::<i64>::new());
        // The types of the stacks that are gone are still on record.
        let made: Vec<(i64, String)> = sqlx::query_as(
            "SELECT item_id, type_name FROM item_events WHERE type_name IS NOT NULL \
             ORDER BY event_id",
        )
        .fetch_all(db.writer())
        .await
        .unwrap();
        assert_eq!(
            made,
            [
                (1, STONE.to_owned()),
                (2, ROD.to_owned()),
                (3, STONE.to_owned())
            ]
        );
        db.close().await.unwrap();
    });
}

/// Nothing of the tick is written, the block with it, and no tick after it either.
#[test]
fn a_stack_not_as_the_server_holds_it_fails_the_whole_tick() {
    let destroy = |from| ItemOp::Destroy {
        from,
        count: count(1),
    };
    let cases: [(&str, ItemOp, u64); 9] = [
        ("quantity", destroy(stack(1, 0, 9)), 1),
        ("slot", destroy(stack(1, 3, 10)), 1),
        ("unknown", destroy(stack(50, 0, 10)), 50),
        ("unreserved", create(101, STONE, 9, 1), 101),
        (
            "added-to-another-quantity",
            ItemOp::Add {
                into: stack(1, 0, 9),
                count: count(1),
            },
            1,
        ),
        (
            "destination-of-a-move",
            ItemOp::Move {
                from: stack(1, 0, 10),
                to: ItemSlot {
                    owner: ItemOwner::Player(player(2)),
                    slot: 0,
                },
            },
            1,
        ),
        (
            "owner",
            ItemOp::Create {
                stack: Stack {
                    item: id(9),
                    at: ItemSlot {
                        owner: ItemOwner::Player(player(2)),
                        slot: 0,
                    },
                    quantity: count(1),
                },
                name: STONE.to_owned(),
            },
            9,
        ),
        (
            "two-types",
            ItemOp::Merge {
                from: stack(2, 1, 1),
                into: stack(1, 0, 10),
                count: count(1),
            },
            1,
        ),
        (
            "half-a-swap",
            ItemOp::Swap {
                a: stack(1, 0, 10),
                b: stack(2, 4, 1),
            },
            2,
        ),
    ];
    for (name, op, diverged) in cases {
        let temp = TempDir::new(&format!("items-refused-{name}"));
        block_on(async {
            let db = world(&temp).await;
            commit(&db, of(vec![create(1, STONE, 0, 10), create(2, ROD, 1, 1)])).await;
            let before = stacks(&db).await;
            let batch = TickBatch {
                edits: vec![edit(key(0), 1, 7, 3)],
                items: vec![op],
                ..Default::default()
            };
            let error = try_commit(&db, batch).await.unwrap_err();
            assert!(
                matches!(error, DbError::ItemDiverged { item } if item == id(diverged)),
                "{name}: {error:?}"
            );
            assert_eq!(stacks(&db).await, before, "{name}");
            let edits: i64 = sqlx::query_scalar("SELECT count(*) FROM chunk_edits")
                .fetch_one(db.writer())
                .await
                .unwrap();
            assert_eq!(edits, 0, "{name}");
            let next = try_commit(&db, of(vec![create(3, STONE, 2, 1)])).await;
            assert!(matches!(next, Err(DbError::JournalHalted)), "{name}");
            db.close().await.unwrap();
        });
    }
}

#[test]
fn a_slot_holds_one_stack_and_an_id_is_given_once() {
    let temp = TempDir::new("items-slot");
    block_on(async {
        let db = world(&temp).await;
        commit(&db, of(vec![create(1, STONE, 0, 10)])).await;
        let taken = try_commit(&db, of(vec![create(2, ROD, 0, 1)])).await;
        assert!(matches!(taken, Err(DbError::Sql(_))), "{taken:?}");
        assert_eq!(stacks(&db).await, [held(1, STONE, 10, 0)]);
        db.close().await.unwrap();

        // Gone, its id is not given again.
        let db = open(&temp).await;
        let destroy = ItemOp::Destroy {
            from: stack(1, 0, 10),
            count: count(10),
        };
        commit(&db, of(vec![destroy])).await;
        let again = try_commit(&db, of(vec![create(1, STONE, 0, 1)])).await;
        assert!(
            matches!(again, Err(DbError::ItemDiverged { .. })),
            "{again:?}"
        );
        db.close().await.unwrap();
    });
}

#[test]
fn a_tool_wears_from_the_wear_it_has() {
    let temp = TempDir::new("items-wear");
    block_on(async {
        let db = world(&temp).await;
        let use_by = |wear, by| ItemOp::Wear {
            from: stack(1, 0, 1),
            wear,
            by: count(by),
        };
        let use_from = |wear| use_by(wear, 1);
        commit(&db, of(vec![create(1, ROD, 0, 1)])).await;
        commit(&db, of(vec![use_from(0), use_from(1)])).await;
        assert_eq!(wear_of(&db, 1).await, 2);
        commit(&db, of(vec![use_by(2, 5)])).await;
        assert_eq!(wear_of(&db, 1).await, 7);
        // A wear the database does not have is a divergence: the whole tick fails.
        let tick = of(vec![use_from(7), use_from(7)]);
        let twice = try_commit(&db, tick).await;
        assert!(
            matches!(twice, Err(DbError::ItemDiverged { .. })),
            "{twice:?}"
        );
        assert_eq!(wear_of(&db, 1).await, 7);
        assert_eq!(unbalanced(&db).await, Vec::<i64>::new());
        db.close().await.unwrap();
    });
}

/// The same stack: its data stays, its wear does not, and the ledger says what it became.
#[test]
fn a_worn_item_turns_into_another_with_what_it_carries() {
    let temp = TempDir::new("items-turn");
    block_on(async {
        let db = world(&temp).await;
        let from = stack(1, 0, 1);
        let turn = |wear, name: &str| ItemOp::Turn {
            from,
            wear,
            name: name.to_owned(),
        };
        let ops = vec![
            create(1, ROD, 0, 1),
            ItemOp::SetData {
                from,
                data: Some(Box::from([7])),
            },
            ItemOp::Wear {
                from,
                wear: 0,
                by: count(4),
            },
            turn(4, STONE),
        ];
        commit(&db, of(ops)).await;
        assert_eq!(stacks(&db).await, [held(1, STONE, 1, 0)]);
        assert_eq!(wear_of(&db, 1).await, 0);
        let data: Option<Vec<u8>> = sqlx::query_scalar("SELECT data FROM item WHERE item_id = 1")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(data, Some(vec![7]));
        let types: Vec<String> = sqlx::query_scalar(
            "SELECT type_name FROM item_events WHERE type_name IS NOT NULL ORDER BY event_id",
        )
        .fetch_all(db.writer())
        .await
        .unwrap();
        assert_eq!(types, [ROD, STONE]);
        assert_eq!(unbalanced(&db).await, Vec::<i64>::new());
        // A wear the database does not have: the whole tick fails.
        let stale = try_commit(&db, of(vec![turn(4, ROD)])).await;
        assert!(
            matches!(stale, Err(DbError::ItemDiverged { .. })),
            "{stale:?}"
        );
        assert_eq!(stacks(&db).await, [held(1, STONE, 1, 0)]);
        db.close().await.unwrap();
    });
}

/// The same stack, less worn, the data it carries with it.
#[test]
fn a_worn_item_is_mended() {
    let temp = TempDir::new("items-mend");
    block_on(async {
        let db = world(&temp).await;
        let from = stack(1, 0, 1);
        let mend = |wear, to| ItemOp::Mend { from, wear, to };
        let ops = vec![
            create(1, ROD, 0, 1),
            ItemOp::Wear {
                from,
                wear: 0,
                by: count(9),
            },
            mend(9, 4),
        ];
        commit(&db, of(ops)).await;
        assert_eq!(stacks(&db).await, [held(1, ROD, 1, 0)]);
        assert_eq!(wear_of(&db, 1).await, 4);
        assert_eq!(unbalanced(&db).await, Vec::<i64>::new());
        // A wear the database does not have: the whole tick fails.
        let stale = try_commit(&db, of(vec![mend(9, 0)])).await;
        assert!(
            matches!(stale, Err(DbError::ItemDiverged { .. })),
            "{stale:?}"
        );
        assert_eq!(wear_of(&db, 1).await, 4);
        db.close().await.unwrap();
    });
}

async fn wear_of(db: &Database, item: i64) -> i64 {
    sqlx::query_scalar("SELECT wear FROM item WHERE item_id = ?1")
        .bind(item)
        .fetch_one(db.writer())
        .await
        .unwrap()
}

/// An operation no server could mean is refused before anything is written.
#[test]
fn a_meaningless_operation_is_an_invalid_batch() {
    let cases = [
        create(1, "Not A Name", 0, 1),
        ItemOp::Destroy {
            from: stack(1, 0, 1),
            count: count(2),
        },
        ItemOp::Move {
            from: stack(1, 0, 1),
            to: at(0),
        },
        ItemOp::Split {
            from: stack(1, 0, 4),
            count: count(4),
            into: id(2),
            to: at(1),
        },
        ItemOp::Merge {
            from: stack(1, 0, 4),
            into: stack(1, 0, 4),
            count: count(1),
        },
        ItemOp::Merge {
            from: stack(1, 0, 4),
            into: stack(2, 1, u16::MAX),
            count: count(1),
        },
        ItemOp::Swap {
            a: stack(1, 0, 1),
            b: stack(1, 1, 1),
        },
        ItemOp::Add {
            into: stack(1, 0, u16::MAX),
            count: count(1),
        },
        ItemOp::Wear {
            from: stack(1, 0, 2),
            wear: 0,
            by: count(1),
        },
        ItemOp::Wear {
            from: stack(1, 0, 1),
            wear: u16::MAX - 1,
            by: count(2),
        },
        ItemOp::Turn {
            from: stack(1, 0, 2),
            wear: 0,
            name: STONE.to_owned(),
        },
        ItemOp::Turn {
            from: stack(1, 0, 1),
            wear: 0,
            name: "nameless".to_owned(),
        },
        ItemOp::Mend {
            from: stack(1, 0, 1),
            wear: 3,
            to: 3,
        },
        ItemOp::Mend {
            from: stack(1, 0, 2),
            wear: 3,
            to: 0,
        },
    ];
    for (case, op) in cases.into_iter().enumerate() {
        let temp = TempDir::new(&format!("items-invalid-{case}"));
        block_on(async {
            let db = world(&temp).await;
            let error = try_commit(&db, of(vec![op.clone()])).await.unwrap_err();
            assert!(
                matches!(error, DbError::InvalidBatch(_)),
                "{op:?}: {error:?}"
            );
            db.close().await.unwrap();
        });
    }
}

/// INV-25: a block reserved is burned, whether or not its ids were used before the process
/// stopped.
#[test]
fn ids_are_never_reserved_twice_across_opens() {
    let temp = TempDir::new("items-ids");
    block_on(async {
        let db = world(&temp).await;
        assert_eq!(reserve(&db, 5).await, id(101));
        db.close().await.unwrap();
        let db = open(&temp).await;
        assert_eq!(reserve(&db, 5).await, id(106));

        // A mark set back by hand behind an id already given is refused.
        commit(&db, of(vec![create(110, STONE, 0, 1)])).await;
        execute(&db, "UPDATE id_blocks SET next = ?1", ints(&[50]))
            .await
            .unwrap();
        let count = NonZeroU32::new(1).unwrap();
        let back = db.handle(Request::ReserveItemIds { count }).await;
        assert!(
            matches!(
                back,
                Err(DbError::Corrupt {
                    table: "id_blocks",
                    ..
                })
            ),
            "{back:?}"
        );
        db.close().await.unwrap();
    });
}

fn set_data(from: Stack, data: &[u8]) -> ItemOp {
    ItemOp::SetData {
        from,
        data: Some(data.into()),
    }
}

/// `(id, data)` of every stack.
async fn kept(db: &Database) -> Vec<(i64, Option<Vec<u8>>)> {
    sqlx::query_as("SELECT item_id, data FROM item ORDER BY item_id")
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// The stack in slot `slot` of the holder `holder`.
fn inside(holder: u64, slot: u16) -> ItemSlot {
    ItemSlot {
        owner: ItemOwner::Item(id(holder)),
        slot,
    }
}

#[test]
fn data_follows_its_stack_and_only_equal_data_merges() {
    let temp = TempDir::new("items-data");
    block_on(async {
        let mut db = world(&temp).await;
        commit(&db, of(vec![create(1, STONE, 0, 4)])).await;
        let split = ItemOp::Split {
            from: stack(1, 0, 4),
            count: count(1),
            into: id(2),
            to: at(1),
        };
        commit(&db, of(vec![set_data(stack(1, 0, 4), b"a"), split])).await;
        let a = Some(b"a".to_vec());
        assert_eq!(kept(&db).await, [(1, a.clone()), (2, a.clone())]);
        // Other data on one of them: they are two things, not one stack.
        commit(&db, of(vec![set_data(stack(2, 1, 1), b"b")])).await;
        let merge = ItemOp::Merge {
            from: stack(2, 1, 1),
            into: stack(1, 0, 3),
            count: count(1),
        };
        db = refuses(&temp, db, merge).await;
        assert_eq!(kept(&db).await, [(1, a), (2, Some(b"b".to_vec()))]);
        // Longer than a stack carries, or empty, is no operation at all.
        for data in [Vec::new(), vec![0; crate::MAX_STACK_DATA_LEN + 1]] {
            let op = set_data(stack(2, 1, 1), &data);
            db = refuses(&temp, db, op).await;
        }
        let plain = ItemOp::SetData {
            from: stack(2, 1, 1),
            data: None,
        };
        commit(&db, of(vec![plain])).await;
        assert_eq!(kept(&db).await.get(1), Some(&(2, None)));
        assert_eq!(unbalanced(&db).await, [0_i64; 0]);
    });
}

#[test]
fn a_holder_keeps_its_stacks_and_is_neither_destroyed_nor_held_while_full() {
    let temp = TempDir::new("items-holder");
    block_on(async {
        let mut db = world(&temp).await;
        let disk = create(1, ROD, 0, 1);
        let other = create(2, ROD, 1, 1);
        commit(&db, of(vec![disk, other, create(3, STONE, 2, 5)])).await;
        let put = ItemOp::Move {
            from: stack(3, 2, 5),
            to: inside(1, 0),
        };
        commit(&db, of(vec![put])).await;
        let destroy = ItemOp::Destroy {
            from: stack(1, 0, 1),
            count: count(1),
        };
        db = refuses(&temp, db, destroy.clone()).await;
        // Full, it goes into no other holder; an empty one goes into no holder that is held, nor
        // into one that is not there.
        for (from, to) in [
            (stack(1, 0, 1), inside(2, 0)),
            (stack(2, 1, 1), inside(2, 0)),
            (stack(2, 1, 1), inside(3, 0)),
            (stack(2, 1, 1), inside(9, 0)),
        ] {
            let op = ItemOp::Move { from, to };
            db = refuses(&temp, db, op).await;
        }
        // Swapped with a stack it holds, it would end inside itself.
        let swap = ItemOp::Swap {
            a: Stack {
                item: id(3),
                at: inside(1, 0),
                quantity: count(5),
            },
            b: stack(1, 0, 1),
        };
        db = refuses(&temp, db, swap).await;
        // It moves with what it holds, which stays its own.
        let moved = ItemOp::Move {
            from: stack(1, 0, 1),
            to: at(7),
        };
        commit(&db, of(vec![moved])).await;
        let owner: (i64, i64) =
            sqlx::query_as("SELECT owner_kind, owner_id FROM item WHERE item_id = 3")
                .fetch_one(db.writer())
                .await
                .unwrap();
        assert_eq!(owner, (2, 1));
        // Emptied, it is destroyed as any stack.
        let held = Stack {
            item: id(3),
            at: inside(1, 0),
            quantity: count(5),
        };
        let take = ItemOp::Move {
            from: held,
            to: at(2),
        };
        let destroy = ItemOp::Destroy {
            from: Stack {
                at: at(7),
                ..stack(1, 0, 1)
            },
            count: count(1),
        };
        commit(&db, of(vec![take, destroy])).await;
        assert_eq!(unbalanced(&db).await, [0_i64; 0]);
    });
}

/// Picked up straight into a stack that holds stacks: in parts, whole, and onto what is there.
#[test]
fn what_lies_in_the_world_goes_straight_into_a_holder() {
    let temp = TempDir::new("items-gathered");
    block_on(async {
        let db = world(&temp).await;
        let chunk = game_voxel::ChunkPos::new(1, 2, -3);
        let lies = |item: u64, slot: u16, quantity: u16| Stack {
            item: id(item),
            at: ItemSlot {
                owner: ItemOwner::Lying(RealmId::MAIN, chunk),
                slot,
            },
            quantity: count(quantity),
        };
        let on_the_ground = |item, slot, quantity| ItemOp::Create {
            stack: lies(item, slot, quantity),
            name: STONE.to_owned(),
        };
        let first = vec![
            create(1, ROD, 0, 1),
            on_the_ground(2, 0, 9),
            on_the_ground(3, 1, 5),
        ];
        commit(&db, of(first)).await;
        let split = ItemOp::Split {
            from: lies(2, 0, 9),
            count: count(4),
            into: id(4),
            to: inside(1, 0),
        };
        let there = |quantity| Stack {
            item: id(4),
            at: inside(1, 0),
            quantity: count(quantity),
        };
        let merge = ItemOp::Merge {
            from: lies(2, 0, 5),
            into: there(4),
            count: count(5),
        };
        let whole = ItemOp::Move {
            from: lies(3, 1, 5),
            to: inside(1, 1),
        };
        commit(&db, of(vec![split, merge, whole])).await;
        assert_eq!(
            stacks(&db).await,
            [
                held(1, ROD, 1, 0),
                held(3, STONE, 5, 1),
                held(4, STONE, 9, 0)
            ]
        );
        assert_eq!(unbalanced(&db).await, [0_i64; 0]);
    });
}

/// So many of an item, owed to the first cell of a chunk.
fn gives(name: &str, count: u32) -> OwedGive {
    OwedGive {
        local: LocalPos::default(),
        what: OwedWhat::Items {
            name: name.to_owned(),
            count: NonZeroU32::new(count).unwrap(),
            data: None,
        },
    }
}

fn owes(chunk: i32, list: Vec<OwedGive>) -> OwedChunk {
    OwedChunk {
        chunk: key(chunk),
        list,
    }
}

async fn owed(db: &Database) -> Vec<OwedChunk> {
    match db.handle(Request::Owed(RealmId::MAIN)).await {
        Ok(Outcome::Owed(chunks)) => chunks,
        other => panic!("what is owed cannot be read: {other:?}"),
    }
}

/// The list of a chunk is what was written last, and it goes in the tick that makes the stacks.
#[test]
fn what_blocks_are_to_leave_goes_with_the_stacks_that_are_made() {
    let temp = TempDir::new("owed");
    let container = OwedGive {
        local: LocalPos::default(),
        what: OwedWhat::Container,
    };
    block_on(async {
        let db = world(&temp).await;
        let mut written = vec![
            owes(1, vec![gives(STONE, 100_000), container.clone()]),
            owes(2, vec![gives(ROD, 1)]),
        ];
        let batch = TickBatch {
            owed: written.clone(),
            ..Default::default()
        };
        commit(&db, batch).await;
        written.sort_by_key(|owed| owed.chunk);
        assert_eq!(owed(&db).await, written);

        // A tick that fails keeps all of it owed, and makes nothing.
        let failing = TickBatch {
            items: vec![create(1, STONE, 0, 64), create(1, STONE, 1, 64)],
            owed: vec![owes(1, vec![container.clone()])],
            ..Default::default()
        };
        assert!(try_commit(&db, failing).await.is_err());
        assert_eq!(stacks(&db).await, []);
        assert_eq!(owed(&db).await, written);
        db.close().await.unwrap();
    });
    // The journal halted with the failed tick: a new run goes on from what is on disk.
    block_on(async {
        let db = open(&temp).await;
        let left = owes(1, vec![gives(STONE, 99_936)]);
        let made = TickBatch {
            items: vec![create(2, STONE, 0, 64)],
            owed: vec![left.clone(), owes(2, Vec::new())],
            ..Default::default()
        };
        commit(&db, made).await;
        assert_eq!(owed(&db).await, [left]);
        assert_eq!(stacks(&db).await, [held(2, STONE, 64, 0)]);
        db.close().await.unwrap();
    });
}

/// A damaged file: what is too long is never read, nor taken for something else, and the rest is there.
#[test]
fn an_owed_row_too_long_is_left_out() {
    let temp = TempDir::new("owed-long");
    block_on(async {
        let db = world(&temp).await;
        let whole = owes(1, vec![gives(STONE, 3)]);
        let batch = TickBatch {
            owed: vec![whole.clone()],
            ..Default::default()
        };
        commit(&db, batch).await;
        let mut writer = db.writer().acquire().await.unwrap();
        for sql in [
            "PRAGMA ignore_check_constraints = ON",
            // Without its name it would be a container.
            "INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
             SELECT chunk, 1, 0, printf('%.*c', 100000, 'a'), 1, NULL FROM owed WHERE place = 0",
            // Without its data it would be plain.
            "INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
             SELECT chunk, 2, 0, type_name, 1, zeroblob(65537) FROM owed WHERE place = 0",
            "PRAGMA ignore_check_constraints = OFF",
        ] {
            sqlx::query(sql).execute(&mut *writer).await.unwrap();
        }
        drop(writer);
        assert_eq!(owed(&db).await, [whole]);
        db.close().await.unwrap();
    });
}

#[test]
fn a_list_no_server_means_is_refused() {
    let mut empty_data = gives(STONE, 1);
    if let OwedWhat::Items { data, .. } = &mut empty_data.what {
        *data = Some(Vec::new());
    }
    let cases = [
        vec![owes(1, vec![gives("No Name", 1)])],
        vec![owes(1, vec![empty_data])],
        vec![owes(1, Vec::new()), owes(1, Vec::new())],
    ];
    for (case, lists) in cases.into_iter().enumerate() {
        let temp = TempDir::new(&format!("owed-invalid-{case}"));
        block_on(async {
            let db = world(&temp).await;
            let batch = TickBatch {
                owed: lists,
                ..Default::default()
            };
            let error = try_commit(&db, batch).await.unwrap_err();
            assert!(matches!(error, DbError::InvalidBatch(_)), "case {case}");
            db.close().await.unwrap();
        });
    }
}
