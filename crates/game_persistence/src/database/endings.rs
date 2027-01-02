//! Takes the realms that end out of the world (ADR 0109): a few rows in each request, each in one transaction, so that a tick
//! waits for none of it and a stop leaves nothing half done. What is next is read from the rows themselves:
//!
//! 1. a realm whose time has come is `ending` (`realm.state` 1): its name and its key are free for another, and what is owed
//!    of each type is worked out, once;
//! 2. its stacks go: that very one to who brought it, the others as they are owed ([`shares`]), the rest destroyed, each in
//!    `item_events`;
//! 3. its other rows go, a table after the other;
//! 4. its own goes, with its land if no other realm has it.
//!
//! The server asks for it once the realm is closed: nothing of it is in memory, and no tick writes a row of it.

use std::collections::BTreeMap;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::atomic::Ordering;

use game_protocol::PlayerId;
use sqlx::{Sqlite, Transaction};

use super::items::{apply, id, reserve_in};
use super::tick::now_ms;
use super::{Database, mod_data, rollback, shares};
use crate::chunk::time_to_db;
use crate::item::{
    LYING, MAX_WAITING_STACKS, WAITING, cells_of, item_id_from_db, owner_from_db, stacks_from,
};
use crate::{
    Brought, ChunkKey, ColumnKey, DbError, EndingStep, ItemOp, ItemOwner, ItemSlot, LeftRealms,
    NamedRealm, RealmId, Stack, WaitingStack, failpoints,
};

#[cfg(test)]
mod tests;

/// The stacks that one step takes out.
const STACKS_A_STEP: i64 = 128;

/// The rows of a realm beside its stacks and its own, by its range of chunks: each statement takes out those of a few chunks.
const OF_CHUNKS: [&str; 10] = [
    "DELETE FROM chunk WHERE key IN \
     (SELECT key FROM chunk WHERE key BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM chunk_edits WHERE chunk IN \
     (SELECT DISTINCT chunk FROM chunk_edits WHERE chunk BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM chunk_sky WHERE key IN \
     (SELECT key FROM chunk_sky WHERE key BETWEEN ?1 AND ?2 LIMIT 256)",
    "DELETE FROM timed_cell WHERE chunk IN \
     (SELECT DISTINCT chunk FROM timed_cell WHERE chunk BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM timed_chunk WHERE chunk IN \
     (SELECT chunk FROM timed_chunk WHERE chunk BETWEEN ?1 AND ?2 LIMIT 256)",
    "DELETE FROM cell_data WHERE chunk IN \
     (SELECT DISTINCT chunk FROM cell_data WHERE chunk BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM block_work WHERE chunk IN \
     (SELECT DISTINCT chunk FROM block_work WHERE chunk BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM block_fluid WHERE chunk IN \
     (SELECT DISTINCT chunk FROM block_fluid WHERE chunk BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM owed WHERE chunk IN \
     (SELECT DISTINCT chunk FROM owed WHERE chunk BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM creature WHERE creature_id IN \
     (SELECT creature_id FROM creature WHERE chunk BETWEEN ?1 AND ?2 LIMIT 128)",
];

/// Likewise, by its range of columns.
const OF_COLUMNS: [&str; 3] = [
    "DELETE FROM column_surface WHERE key IN \
     (SELECT key FROM column_surface WHERE key BETWEEN ?1 AND ?2 LIMIT 64)",
    "DELETE FROM creature_land WHERE piece IN \
     (SELECT DISTINCT piece FROM creature_land WHERE piece BETWEEN ?1 AND ?2 LIMIT 256)",
    "DELETE FROM creature_lack WHERE region IN \
     (SELECT DISTINCT region FROM creature_lack WHERE region BETWEEN ?1 AND ?2 LIMIT 256)",
];

/// The realm that ends.
struct Ending {
    realm: NamedRealm,
    brought: Brought,
}

