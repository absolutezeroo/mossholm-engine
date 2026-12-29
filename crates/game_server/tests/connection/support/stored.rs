//! What a closed world holds of an item, counted by the rows of its file and not by the server's code: the check of
//! a test in which stacks change hands. A stack nobody shows (left in a cell, in a chunk, put aside, owed by a
//! block) counts as any other, so none is lost or made without being seen.

use std::path::Path;

use sqlx::{ConnectOptions, Connection};

/// Where a stack is, by the columns of its row (`game_persistence::ItemOwner` says what each kind is).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    /// What the player of that id carries.
    Player(i64),
    /// A cell that holds stacks.
    Cell(i64),
    /// Inside the stack of that id.
    Inside(i64),
    /// On the ground of a chunk.
    Lying(i64),
    /// What a player put aside with another mode.
    Aside(i64),
    /// What a block that went is still to leave in a chunk: no stack yet.
    Owed(i64),
    /// A kind of owner this check does not know: `(owner_kind, owner_id)`.
    Unknown(i64, i64),
}

/// So many of an item in one place.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct StoredCount {
    pub(crate) item: String,
    pub(crate) place: Place,
    pub(crate) count: i64,
}

/// What is wrong with where an item is, each with every place it was found in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Fault {
    Lost {
        missing: i64,
        found: Vec<(Place, i64)>,
    },
    Duplicated {
        extra: i64,
        found: Vec<(Place, i64)>,
    },
    /// As many as there must be, but not all with who must have them.
    Misplaced { found: Vec<(Place, i64)> },
}

impl Fault {
    /// Its kind, in one word.
    pub(crate) const fn shape(&self) -> &'static str {
        match self {
            Self::Lost { .. } => "lost",
            Self::Duplicated { .. } => "duplicated",
            Self::Misplaced { .. } => "misplaced",
        }
    }

    /// Every place the item was found in, and how many there.
    pub(crate) fn found(&self) -> &[(Place, i64)] {
        match self {
            Self::Lost { found, .. }
            | Self::Duplicated { found, .. }
            | Self::Misplaced { found } => found,
        }
    }
}

/// Every stack of the world database at `path`, closed by its server. The ledger of each stack adds up to what it
/// holds, or this fails.
pub(crate) fn stored_stacks(path: &Path) -> Vec<StoredCount> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (stacks, owed, unbalanced) = runtime.block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .connect()
            .await
            .unwrap();
        let stacks: Vec<(String, i64, i64, i64)> =
            sqlx::query_as("SELECT type_name, quantity, owner_kind, owner_id FROM item")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        let owed: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT type_name, quantity, chunk FROM owed WHERE type_name IS NOT NULL",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let unbalanced: Vec<i64> = sqlx::query_scalar(
            "SELECT e.item_id FROM item_events e LEFT JOIN item i ON i.item_id = e.item_id \
             GROUP BY e.item_id HAVING sum(e.delta) <> coalesce(i.quantity, 0)",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();
        (stacks, owed, unbalanced)
    });
    assert!(
        unbalanced.is_empty(),
        "the ledger of the stacks {unbalanced:?} does not add up"
    );
    let stacks = stacks.into_iter().map(|(item, count, kind, id)| {
        let place = match kind {
            0 => Place::Player(id),
            1 => Place::Cell(id),
            2 => Place::Inside(id),
            3 => Place::Lying(id),
            4 => Place::Aside(id),
            _ => Place::Unknown(kind, id),
        };
        StoredCount { item, place, count }
    });
    let owed = owed.into_iter().map(|(item, count, chunk)| StoredCount {
        item,
        place: Place::Owed(chunk),
        count,
    });
    stacks.chain(owed).collect()
}

/// Has every `item` of the world database at `path`, closed by its server, lose `wear` uses in all: what would take as
/// many blocks to do in game. How many there were.
pub(crate) fn wear_out(path: &Path, item: &str, wear: u16) -> u64 {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .connect()
            .await
            .unwrap();
        let done = sqlx::query("UPDATE item SET wear = ? WHERE type_name = ?")
            .bind(i64::from(wear))
            .bind(item)
            .execute(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        done.rows_affected()
    })
}

