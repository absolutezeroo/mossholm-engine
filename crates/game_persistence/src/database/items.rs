//! Items in a tick's transaction (ADR 0024): the operations checked before anything is
//! written, then applied in order, each statement finding the stacks as the server holds them
//! (one row affected, else the tick fails and the journal halts) and adding to `item_events`; and
//! the blocks of ids.

use std::collections::BTreeSet;
use std::num::{NonZeroU16, NonZeroU32};

use game_protocol::ItemId;
use sqlx::sqlite::SqliteQueryResult;
use sqlx::{Sqlite, SqlitePool, Transaction};

use super::rollback;
use crate::item::{
    ItemOp, ItemOwner, ItemSlot, LYING, LyingWrite, OwedChunk, OwedGive, OwedRow, OwedWhat, Stack,
    item_id_from_db, place_to_db,
};
use crate::{ChunkKey, DbError, MAX_ITEM_NAME_LEN, MAX_STACK_DATA_LEN, RealmId, TickBatch};

#[cfg(test)]
mod tests;

/// Where a swapped stack waits for the other to leave its slot (`item.slot`).
const PARKED: i64 = -1;

/// Every operation of the batch is one a server could mean.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    if let Some(fault) = batch.items.iter().find_map(ItemOp::fault) {
        return Err(DbError::InvalidBatch(format!("item operation: {fault}")));
    }
    let mut chunks = BTreeSet::new();
    for owed in &batch.owed {
        let fault = if chunks.insert(owed.chunk) {
            owed.list.iter().find_map(OwedGive::fault)
        } else {
            Some("two lists in one tick")
        };
        if let Some(fault) = fault {
            return Err(DbError::InvalidBatch(format!(
                "what blocks are to leave in chunk {:?}: {fault}",
                owed.chunk.pos()
            )));
        }
    }
    Ok(())
}

/// The tick's item operations, in the order the server applied them.
pub(super) async fn write(
    tx: &mut Transaction<'static, Sqlite>,
    ops: &[ItemOp],
    now_ms: i64,
) -> Result<(), DbError> {
    for op in ops {
        apply(tx, op, now_ms).await?;
    }
    Ok(())
}