/// A stack of it, held by no other.
struct Left {
    stack: Stack,
    name: String,
    /// Who brought that very one; else it is one of a number of items.
    bearer: Option<PlayerId>,
}

impl Database {
    /// `which` are left at the time `now` of the world's clock: each ends once it has lasted as long as it may, or `at_once`, its
    /// name and its key free for another from then on. One that is kept does not.
    pub(super) async fn leave_realms(
        &self,
        which: &LeftRealms,
        now: u64,
        at_once: bool,
    ) -> Result<(), DbError> {
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        // Nothing more is written of the items once the journal is halted: it ends at another run.
        let begins = at_once && !self.journal_halted.load(Ordering::Relaxed);
        match leave(&mut tx, which, (now, at_once), begins).await {
            Ok(()) => Ok(tx.commit().await?),
            Err(e) => {
                rollback(tx).await;
                Err(e)
            }
        }
    }

    /// One step more of the realm that ends, or the first of one whose time has come at `now`.
    pub(super) async fn end_realms(&self, now: u64) -> Result<EndingStep, DbError> {
        if self.journal_halted.load(Ordering::Relaxed) {
            return Err(DbError::JournalHalted);
        }
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match step(&mut tx, now).await {
            Ok(done) => {
                failpoints::point(failpoints::ENDING_BEFORE_COMMIT);
                tx.commit().await?;
                failpoints::point(failpoints::ENDING_COMMITTED);
                Ok(done)
            }
            Err(e) => {
                rollback(tx).await;
                Err(e)
            }
        }
    }

    /// All that is held for `player`, in the order it was put aside.
    pub(super) async fn waiting(&self, player: PlayerId) -> Result<Vec<WaitingStack>, DbError> {
        let mut tx = self.writer.begin().await?;
        let held = waiting_from(&mut tx, player, 0).await;
        rollback(tx).await;
        held
    }
}

/// The columns of a realm that ends, as [`Ending::of_row`] reads them.
type EndingRow = (i64, Option<String>, Option<String>, i64, i64);

impl Ending {
    fn of_row((number, name, key, brought, held_for): EndingRow) -> Result<Self, DbError> {
        let realm = NamedRealm::from_db((number, name, key))?;
        let brought = (u64::try_from(held_for).ok())
            .and_then(|ticks| Brought::from_columns((brought, ticks)))
            .ok_or_else(|| {
                DbError::corrupt("realm", format!("how the realm {number} ends is unknown"))
            })?;
        Ok(Self { realm, brought })
    }
}

async fn leave(
    tx: &mut Transaction<'static, Sqlite>,
    which: &LeftRealms,
    (now, at_once): (u64, bool),
    begins: bool,
) -> Result<(), DbError> {
    let left = match which {
        LeftRealms::Open => sqlx::query_as(
            "UPDATE realm SET ends_at = ?1 + CASE WHEN ?2 THEN 0 ELSE lasts END \
             WHERE ends_at IS NULL AND lasts IS NOT NULL AND state = 0 \
             RETURNING id, CASE WHEN length(CAST(name AS BLOB)) <= 64 THEN name END, \
             CASE WHEN length(CAST(key AS BLOB)) <= 64 THEN key END, brought, held_for",
        )
        .bind(time_to_db(now))
        .bind(at_once),
        LeftRealms::One(realm) => sqlx::query_as(
            "UPDATE realm SET ends_at = ?1 + CASE WHEN ?2 THEN 0 ELSE lasts END \
             WHERE id = ?3 AND lasts IS NOT NULL AND state = 0 \
             RETURNING id, CASE WHEN length(CAST(name AS BLOB)) <= 64 THEN name END, \
             CASE WHEN length(CAST(key AS BLOB)) <= 64 THEN key END, brought, held_for",
        )
        .bind(time_to_db(now))
        .bind(at_once)
        .bind(i64::from(realm.get())),
        LeftRealms::Named { name, key } => sqlx::query_as(
            "UPDATE realm SET ends_at = ?1 + CASE WHEN ?2 THEN 0 ELSE lasts END \
             WHERE name = ?3 AND key = ?4 AND ends_at IS NOT NULL AND state = 0 \
             RETURNING id, CASE WHEN length(CAST(name AS BLOB)) <= 64 THEN name END, \
             CASE WHEN length(CAST(key AS BLOB)) <= 64 THEN key END, brought, held_for",
        )
        .bind(time_to_db(now))
        .bind(at_once)
        .bind(name)
        .bind(key),
    };
    let left: Vec<EndingRow> = left.fetch_all(&mut **tx).await?;
    for row in left.into_iter().filter(|_| begins) {
        begin(tx, &Ending::of_row(row)?).await?;
    }
    Ok(())
}

