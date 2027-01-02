//! Who brought what in the realms that give it back as they end (ADR 0109): counted here, where every move of a stack is
//! written and in its transaction, so that no system of the server can forget it.
//!
//! A stack like no other (it carries data, is worn, or holds stacks) is that very one, of whoever brought it last
//! (`realm_bearer`), and so is what is split off it there. Any other is a number of items, which merge with those of others: what a
//! player put in a container or on the ground there, less what they took, never under zero (`realm_share`). What becomes like no
//! other once it is there stays one of these items.
//!
//! What lies in a stack that holds others goes with it: put there, it is who brought that one's.

use game_protocol::{ItemId, PlayerId};
use sqlx::{Sqlite, Transaction};

use super::items::id;
use crate::item::owner_from_db;
use crate::{DbError, ItemOp, ItemOwner, RealmId};

/// On which side of a move a stack is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Hands(PlayerId),
    /// In a container or on the ground of a realm that is not the main one.
    Realm(RealmId),
    Elsewhere,
}

/// Some items on their way, as they were before.
pub(super) struct Passing {
    from: Side,
    to: Side,
    count: u16,
    /// The stack that has them then.
    into: ItemId,
    /// That one was there before them.
    joins: bool,
    /// Who brought the very one they leave.
    bearer: Option<i64>,
}

/// What `op`, not written yet, is to bring in a realm, or to take out of it: at most two stacks that change places.
pub(super) async fn passing(
    tx: &mut Transaction<'static, Sqlite>,
    op: &ItemOp,
) -> Result<[Option<Passing>; 2], DbError> {
    // The stack they leave, from whom to whom, how many, the one that has them then, whether it was there.
    let (one, other) = match *op {
        ItemOp::Move { from, to } => {
            let count = from.quantity.get();
            (
                (
                    from.item,
                    (from.at.owner, to.owner),
                    count,
                    (from.item, false),
                ),
                None,
            )
        }
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => (
            (
                from.item,
                (from.at.owner, to.owner),
                count.get(),
                (into, false),
            ),
            None,
        ),
        ItemOp::Merge { from, into, count } => (
            (
                from.item,
                (from.at.owner, into.at.owner),
                count.get(),
                (into.item, true),
            ),
            None,
        ),
        ItemOp::Swap { a, b } => (
            (
                a.item,
                (a.at.owner, b.at.owner),
                a.quantity.get(),
                (a.item, false),
            ),
            Some((
                b.item,
                (b.at.owner, a.at.owner),
                b.quantity.get(),
                (b.item, false),
            )),
        ),
        ItemOp::Create { .. }
        | ItemOp::Destroy { .. }
        | ItemOp::Add { .. }
        | ItemOp::Wear { .. }
        | ItemOp::SetData { .. }
        | ItemOp::Turn { .. }
        | ItemOp::Mend { .. } => return Ok([None, None]),
    };
    let mut passing = [None, None];
    for (slot, leg) in passing.iter_mut().zip([Some(one), other]) {
        let Some((item, (from, to), count, (into, joins))) = leg else {
            continue;
        };
        let (from, to) = (side(tx, from).await?, side(tx, to).await?);
        if !matches!(from, Side::Realm(_)) && !matches!(to, Side::Realm(_)) {
            continue;
        }
        let bearer = match from {
            Side::Realm(_) => bearer_of(tx, id(item)?).await?,
            Side::Hands(_) | Side::Elsewhere => None,
        };
        *slot = Some(Passing {
            from,
            to,
            count,
            into,
            joins,
            bearer,
        });
    }
    Ok(passing)
}