/// What a closed world must hold of one item, once what was made and used on purpose is counted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Expected<'a> {
    pub(crate) item: &'a str,
    pub(crate) total: i64,
    /// Where all of them must be, if one place alone is right.
    pub(crate) place: Option<Place>,
}

/// What is wrong with the item `expected` speaks of.
pub(crate) fn faults(stored: &[StoredCount], expected: &Expected<'_>) -> Option<Fault> {
    let Expected { item, total, place } = *expected;
    let found: Vec<(Place, i64)> = (stored.iter())
        .filter(|stack| stack.item == item)
        .map(|stack| (stack.place, stack.count))
        .collect();
    let sum: i64 = found.iter().map(|(_, count)| count).sum();
    if sum < total {
        return Some(Fault::Lost {
            missing: total - sum,
            found,
        });
    }
    if sum > total {
        return Some(Fault::Duplicated {
            extra: sum - total,
            found,
        });
    }
    let place = place?;
    (found.iter().any(|(at, _)| *at != place)).then_some(Fault::Misplaced { found })
}

/// The check itself, on worlds that are wrong on purpose: one that finds nothing proves nothing of the others.
#[test]
fn a_duplicate_a_loss_and_a_wrong_owner_are_three_faults_and_a_transfer_is_none() {
    const ITEM: &str = "ns:item";
    let (a, b, cell) = (Place::Player(1), Place::Player(2), Place::Cell(9));
    let judge = |stacks: &[(&str, Place, i64)]| {
        let stored: Vec<StoredCount> = (stacks.iter())
            .map(|&(item, place, count)| StoredCount {
                item: item.to_owned(),
                place,
                count,
            })
            .collect();
        let expected = Expected {
            item: ITEM,
            total: 64,
            place: Some(a),
        };
        faults(&stored, &expected)
    };
    // All of it went to who took it, in one stack or two, whatever else there is.
    assert_eq!(judge(&[(ITEM, a, 64), ("ns:other", b, 3)]), None);
    assert_eq!(judge(&[(ITEM, a, 40), (ITEM, a, 24)]), None);
    assert_eq!(
        judge(&[(ITEM, a, 64), (ITEM, b, 64)]),
        Some(Fault::Duplicated {
            extra: 64,
            found: vec![(a, 64), (b, 64)],
        })
    );
    assert_eq!(
        judge(&[]),
        Some(Fault::Lost {
            missing: 64,
            found: Vec::new(),
        })
    );
    // As many as before, and still wrong.
    for wrong in [b, cell, Place::Lying(5), Place::Owed(5)] {
        assert_eq!(
            judge(&[(ITEM, wrong, 64)]),
            Some(Fault::Misplaced {
                found: vec![(wrong, 64)],
            })
        );
    }
}

/// Three of one thing make twelve of another: what was taken and gave nothing is a loss of what it was to give, and what
/// was made of nothing is a duplicate of what it was to take. Where they are is not asked.
#[test]
fn an_exchange_is_right_on_both_sides_or_it_is_a_fault() {
    let (a, cell) = (Place::Player(1), Place::Cell(9));
    let judge = |logs: i64, planks: i64| {
        let one = |item: &str, place, count| StoredCount {
            item: item.to_owned(),
            place,
            count,
        };
        let stored = [
            one("ns:log", a, logs),
            one("ns:planks", a, 1),
            one("ns:planks", cell, planks - 1),
        ];
        let expected = [("ns:log", 61), ("ns:planks", 12)];
        let expected = expected.map(|(item, total)| Expected {
            item,
            total,
            place: None,
        });
        (expected.iter())
            .find_map(|expected| Some((expected.item, faults(&stored, expected)?.shape())))
    };
    assert_eq!(judge(61, 12), None);
    assert_eq!(judge(61, 0), Some(("ns:planks", "lost")));
    assert_eq!(judge(64, 12), Some(("ns:log", "duplicated")));
}