async fn step(tx: &mut Transaction<'static, Sqlite>, now: u64) -> Result<EndingStep, DbError> {
    let Some((ending, begun)) = next(tx, now).await? else {
        return Ok(EndingStep::default());
    };
    if begun {
        return go_on(tx, ending, now).await;
    }
    begin(tx, &ending).await?;
    Ok(EndingStep {
        realm: Some(ending.realm),
        ..EndingStep::default()
    })
}

/// The realm that is ending, else the first whose time has come; and whether it is ending already.
async fn next(
    tx: &mut Transaction<'static, Sqlite>,
    now: u64,
) -> Result<Option<(Ending, bool)>, DbError> {
    let row: Option<(i64, Option<String>, Option<String>, i64, i64, bool)> = sqlx::query_as(
        "SELECT id, CASE WHEN length(CAST(name AS BLOB)) <= 64 THEN name END, \
         CASE WHEN length(CAST(key AS BLOB)) <= 64 THEN key END, brought, held_for, state = 1 \
         FROM realm WHERE id = coalesce((SELECT min(id) FROM realm WHERE state = 1), \
         (SELECT id FROM realm WHERE state = 0 AND ends_at <= ?1 ORDER BY ends_at, id LIMIT 1))",
    )
    .bind(time_to_db(now))
    .fetch_optional(&mut **tx)
    .await?;
    let Some((number, name, key, brought, held_for, begun)) = row else {
        return Ok(None);
    };
    Ok(Some((
        Ending::of_row((number, name, key, brought, held_for))?,
        begun,
    )))
}