/// Where the stacks that lie in the world at the end of the tick are, once its operations are done.
pub(super) async fn write_lying(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[LyingWrite],
) -> Result<(), DbError> {
    for write in writes {
        let (x, y, z, left, gathered) = place_to_db(write.place);
        sqlx::query(
            "INSERT INTO lying (item_id, x, y, z, ticks_left, gathered) \
             SELECT item_id, ?2, ?3, ?4, ?5, ?8 FROM item WHERE item_id = ?1 AND owner_kind = ?6 \
             AND owner_id = ?7 \
             ON CONFLICT (item_id) DO UPDATE SET x = excluded.x, y = excluded.y, \
             z = excluded.z, ticks_left = excluded.ticks_left, gathered = excluded.gathered",
        )
        .bind(id(write.item)?)
        .bind(x)
        .bind(y)
        .bind(z)
        .bind(left)
        .bind(LYING)
        .bind(write.chunk.get())
        .bind(gathered)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// What blocks are to leave still in each of these chunks, in place of what was written of it.
pub(super) async fn write_owed(
    tx: &mut Transaction<'static, Sqlite>,
    chunks: &[OwedChunk],
) -> Result<(), DbError> {
    for owed in chunks {
        sqlx::query("DELETE FROM owed WHERE chunk = ?1")
            .bind(owed.chunk.get())
            .execute(&mut **tx)
            .await?;
        for (place, give) in (0_i64..).zip(&owed.list) {
            let (name, quantity, data) = match &give.what {
                OwedWhat::Container => (None, 0, None),
                OwedWhat::Items { name, count, data } => {
                    (Some(name.as_str()), i64::from(count.get()), data.as_deref())
                }
            };
            sqlx::query(
                "INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .bind(owed.chunk.get())
            .bind(place)
            .bind(i64::try_from(give.local.index()).unwrap_or(i64::MAX))
            .bind(name)
            .bind(quantity)
            .bind(data)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// What blocks are to leave still, by chunk. A row that no server writes is left out and said: never a reason
/// to refuse the world.
pub(super) async fn owed(writer: &SqlitePool, realm: RealmId) -> Result<Vec<OwedChunk>, DbError> {
    let (first, last) = ChunkKey::range(realm);
    // The name and the data each after whether there is one: none longer than a server writes is read.
    type Row = (i64, i64, bool, Option<String>, i64, bool, Option<Vec<u8>>);
    let most = |len: usize| i64::try_from(len).unwrap_or(i64::MAX);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT chunk, local, type_name IS NOT NULL, \
         CASE WHEN length(CAST(type_name AS BLOB)) <= ?1 THEN type_name END, quantity, \
         data IS NOT NULL, CASE WHEN length(data) <= ?2 THEN data END \
         FROM owed WHERE chunk BETWEEN ?3 AND ?4 ORDER BY chunk, place",
    )
    .bind(most(MAX_ITEM_NAME_LEN))
    .bind(most(MAX_STACK_DATA_LEN))
    .bind(first)
    .bind(last)
    .fetch_all(writer)
    .await?;
    let mut chunks: Vec<OwedChunk> = Vec::new();
    let mut unreadable = 0_usize;
    for (chunk, local, named, name, quantity, carries, data) in rows {
        let whole = named == name.is_some() && carries == data.is_some();
        let row: OwedRow = (local, name, quantity, data);
        let give = OwedGive::from_row(row).filter(|_| whole);
        let (Some(chunk), Some(give)) = (ChunkKey::from_raw(chunk), give) else {
            unreadable += 1;
            continue;
        };
        match chunks.last_mut().filter(|last| last.chunk == chunk) {
            Some(last) => last.list.push(give),
            None => chunks.push(OwedChunk {
                chunk,
                list: vec![give],
            }),
        }
    }
    if unreadable > 0 {
        tracing::warn!(
            unreadable,
            "world database: items that blocks were to leave cannot be read: they are lost"
        );
    }
    Ok(chunks)
}

/// The chunks of `realm` where stacks lie. A key that is no chunk of the world is left out: nobody ever goes there.
pub(super) async fn lying_chunks(
    writer: &SqlitePool,
    realm: RealmId,
) -> Result<Vec<ChunkKey>, DbError> {
    let (first, last) = ChunkKey::range(realm);
    let keys: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT owner_id FROM item WHERE owner_kind = ?1 AND owner_id BETWEEN ?2 AND ?3",
    )
    .bind(LYING)
    .bind(first)
    .bind(last)
    .fetch_all(writer)
    .await?;
    Ok(keys.into_iter().filter_map(ChunkKey::from_raw).collect())
}

async fn apply(
    tx: &mut Transaction<'static, Sqlite>,
    op: &ItemOp,
    now_ms: i64,
) -> Result<(), DbError> {
    let code = op.code();
    let event = |item, delta: i64, quantity: u16, at, makes| Event {
        now_ms,
        code,
        item,
        delta,
        quantity,
        at,
        makes,
    };
    match *op {
        ItemOp::Create {
            ref stack,
            ref name,
        } => {
            create(tx, *stack, name).await?;
            let held = stack.quantity.get();
            record(tx, event(stack.item, held.into(), held, stack.at, true)).await
        }
        ItemOp::Destroy { from, count } => {
            let left = take(tx, from, count).await?;
            let taken = -i64::from(count.get());
            record(tx, event(from.item, taken, left, from.at, false)).await
        }
        ItemOp::Move { from, to } => {
            place(tx, from, i64::from(from.at.slot), to.owner, to.slot.into()).await?;
            record(tx, event(from.item, 0, from.quantity.get(), to, false)).await
        }
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => {
            // The new stack first: it takes its type from the one it leaves.
            split_off(tx, from, count, into, to).await?;
            let left = take(tx, from, count).await?;
            let moved = count.get();
            record(tx, event(into, moved.into(), moved, to, true)).await?;
            record(
                tx,
                event(from.item, -i64::from(moved), left, from.at, false),
            )
            .await
        }
        ItemOp::Add { into, count } => {
            let held = grow(tx, into, count, into.item).await?;
            record(
                tx,
                event(into.item, count.get().into(), held, into.at, false),
            )
            .await
        }
        ItemOp::Merge { from, into, count } => {
            let held = grow(tx, into, count, from.item).await?;
            let left = take(tx, from, count).await?;
            let moved = i64::from(count.get());
            record(tx, event(into.item, moved, held, into.at, false)).await?;
            record(tx, event(from.item, -moved, left, from.at, false)).await
        }
        ItemOp::Swap { a, b } => {
            swap(tx, a, b).await?;
            record(tx, event(a.item, 0, a.quantity.get(), b.at, false)).await?;
            record(tx, event(b.item, 0, b.quantity.get(), a.at, false)).await
        }
        ItemOp::Wear { from, wear, by } => {
            wear_out(tx, from, (wear, by)).await?;
            record(tx, event(from.item, 0, from.quantity.get(), from.at, false)).await
        }
        ItemOp::SetData { from, ref data } => {
            set_data(tx, from, data.as_deref()).await?;
            record(tx, event(from.item, 0, from.quantity.get(), from.at, false)).await
        }
        ItemOp::Turn {
            from,
            wear,
            ref name,
        } => {
            turn(tx, from, wear, name).await?;
            // With its type, which is no longer the one its first row says.
            record(tx, event(from.item, 0, from.quantity.get(), from.at, true)).await
        }
        ItemOp::Mend { from, wear, to } => {
            mend(tx, from, (wear, to)).await?;
            record(tx, event(from.item, 0, from.quantity.get(), from.at, false)).await
        }
    }
}

/// One row of the ledger: what an operation did to one stack.
struct Event {
    now_ms: i64,
    code: i64,
    item: ItemId,
    delta: i64,
    /// What the stack holds after.
    quantity: u16,
    at: ItemSlot,
    /// The row that makes the stack, or turns it into another type, also says its type.
    makes: bool,
}

async fn record(tx: &mut Transaction<'static, Sqlite>, event: Event) -> Result<(), DbError> {
    let (owner_kind, owner_id) = event.at.owner.columns();
    sqlx::query(
        "INSERT INTO item_events \
         (at_ms, op, item_id, delta, quantity, owner_kind, owner_id, slot, type_name) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
         CASE WHEN ?9 THEN (SELECT type_name FROM item WHERE item_id = ?3) END)",
    )
    .bind(event.now_ms)
    .bind(event.code)
    .bind(id(event.item)?)
    .bind(event.delta)
    .bind(i64::from(event.quantity))
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(event.at.slot))
    .bind(event.makes)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// A new stack: its id reserved and never used, its owner there, its slot free (the `UNIQUE`).
async fn create(
    tx: &mut Transaction<'static, Sqlite>,
    stack: Stack,
    name: &str,
) -> Result<(), DbError> {
    let (owner_kind, owner_id) = stack.at.owner.columns();
    let done = sqlx::query(
        "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot) \
         SELECT ?1, ?2, ?3, ?4, ?5, ?6 \
         WHERE ?1 < (SELECT next FROM id_blocks WHERE name = 'item') \
         AND NOT EXISTS (SELECT 1 FROM item_events WHERE item_id = ?1) \
         AND (?4 <> 0 OR EXISTS (SELECT 1 FROM player WHERE id = ?5)) \
         AND (?4 <> 2 OR EXISTS (SELECT 1 FROM item WHERE item_id = ?5 AND owner_kind <> 2))",
    )
    .bind(id(stack.item)?)
    .bind(name)
    .bind(i64::from(stack.quantity.get()))
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(stack.at.slot))
    .execute(&mut **tx)
    .await?;
    one(&done, stack.item)
}

/// The new stack of a split, of the type of `from` as the server holds it.
async fn split_off(
    tx: &mut Transaction<'static, Sqlite>,
    from: Stack,
    count: NonZeroU16,
    into: ItemId,
    to: ItemSlot,
) -> Result<(), DbError> {
    let (from_kind, from_owner) = from.at.owner.columns();
    let (to_kind, to_owner) = to.owner.columns();
    let done = sqlx::query(
        "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot, wear, data) \
         SELECT ?1, type_name, ?2, ?3, ?4, ?5, wear, data FROM item \
         WHERE item_id = ?6 AND owner_kind = ?7 AND owner_id = ?8 AND slot = ?9 \
         AND quantity = ?10 \
         AND ?1 < (SELECT next FROM id_blocks WHERE name = 'item') \
         AND NOT EXISTS (SELECT 1 FROM item_events WHERE item_id = ?1) \
         AND (?3 <> 0 OR EXISTS (SELECT 1 FROM player WHERE id = ?4)) \
         AND (?3 <> 2 OR EXISTS (SELECT 1 FROM item WHERE item_id = ?4 AND owner_kind <> 2))",
    )
    .bind(id(into)?)
    .bind(i64::from(count.get()))
    .bind(to_kind)
    .bind(to_owner)
    .bind(i64::from(to.slot))
    .bind(id(from.item)?)
    .bind(from_kind)
    .bind(from_owner)
    .bind(i64::from(from.at.slot))
    .bind(i64::from(from.quantity.get()))
    .execute(&mut **tx)
    .await?;
    one(&done, into)
}

/// Takes `count` from `from`, deleting its row when that is all of it; what is left. A stack that
/// holds stacks is never deleted.
async fn take(
    tx: &mut Transaction<'static, Sqlite>,
    from: Stack,
    count: NonZeroU16,
) -> Result<u16, DbError> {
    let Some(left) = from.quantity.get().checked_sub(count.get()) else {
        return Err(DbError::InvalidBatch(
            "item operation: more taken than the stack holds".to_owned(),
        ));
    };
    let (owner_kind, owner_id) = from.at.owner.columns();
    let statement = if left == 0 {
        sqlx::query(
            "DELETE FROM item WHERE item_id = ?1 AND owner_kind = ?2 AND owner_id = ?3 \
             AND slot = ?4 AND quantity = ?5 \
             AND NOT EXISTS (SELECT 1 FROM item WHERE owner_kind = 2 AND owner_id = ?1)",
        )
    } else {
        sqlx::query(
            "UPDATE item SET quantity = ?6 WHERE item_id = ?1 AND owner_kind = ?2 \
             AND owner_id = ?3 AND slot = ?4 AND quantity = ?5",
        )
    };
    let statement = statement
        .bind(id(from.item)?)
        .bind(owner_kind)
        .bind(owner_id)
        .bind(i64::from(from.at.slot))
        .bind(i64::from(from.quantity.get()));
    let done = if left == 0 {
        statement
    } else {
        statement.bind(i64::from(left))
    }
    .execute(&mut **tx)
    .await?;
    one(&done, from.item)?;
    Ok(left)
}

/// Adds `count` to `into`, only if `from` is of its type and carries the same data; what it holds
/// then.
async fn grow(
    tx: &mut Transaction<'static, Sqlite>,
    into: Stack,
    count: NonZeroU16,
    from: ItemId,
) -> Result<u16, DbError> {
    let Some(held) = into.quantity.get().checked_add(count.get()) else {
        return Err(DbError::InvalidBatch(
            "item operation: a stack past what it can count".to_owned(),
        ));
    };
    let (owner_kind, owner_id) = into.at.owner.columns();
    let done = sqlx::query(
        "UPDATE item SET quantity = ?6 WHERE item_id = ?1 AND owner_kind = ?2 \
         AND owner_id = ?3 AND slot = ?4 AND quantity = ?5 \
         AND type_name = (SELECT type_name FROM item WHERE item_id = ?7) \
         AND data IS (SELECT data FROM item WHERE item_id = ?7)",
    )
    .bind(id(into.item)?)
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(into.at.slot))
    .bind(i64::from(into.quantity.get()))
    .bind(i64::from(held))
    .bind(id(from)?)
    .execute(&mut **tx)
    .await?;
    one(&done, into.item)?;
    Ok(held)
}

/// `by` uses more of the tool `from`, found with `wear` uses.
async fn wear_out(
    tx: &mut Transaction<'static, Sqlite>,
    from: Stack,
    (wear, by): (u16, NonZeroU16),
) -> Result<(), DbError> {
    let (owner_kind, owner_id) = from.at.owner.columns();
    let done = sqlx::query(
        "UPDATE item SET wear = wear + ?7 WHERE item_id = ?1 AND owner_kind = ?2 \
         AND owner_id = ?3 AND slot = ?4 AND quantity = ?5 AND wear = ?6",
    )
    .bind(id(from.item)?)
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(from.at.slot))
    .bind(i64::from(from.quantity.get()))
    .bind(i64::from(wear))
    .bind(i64::from(by.get()))
    .execute(&mut **tx)
    .await?;
    one(&done, from.item)
}

