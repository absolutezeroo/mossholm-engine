//! Players in a tick's transaction (step S4c-2 of `reports/Player persistence S4c.md`): the
//! batch's player sections checked before anything is written, then written with the chunks
//! by the tick commit (`tick.rs`), each statement affecting exactly one row; and the `PlayerId`
//! floor read at open.

use std::collections::{BTreeMap, BTreeSet};

use game_protocol::PlayerId;
use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::batch::{NewPlayer, PlayerJoin, PlayerSave};
use crate::player::{PlayerSession, PlayerSnapshot};
use crate::{DbError, TickBatch};

#[cfg(test)]
mod tests;

/// What the server promises about a batch's players, checked before anything is written: a
/// player is created or joins at most once per tick, two new players never share an
/// identity, a join moves its session to the next one, a player is saved at most once (the
/// tick keeps its newest snapshot), and the save of a player created or joining this tick
/// carries the session it starts (an inconsistent batch is a server bug: refused as such,
/// never reported as a stale session).
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    let mut starting = BTreeMap::new();
    for (player, session) in batch
        .new_players
        .iter()
        .map(|new| (new.id, PlayerSession::FIRST))
        .chain(batch.joins.iter().map(|join| (join.player, join.to)))
    {
        if starting.insert(player, session).is_some() {
            return Err(DbError::InvalidBatch(format!(
                "player {} is created or joins twice in one tick",
                player.get()
            )));
        }
    }
    let mut identities = BTreeSet::new();
    if let Some(new) = batch
        .new_players
        .iter()
        .find(|new| !identities.insert(&new.identity))
    {
        return Err(DbError::InvalidBatch(format!(
            "two new players share the identity of player {}",
            new.id.get()
        )));
    }
    if let Some(join) = batch
        .joins
        .iter()
        .find(|join| join.from.next() != Some(join.to))
    {
        return Err(DbError::InvalidBatch(format!(
            "player {} joins from session {} to {}",
            join.player.get(),
            join.from.get(),
            join.to.get()
        )));
    }
    let mut saved = BTreeSet::new();
    for save in &batch.player_saves {
        if !saved.insert(save.player) {
            return Err(DbError::InvalidBatch(format!(
                "player {} is saved twice in one tick",
                save.player.get()
            )));
        }
        if let Some(&session) = starting.get(&save.player)
            && session != save.session
        {
            return Err(DbError::InvalidBatch(format!(
                "player {} starts session {} and is saved at session {} in one tick",
                save.player.get(),
                session.get(),
                save.session.get()
            )));
        }
    }
    Ok(())
}

/// The rows of the tick's new players: each `player`, its identity and its state at
/// [`PlayerSession::FIRST`]. An id already taken (an allocator bug) fails on the key.
pub(super) async fn write_new_players(
    tx: &mut Transaction<'static, Sqlite>,
    new_players: &[NewPlayer],
    now_ms: i64,
) -> Result<(), DbError> {
    for NewPlayer {
        id,
        identity,
        snapshot,
    } in new_players
    {
        sqlx::query("INSERT INTO player (id, created_ms) VALUES (?1, ?2)")
            .bind(i64::from(id.get()))
            .bind(now_ms)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "INSERT INTO player_identity (provider, subject, player, created_ms) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(identity.provider().as_db())
        .bind(identity.subject())
        .bind(i64::from(id.get()))
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
        let [x, y, z, yaw, flying] = columns(snapshot);
        sqlx::query(
            "INSERT INTO player_state \
             (player, session, x, y, z, yaw, flying, login_ms, saved_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        )
        .bind(i64::from(id.get()))
        .bind(i64::from(PlayerSession::FIRST.get()))
        .bind(x)
        .bind(y)
        .bind(z)
        .bind(yaw)
        .bind(flying)
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// The tick's joins: each moves its player's session from `from` to `to`, only if the
/// database still holds `from`.
pub(super) async fn write_joins(
    tx: &mut Transaction<'static, Sqlite>,
    joins: &[PlayerJoin],
    now_ms: i64,
) -> Result<(), DbError> {
    for &PlayerJoin { player, from, to } in joins {
        let done = sqlx::query(
            "UPDATE player_state SET session = ?3, login_ms = ?4 \
             WHERE player = ?1 AND session = ?2",
        )
        .bind(i64::from(player.get()))
        .bind(i64::from(from.get()))
        .bind(i64::from(to.get()))
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
        if done.rows_affected() != 1 {
            return Err(DbError::StaleSession {
                player: player.get(),
                session: from.get(),
            });
        }
    }
    Ok(())
}

/// The tick's player saves: each writes its snapshot only if the database holds its session.
pub(super) async fn write_saves(
    tx: &mut Transaction<'static, Sqlite>,
    saves: &[PlayerSave],
    now_ms: i64,
) -> Result<(), DbError> {
    for &PlayerSave {
        player,
        session,
        snapshot,
    } in saves
    {
        let [x, y, z, yaw, flying] = columns(&snapshot);
        let done = sqlx::query(
            "UPDATE player_state SET x = ?3, y = ?4, z = ?5, yaw = ?6, flying = ?7, \
             saved_ms = ?8 WHERE player = ?1 AND session = ?2",
        )
        .bind(i64::from(player.get()))
        .bind(i64::from(session.get()))
        .bind(x)
        .bind(y)
        .bind(z)
        .bind(yaw)
        .bind(flying)
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
        if done.rows_affected() != 1 {
            return Err(DbError::StaleSession {
                player: player.get(),
                session: session.get(),
            });
        }
    }
    Ok(())
}

/// `snapshot` as its `player_state` columns `x`, `y`, `z`, `yaw`, `flying`.
fn columns(snapshot: &PlayerSnapshot) -> [i64; 5] {
    [
        i64::from(snapshot.pos.x),
        i64::from(snapshot.pos.y),
        i64::from(snapshot.pos.z),
        i64::from(snapshot.yaw),
        i64::from(snapshot.flying),
    ]
}

/// The largest player id ever written: `player`'s largest id or its `AUTOINCREMENT` ledger
/// (`sqlite_sequence`), whichever is larger, so a row deleted by hand never has its id given
/// again (INV-29). 0 in a world without players.
pub(super) async fn largest_player_id(writer: &SqlitePool) -> Result<i64, sqlx::Error> {
    let largest: Option<i64> = sqlx::query_scalar(
        "SELECT max(coalesce((SELECT max(id) FROM player), 0), \
         coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'player'), 0))",
    )
    .fetch_one(writer)
    .await?;
    Ok(largest.unwrap_or(0))
}

/// The first `PlayerId` after `largest`, the largest id ever written (0 for none): the
/// allocator's floor, `None` once `u32::MAX` was given. A `largest` that is not a `u32` is a
/// damaged file (the column's `CHECK` keeps ids within it): the reason, for the open's error.
pub(super) fn next_player_after(largest: i64) -> Result<Option<PlayerId>, String> {
    let largest =
        u32::try_from(largest).map_err(|_| format!("player id {largest} is not a u32"))?;
    Ok(PlayerId::new(largest).map_or(Some(PlayerId::FIRST), PlayerId::next))
}