/// It ends from now on, and what it owes to each is known: whatever is taken out of it after, by this alone.
async fn begin(tx: &mut Transaction<'static, Sqlite>, ending: &Ending) -> Result<(), DbError> {
    let realm = ending.realm.id;
    let number = i64::from(realm.get());
    sqlx::query("UPDATE realm SET state = 1 WHERE id = ?1 AND state = 0")
        .bind(number)
        .execute(&mut **tx)
        .await?;
    let brought: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT type_name, player, brought FROM realm_share WHERE realm = ?1 \
         ORDER BY type_name, player",
    )
    .bind(number)
    .fetch_all(&mut **tx)
    .await?;
    if brought.is_empty() {
        return Ok(());
    }
    let left = left_in(tx, realm).await?;
    for of_type in brought.chunk_by(|(one, ..), (other, ..)| one == other) {
        let Some((name, ..)) = of_type.first() else {
            continue;
        };
        let left = left.get(name).copied().unwrap_or_default();
        let counts: Vec<i64> = of_type.iter().map(|&(.., count)| count).collect();
        for ((_, player, _), due) in of_type.iter().zip(shares::shared(&counts, left)) {
            sqlx::query(
                "UPDATE realm_share SET due = ?4 \
                 WHERE realm = ?1 AND type_name = ?2 AND player = ?3",
            )
            .bind(number)
            .bind(name)
            .bind(player)
            .bind(due)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// How many items of each type are left in `realm`, but for the stacks that are somebody's as they are.
async fn left_in(
    tx: &mut Transaction<'static, Sqlite>,
    realm: RealmId,
) -> Result<BTreeMap<String, i64>, DbError> {
    let mut left = BTreeMap::new();
    for (kind, (first, last)) in owners(realm) {
        let there: Vec<(String, i64)> = sqlx::query_as(
            "SELECT type_name, sum(quantity) FROM item \
             WHERE owner_kind = ?1 AND owner_id BETWEEN ?2 AND ?3 \
             AND NOT EXISTS (SELECT 1 FROM realm_bearer WHERE item_id = item.item_id) \
             GROUP BY type_name",
        )
        .bind(kind)
        .bind(first)
        .bind(last)
        .fetch_all(&mut **tx)
        .await?;
        for (name, count) in there {
            *left.entry(name).or_default() += count;
        }
    }
    Ok(left)
}

/// The owners of the stacks of `realm` that are in no other: its containers, and its ground.
fn owners(realm: RealmId) -> [(i64, (i64, i64)); 2] {
    [(1, cells_of(realm)), (LYING, ChunkKey::range(realm))]
}

async fn go_on(
    tx: &mut Transaction<'static, Sqlite>,
    ending: Ending,
    now: u64,
) -> Result<EndingStep, DbError> {
    let realm = ending.realm.id;
    let mut step = EndingStep::default();
    for of in owners(realm) {
        let left = some_left(tx, of).await?;
        if left.is_empty() {
            continue;
        }
        let mut given = Vec::new();
        for left in left {
            settle(tx, &ending, (left, now), &mut given).await?;
        }
        given.sort_unstable();
        for of_one in given.chunk_by(|(one, _), (other, _)| one == other) {
            if let Some(&(player, first)) = of_one.first() {
                let held = waiting_from(tx, player, first).await?;
                step.waits
                    .extend(held.into_iter().map(|held| (player, held)));
            }
        }
        step.realm = Some(ending.realm);
        return Ok(step);
    }
    let swept = sweep(tx, &OF_CHUNKS, ChunkKey::range(realm)).await?
        || sweep(tx, &OF_COLUMNS, ColumnKey::range(realm)).await?;
    if !swept {
        forget(tx, realm).await?;
        step.ended = true;
    }
    step.realm = Some(ending.realm);
    Ok(step)
}

/// Some of the stacks that the owners `kind`, from `first` to `last`, have.
async fn some_left(
    tx: &mut Transaction<'static, Sqlite>,
    (kind, (first, last)): (i64, (i64, i64)),
) -> Result<Vec<Left>, DbError> {
    type Row = (i64, i64, i64, i64, String, Option<i64>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT item.item_id, owner_id, slot, quantity, type_name, \
         realm_bearer.player \
         FROM item LEFT JOIN realm_bearer ON realm_bearer.item_id = item.item_id \
         WHERE owner_kind = ?1 AND owner_id BETWEEN ?2 AND ?3 \
         ORDER BY owner_id, slot LIMIT ?4",
    )
    .bind(kind)
    .bind(first)
    .bind(last)
    .bind(STACKS_A_STEP)
    .fetch_all(&mut **tx)
    .await?;
    (rows.into_iter())
        .map(|(item, owner, slot, quantity, name, bearer)| {
            let wrong = || DbError::corrupt("item", format!("item {item}: no such stack"));
            Ok(Left {
                stack: Stack {
                    item: item_id_from_db("item", item)?,
                    at: ItemSlot {
                        owner: owner_from_db(kind, owner)?,
                        slot: u16::try_from(slot).map_err(|_| wrong())?,
                    },
                    quantity: (u16::try_from(quantity).ok())
                        .and_then(NonZeroU16::new)
                        .ok_or_else(wrong)?,
                },
                name,
                bearer: bearer.map(player_from_db).transpose()?,
            })
        })
        .collect()
}

/// A stack of the realm goes to who is owed it, whole or in parts, and what nobody is owed goes with the realm. `given` is told who was
/// given something, and in which slot of what is held.
async fn settle(
    tx: &mut Transaction<'static, Sqlite>,
    ending: &Ending,
    (left, now): (Left, u64),
    given: &mut Vec<(PlayerId, u16)>,
) -> Result<(), DbError> {
    let (ticks, by_itself) = match ending.brought {
        Brought::Destroyed => return destroy(tx, left.stack).await,
        Brought::Held { ticks } => (ticks, false),
        Brought::GivenBack { ticks } => (ticks, true),
    };
    let hold = Hold {
        realm: &ending.realm.name,
        until: now.saturating_add(ticks),
        by_itself,
    };
    let mut stack = left.stack;
    if let Some(bearer) = left.bearer {
        return match hold.keep(tx, bearer, (stack, None)).await? {
            Some(slot) => {
                given.push((bearer, slot));
                Ok(())
            }
            None => destroy(tx, stack).await,
        };
    }
    let number = i64::from(ending.realm.id.get());
    let owed: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT player, due FROM realm_share \
         WHERE realm = ?1 AND type_name = ?2 AND due > 0 ORDER BY player",
    )
    .bind(number)
    .bind(&left.name)
    .fetch_all(&mut **tx)
    .await?;
    for (player, due) in owed {
        let due = u16::try_from(due).unwrap_or(u16::MAX);
        let Some(part) = NonZeroU16::new(due.min(stack.quantity.get())) else {
            continue;
        };
        let whole = part == stack.quantity;
        let whose = player_from_db(player)?;
        let kept = hold
            .keep(tx, whose, (stack, (!whole).then_some(part)))
            .await?;
        let Some(slot) = kept else {
            continue;
        };
        given.push((whose, slot));
        sqlx::query(
            "UPDATE realm_share SET due = due - ?4 \
             WHERE realm = ?1 AND type_name = ?2 AND player = ?3",
        )
        .bind(number)
        .bind(&left.name)
        .bind(player)
        .bind(i64::from(part.get()))
        .execute(&mut **tx)
        .await?;
        match NonZeroU16::new(stack.quantity.get() - part.get()) {
            Some(rest) => stack.quantity = rest,
            None => return Ok(()),
        }
    }
    destroy(tx, stack).await
}

/// How what is left in a realm is held.
struct Hold<'a> {
    realm: &'a str,
    until: u64,
    by_itself: bool,
}