/// The tool `from`, found with `wear` uses, has `to` from now on.
async fn mend(
    tx: &mut Transaction<'static, Sqlite>,
    from: Stack,
    (wear, to): (u16, u16),
) -> Result<(), DbError> {
    let (owner_kind, owner_id) = from.at.owner.columns();
    let done = sqlx::query(
        "UPDATE item SET wear = ?7 WHERE item_id = ?1 AND owner_kind = ?2 \
         AND owner_id = ?3 AND slot = ?4 AND quantity = ?5 AND wear = ?6",
    )
    .bind(id(from.item)?)
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(from.at.slot))
    .bind(i64::from(from.quantity.get()))
    .bind(i64::from(wear))
    .bind(i64::from(to))
    .execute(&mut **tx)
    .await?;
    one(&done, from.item)
}

/// `from`, found with `wear` uses, is of the type `name` from now on, unworn.
async fn turn(
    tx: &mut Transaction<'static, Sqlite>,
    from: Stack,
    wear: u16,
    name: &str,
) -> Result<(), DbError> {
    let (owner_kind, owner_id) = from.at.owner.columns();
    let done = sqlx::query(
        "UPDATE item SET type_name = ?7, wear = 0 WHERE item_id = ?1 AND owner_kind = ?2 \
         AND owner_id = ?3 AND slot = ?4 AND quantity = ?5 AND wear = ?6",
    )
    .bind(id(from.item)?)
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(from.at.slot))
    .bind(i64::from(from.quantity.get()))
    .bind(i64::from(wear))
    .bind(name)
    .execute(&mut **tx)
    .await?;
    one(&done, from.item)
}