/// Counts what was `passing`, now written.
pub(super) async fn count(
    tx: &mut Transaction<'static, Sqlite>,
    passing: [Option<Passing>; 2],
) -> Result<(), DbError> {
    for passing in passing.into_iter().flatten() {
        let Passing {
            from,
            to,
            count,
            into,
            joins,
            bearer,
        } = passing;
        let (into, count) = (id(into)?, i64::from(count));
        match (from, to) {
            (Side::Hands(player), Side::Realm(realm)) => {
                brings(tx, (player, realm), (into, count), joins).await?;
            }
            (Side::Realm(realm), Side::Hands(player)) => {
                // Theirs by now, whosever it was.
                sqlx::query("DELETE FROM realm_bearer WHERE item_id = ?1")
                    .bind(into)
                    .execute(&mut **tx)
                    .await?;
                if bearer.is_none() {
                    takes(tx, (player, realm), (into, count)).await?;
                }
            }
            (Side::Realm(realm), Side::Realm(_)) => {
                let Some(bearer) = bearer else {
                    continue;
                };
                if !joins {
                    bears(tx, into, bearer).await?;
                } else if bearer_of(tx, into).await?.is_none() {
                    owes(tx, (bearer, realm), (into, count)).await?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// `player` put `count` items in `realm`, which the stack `into` has: one that was there if it `joins` them.
async fn brings(
    tx: &mut Transaction<'static, Sqlite>,
    (player, realm): (PlayerId, RealmId),
    (into, count): (i64, i64),
    joins: bool,
) -> Result<(), DbError> {
    let like_any: Option<bool> = sqlx::query_scalar(
        "SELECT data IS NULL AND wear = 0 AND NOT EXISTS \
         (SELECT 1 FROM item AS inner WHERE inner.owner_kind = 2 AND inner.owner_id = item.item_id) \
         FROM item WHERE item_id = ?1 \
         AND EXISTS (SELECT 1 FROM realm WHERE id = ?2 AND brought <> 0)",
    )
    .bind(into)
    .bind(i64::from(realm.get()))
    .fetch_optional(&mut **tx)
    .await?;
    // A realm that keeps nothing of anyone, or is kept.
    let Some(like_any) = like_any else {
        return Ok(());
    };
    let player = i64::from(player.get());
    if like_any || joins {
        // What is added to a stack that somebody brought is given to them.
        if joins && bearer_of(tx, into).await?.is_some() {
            return Ok(());
        }
        owes(tx, (player, realm), (into, count)).await
    } else {
        bears(tx, into, player).await
    }
}

/// `player` took `count` items of the type that the stack `into` is of out of `realm`.
async fn takes(
    tx: &mut Transaction<'static, Sqlite>,
    (player, realm): (PlayerId, RealmId),
    (into, count): (i64, i64),
) -> Result<(), DbError> {
    // All of it first: what is left after would be found again.
    for statement in [
        "DELETE FROM realm_share WHERE realm = ?1 AND player = ?2 AND brought <= ?3 \
         AND type_name = (SELECT type_name FROM item WHERE item_id = ?4)",
        "UPDATE realm_share SET brought = brought - ?3 \
         WHERE realm = ?1 AND player = ?2 AND brought > ?3 \
         AND type_name = (SELECT type_name FROM item WHERE item_id = ?4)",
    ] {
        let done = sqlx::query(statement)
            .bind(i64::from(realm.get()))
            .bind(i64::from(player.get()))
            .bind(count)
            .bind(into)
            .execute(&mut **tx)
            .await?;
        if done.rows_affected() > 0 {
            break;
        }
    }
    Ok(())
}

/// `player` is owed `count` items more of the type that the stack `into` is of.
async fn owes(
    tx: &mut Transaction<'static, Sqlite>,
    (player, realm): (i64, RealmId),
    (into, count): (i64, i64),
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO realm_share (realm, type_name, player, brought) \
         SELECT ?1, type_name, ?2, ?3 FROM item WHERE item_id = ?4 \
         ON CONFLICT (realm, type_name, player) \
         DO UPDATE SET brought = brought + excluded.brought",
    )
    .bind(i64::from(realm.get()))
    .bind(player)
    .bind(count)
    .bind(into)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// `player` brought the very stack `item`.
async fn bears(
    tx: &mut Transaction<'static, Sqlite>,
    item: i64,
    player: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO realm_bearer (item_id, player) VALUES (?1, ?2) \
         ON CONFLICT (item_id) DO UPDATE SET player = excluded.player",
    )
    .bind(item)
    .bind(player)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn bearer_of(
    tx: &mut Transaction<'static, Sqlite>,
    item: i64,
) -> Result<Option<i64>, DbError> {
    let bearer = sqlx::query_scalar("SELECT player FROM realm_bearer WHERE item_id = ?1");
    Ok(bearer.bind(item).fetch_optional(&mut **tx).await?)
}

/// Where a stack of `owner` is. One inside another, which is inside none, is where that one is, and in a realm the one's who
/// brought that one: it goes with it.
async fn side(tx: &mut Transaction<'static, Sqlite>, owner: ItemOwner) -> Result<Side, DbError> {
    let mut holder = None;
    let mut owner = owner;
    if let ItemOwner::Item(held_by) = owner {
        let held_by = id(held_by)?;
        let found: Option<(i64, i64)> =
            sqlx::query_as("SELECT owner_kind, owner_id FROM item WHERE item_id = ?1")
                .bind(held_by)
                .fetch_optional(&mut **tx)
                .await?;
        let Some((kind, of)) = found else {
            return Ok(Side::Elsewhere);
        };
        owner = owner_from_db(kind, of)?;
        holder = Some(held_by);
    }
    Ok(match owner {
        ItemOwner::Player(player) | ItemOwner::Aside(player, _) => Side::Hands(player),
        ItemOwner::Block(realm, _) | ItemOwner::Lying(realm, _) if !realm.is_main() => {
            let Some(holder) = holder else {
                return Ok(Side::Realm(realm));
            };
            let bearer = bearer_of(tx, holder).await?;
            let bearer = bearer.and_then(|of| PlayerId::new(u32::try_from(of).ok()?));
            bearer.map_or(Side::Elsewhere, Side::Hands)
        }
        ItemOwner::Block(..)
        | ItemOwner::Lying(..)
        | ItemOwner::Item(_)
        | ItemOwner::Waiting(_) => Side::Elsewhere,
    })
}

/// What each of those who brought items of a type is owed when `left` are left: all they brought when there is enough, else in
/// proportion, the odd ones one each to the first. Never more than was brought, nor than there is.
pub(super) fn shared(brought: &[i64], left: i64) -> Vec<i64> {
    let all: i128 = brought.iter().map(|&one| i128::from(one)).sum();
    let left = i128::from(left);
    if left >= all {
        return brought.to_vec();
    }
    // `left < all`, so each part is under what was brought, and fits.
    let mut due: Vec<i64> = (brought.iter())
        .map(|&one| i64::try_from(i128::from(one) * left / all).unwrap_or(0))
        .collect();
    let mut odd = left - due.iter().map(|&one| i128::from(one)).sum::<i128>();
    for one in &mut due {
        if odd == 0 {
            break;
        }
        *one += 1;
        odd -= 1;
    }
    due
}