impl Hold<'_> {
    /// Keeps `stack` for `player`, or `part` of it, not all: in which slot of what is held for them; `None`, and nothing done, when
    /// they have as many as may be.
    async fn keep(
        &self,
        tx: &mut Transaction<'static, Sqlite>,
        player: PlayerId,
        (stack, part): (Stack, Option<NonZeroU16>),
    ) -> Result<Option<u16>, DbError> {
        let last: Option<i64> = sqlx::query_scalar(
            "SELECT max(slot) FROM item WHERE owner_kind = ?1 AND owner_id = ?2",
        )
        .bind(WAITING)
        .bind(i64::from(player.get()))
        .fetch_one(&mut **tx)
        .await?;
        let Ok(slot) = u16::try_from(last.map_or(0, |last| last.saturating_add(1))) else {
            tracing::warn!(
                player_id = player.get(),
                "world database: more stacks are held for a player than may be: what a realm owes them goes with it"
            );
            return Ok(None);
        };
        let to = ItemSlot {
            owner: ItemOwner::Waiting(player),
            slot,
        };
        let (kept, op) = match part {
            None => (stack.item, ItemOp::Move { from: stack, to }),
            Some(count) => {
                let into = reserve_in(tx, NonZeroU32::MIN).await?;
                let from = stack;
                (
                    into,
                    ItemOp::Split {
                        from,
                        count,
                        into,
                        to,
                    },
                )
            }
        };
        apply(tx, &op, now_ms()).await?;
        sqlx::query("INSERT INTO waiting (item_id, realm, until, given) VALUES (?1, ?2, ?3, ?4)")
            .bind(id(kept)?)
            .bind(self.realm)
            .bind(time_to_db(self.until))
            .bind(self.by_itself)
            .execute(&mut **tx)
            .await?;
        // It is theirs by now: whose it was there says nothing more.
        sqlx::query("DELETE FROM realm_bearer WHERE item_id = ?1")
            .bind(id(kept)?)
            .execute(&mut **tx)
            .await?;
        Ok(Some(slot))
    }
}

