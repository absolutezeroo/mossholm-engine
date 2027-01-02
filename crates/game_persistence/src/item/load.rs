//! The stacks of a player or a container as a load reads them, with what each holds.

use sqlx::sqlite::SqliteConnection;

use super::{
    MAX_INNER_STACKS, MAX_ITEM_NAME_LEN, MAX_STACK_DATA_LEN, StackRow, StoredStack, item_id_from_db,
};
use crate::DbError;

/// The stacks of the owner `(kind, owner)`, `max` at most, in slot order, each with those it holds:
/// one statement and so one snapshot. More than that is a file that is not to be believed, seen by
/// one row past the bounds and never allocated.
pub(crate) async fn stacks_of(
    connection: &mut SqliteConnection,
    owner: (i64, i64),
    max: usize,
) -> Result<Vec<StoredStack>, DbError> {
    stacks_from(connection, owner, 0, max).await
}

/// [`stacks_of`], from the slot `first` on.
pub(crate) async fn stacks_from(
    connection: &mut SqliteConnection,
    (kind, owner): (i64, i64),
    first: u16,
    max: usize,
) -> Result<Vec<StoredStack>, DbError> {
    let limit = max.saturating_add(MAX_INNER_STACKS).saturating_add(1);
    // The holder of an inner stack first: `NULL` for those of the owner itself, which come first.
    let rows: Vec<(
        Option<i64>,
        i64,
        Option<String>,
        i64,
        i64,
        i64,
        bool,
        Option<Vec<u8>>,
    )> = sqlx::query_as(
        "SELECT CASE owner_kind WHEN 2 THEN owner_id END AS holder, item_id, \
         CASE WHEN length(CAST(type_name AS BLOB)) <= ?3 THEN type_name END, quantity, slot, \
         wear, data IS NOT NULL, CASE WHEN length(data) <= ?4 THEN data END \
         FROM item WHERE (owner_kind = ?5 AND owner_id = ?1 AND slot >= ?6) \
         OR (owner_kind = 2 AND owner_id IN \
         (SELECT item_id FROM item WHERE owner_kind = ?5 AND owner_id = ?1 AND slot >= ?6)) \
         ORDER BY holder, slot LIMIT ?2",
    )
    .bind(owner)
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .bind(i64::try_from(MAX_ITEM_NAME_LEN).unwrap_or(i64::MAX))
    .bind(i64::try_from(MAX_STACK_DATA_LEN).unwrap_or(i64::MAX))
    .bind(kind)
    // From the first on, those of a slot that none has too: such a row is refused below, never passed over.
    .bind(if first == 0 {
        i64::MIN
    } else {
        i64::from(first)
    })
    .fetch_all(connection)
    .await?;
    let too_many = |what: &str| DbError::corrupt("item", format!("owner {kind}/{owner}: {what}"));
    let mut stacks: Vec<StoredStack> = Vec::new();
    let mut inner = 0_usize;
    for (holder, item, name, quantity, slot, wear, has_data, data) in rows {
        let row: StackRow = (item, name, quantity, slot, wear, has_data, data);
        let stack = StoredStack::from_db("item", row)?;
        let Some(holder) = holder else {
            if stacks.len() >= max {
                return Err(too_many("more stacks than one holds"));
            }
            stacks.push(stack);
            continue;
        };
        let holder = item_id_from_db("item", holder)?;
        inner += 1;
        if inner > MAX_INNER_STACKS {
            return Err(too_many("more stacks inside its stacks than they hold"));
        }
        (stacks.iter_mut().find(|held| held.item == holder))
            .ok_or_else(|| too_many("a stack held by one it does not have"))?
            .inside
            .push(stack);
    }
    Ok(stacks)
}