/// The data of `from`, replaced by `data`.
async fn set_data(
    tx: &mut Transaction<'static, Sqlite>,
    from: Stack,
    data: Option<&[u8]>,
) -> Result<(), DbError> {
    let (owner_kind, owner_id) = from.at.owner.columns();
    let done = sqlx::query(
        "UPDATE item SET data = ?6 WHERE item_id = ?1 AND owner_kind = ?2 \
         AND owner_id = ?3 AND slot = ?4 AND quantity = ?5",
    )
    .bind(id(from.item)?)
    .bind(owner_kind)
    .bind(owner_id)
    .bind(i64::from(from.at.slot))
    .bind(i64::from(from.quantity.get()))
    .bind(data)
    .execute(&mut **tx)
    .await?;
    one(&done, from.item)
}

/// Two stacks exchange their places: `a` waits aside while `b` takes its slot, since a slot
/// never holds two, not even inside a transaction.
async fn swap(tx: &mut Transaction<'static, Sqlite>, a: Stack, b: Stack) -> Result<(), DbError> {
    place(tx, a, a.at.slot.into(), a.at.owner, PARKED).await?;
    place(tx, b, b.at.slot.into(), a.at.owner, a.at.slot.into()).await?;
    place(tx, a, PARKED, b.at.owner, b.at.slot.into()).await
}