/// The stack goes, with those it holds.
async fn destroy(tx: &mut Transaction<'static, Sqlite>, stack: Stack) -> Result<(), DbError> {
    let inside: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT item_id, slot, quantity FROM item WHERE owner_kind = 2 AND owner_id = ?1",
    )
    .bind(id(stack.item)?)
    .fetch_all(&mut **tx)
    .await?;
    for (item, slot, quantity) in inside {
        let wrong = || DbError::corrupt("item", format!("item {item}: no such stack"));
        let quantity = (u16::try_from(quantity).ok())
            .and_then(NonZeroU16::new)
            .ok_or_else(wrong)?;
        let from = Stack {
            item: item_id_from_db("item", item)?,
            at: ItemSlot {
                owner: ItemOwner::Item(stack.item),
                slot: u16::try_from(slot).map_err(|_| wrong())?,
            },
            quantity,
        };
        let gone = ItemOp::Destroy {
            from,
            count: quantity,
        };
        apply(tx, &gone, now_ms()).await?;
    }
    let gone = ItemOp::Destroy {
        from: stack,
        count: stack.quantity,
    };
    apply(tx, &gone, now_ms()).await
}

/// Takes out some of the rows from `first` to `last` of the first table that has any: whether one had.
async fn sweep(
    tx: &mut Transaction<'static, Sqlite>,
    statements: &[&'static str],
    (first, last): (i64, i64),
) -> Result<bool, DbError> {
    for &statement in statements {
        let done = sqlx::query(statement)
            .bind(first)
            .bind(last)
            .execute(&mut **tx)
            .await?;
        if done.rows_affected() > 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The areas mods protect in `realm`, its row, those that go with it (`ON DELETE CASCADE`), and its land if it was its alone.
async fn forget(tx: &mut Transaction<'static, Sqlite>, realm: RealmId) -> Result<(), DbError> {
    mod_data::forget_areas(tx, realm).await?;
    let land: i64 = sqlx::query_scalar("DELETE FROM realm WHERE id = ?1 RETURNING land")
        .bind(i64::from(realm.get()))
        .fetch_one(&mut **tx)
        .await?;
    sqlx::query(
        "DELETE FROM realm_land WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM realm WHERE land = ?1)",
    )
    .bind(land)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// What is held for `player` from the slot `first` on.
async fn waiting_from(
    tx: &mut Transaction<'static, Sqlite>,
    player: PlayerId,
    first: u16,
) -> Result<Vec<WaitingStack>, DbError> {
    let owner = ItemOwner::Waiting(player).columns();
    let stacks = stacks_from(tx, owner, first, MAX_WAITING_STACKS).await?;
    let mut held = Vec::with_capacity(stacks.len());
    for stack in stacks {
        let wrong = || {
            let item = stack.item.get();
            DbError::corrupt("waiting", format!("item {item}: not until when it is held"))
        };
        let row: Option<(Option<String>, i64, bool)> = sqlx::query_as(
            "SELECT CASE WHEN length(CAST(realm AS BLOB)) <= 64 THEN realm END, until, given \
             FROM waiting WHERE item_id = ?1",
        )
        .bind(id(stack.item)?)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((Some(realm), until, given)) = row else {
            return Err(wrong());
        };
        let until = u64::try_from(until).map_err(|_| wrong())?;
        held.push(WaitingStack {
            stack,
            realm,
            until,
            given,
        });
    }
    Ok(held)
}

fn player_from_db(raw: i64) -> Result<PlayerId, DbError> {
    (u32::try_from(raw).ok())
        .and_then(PlayerId::new)
        .ok_or_else(|| DbError::corrupt("realm_share", format!("{raw} is the number of no player")))
}