/// Moves `stack`, found at slot `found` of its owner, to `slot` of `owner`.
async fn place(
    tx: &mut Transaction<'static, Sqlite>,
    stack: Stack,
    found: i64,
    owner: ItemOwner,
    slot: i64,
) -> Result<(), DbError> {
    let (from_kind, from_owner) = stack.at.owner.columns();
    let (to_kind, to_owner) = owner.columns();
    let done = sqlx::query(
        "UPDATE item SET owner_kind = ?6, owner_id = ?7, slot = ?8 \
         WHERE item_id = ?1 AND owner_kind = ?2 AND owner_id = ?3 AND slot = ?4 \
         AND quantity = ?5 \
         AND (?6 <> 0 OR EXISTS (SELECT 1 FROM player WHERE id = ?7)) \
         AND (?6 <> 2 OR (?7 <> ?1 \
         AND EXISTS (SELECT 1 FROM item WHERE item_id = ?7 AND owner_kind <> 2) \
         AND NOT EXISTS (SELECT 1 FROM item WHERE owner_kind = 2 AND owner_id = ?1)))",
    )
    .bind(id(stack.item)?)
    .bind(from_kind)
    .bind(from_owner)
    .bind(found)
    .bind(i64::from(stack.quantity.get()))
    .bind(to_kind)
    .bind(to_owner)
    .bind(slot)
    .execute(&mut **tx)
    .await?;
    one(&done, stack.item)?;
    // Picked up: it lies nowhere any more.
    if from_kind == LYING && to_kind != LYING {
        sqlx::query("DELETE FROM lying WHERE item_id = ?1")
            .bind(id(stack.item)?)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// `item` as its column. The ids of a block end at `i64::MAX`, the column's.
fn id(item: ItemId) -> Result<i64, DbError> {
    i64::try_from(item.get())
        .map_err(|_| DbError::InvalidBatch(format!("item id {} past what is stored", item.get())))
}

/// The statement found its stack.
fn one(done: &SqliteQueryResult, item: ItemId) -> Result<(), DbError> {
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(DbError::ItemDiverged { item })
    }
}

/// Reserves the next `count` item ids and answers the first: committed before any of them is
/// used, so none is ever given twice.
pub(super) async fn reserve(writer: &SqlitePool, count: NonZeroU32) -> Result<ItemId, DbError> {
    let mut tx = writer.begin_with("BEGIN IMMEDIATE").await?;
    match reserve_in(&mut tx, count).await {
        Ok(first) => {
            tx.commit().await?;
            Ok(first)
        }
        Err(e) => {
            rollback(tx).await;
            Err(e)
        }
    }
}

async fn reserve_in(
    tx: &mut Transaction<'static, Sqlite>,
    count: NonZeroU32,
) -> Result<ItemId, DbError> {
    let first: Option<i64> = sqlx::query_scalar(
        "UPDATE id_blocks SET next = next + ?1 WHERE name = 'item' RETURNING next - ?1",
    )
    .bind(i64::from(count.get()))
    .fetch_optional(&mut **tx)
    .await?;
    let Some(first) = first else {
        return Err(DbError::corrupt(
            "id_blocks",
            "no block of item ids".to_owned(),
        ));
    };
    let first = item_id_from_db("id_blocks", first)?;
    // A mark behind the ids already given (a file changed by hand) would give one twice.
    let given: Option<i64> = sqlx::query_scalar("SELECT max(item_id) FROM item_events")
        .fetch_one(&mut **tx)
        .await?;
    if given.is_some_and(|given| u64::try_from(given).is_ok_and(|given| given >= first.get())) {
        return Err(DbError::corrupt(
            "id_blocks",
            format!("item id {} was given already", first.get()),
        ));
    }
    Ok(first)
}
