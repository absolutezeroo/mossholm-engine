//! Players in a tick's transaction (step S4c-2 of `reports/Player persistence S4c.md`): the
//! batch's player sections checked before anything is written, then written with the chunks
//! by the tick commit (`tick.rs`), each statement affecting exactly one row; and the `PlayerId`
//! floor read at open.

use std::collections::{BTreeMap, BTreeSet};

use game_protocol::PlayerId;
use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::player::{
    CooldownSave, GaugeSave, MAX_SAVED_COOLDOWNS, MAX_SAVED_GAUGES, MAX_SAVED_STATUSES,
    MAX_WAY_PLACES, ModeSave, NewPlayer, PlayerJoin, PlayerSave, PlayerSession, PlayerSnapshot,
    StatusSave, StoredCooldown, StoredGauge, StoredStatus, WaySave,
};
use crate::{DbError, TickBatch};

#[cfg(test)]
mod tests;

/// What the server promises about a batch's players, checked before anything is written: a
/// player is created or joins at most once per tick, two new players never share an
/// identity, a player is saved at most once (the tick keeps its newest snapshot), and the
/// save of a player created or joining this tick carries the session it starts (an
/// inconsistent batch is a server bug: refused as such, never reported as a stale session).
/// A join always moves to the next session: [`PlayerJoin::new`] builds nothing else.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    let mut starting = BTreeMap::new();
    for (player, session) in batch
        .new_players
        .iter()
        .map(|new| (new.player, PlayerSession::FIRST))
        .chain(batch.joins.iter().map(|join| (join.player(), join.to())))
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
            new.player.get()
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
    let are = |what: &'static str| {
        move |player: u32| {
            format!(
                "the {what} of player {player} are saved twice, in another session or as they cannot be"
            )
        }
    };
    let gauges = batch.gauge_saves.iter().map(|save| {
        let sound = named_once(&save.gauges, MAX_SAVED_GAUGES, |held| {
            held.valid().then_some(held.gauge.as_str())
        });
        (save.player, save.session, sound)
    });
    once_in_its_session(gauges, &starting, are("gauges"))?;
    let statuses = batch.status_saves.iter().map(|save| {
        let sound = named_once(&save.statuses, MAX_SAVED_STATUSES, |held| {
            held.valid().then_some(held.status.as_str())
        });
        (save.player, save.session, sound)
    });
    once_in_its_session(statuses, &starting, are("statuses"))?;
    let cooldowns = batch.cooldown_saves.iter().map(|save| {
        let sound = named_once(&save.cooldowns, MAX_SAVED_COOLDOWNS, |held| {
            held.valid().then_some(held.name.as_str())
        });
        (save.player, save.session, sound)
    });
    once_in_its_session(cooldowns, &starting, are("cooldowns"))?;
    let modes = (batch.mode_saves.iter()).map(|save| (save.player, save.session, save.valid()));
    once_in_its_session(modes, &starting, |player| {
        format!("the mode of player {player} is saved twice, in another session or as it cannot be")
    })?;
    let ways = batch.way_saves.iter().map(|save| {
        let sound = save.places.len() <= MAX_WAY_PLACES;
        (save.player, save.session, sound)
    });
    once_in_its_session(ways, &starting, |player| {
        format!("the way back of player {player} is saved twice, in another session or too long")
    })
}

/// What is promised of each thing kept of players: a player's is saved at most once a tick, in the session it starts
/// this tick if it does, and as its tables take it. `saves` are whose each is, in which session, and whether the tables
/// take it. The first that is not so is refused, in the words that `refused` gives of its player.
fn once_in_its_session(
    saves: impl Iterator<Item = (PlayerId, PlayerSession, bool)>,
    starting: &BTreeMap<PlayerId, PlayerSession>,
    refused: impl Fn(u32) -> String,
) -> Result<(), DbError> {
    let mut saved = BTreeSet::new();
    for (player, session, sound) in saves {
        let its_own = starting
            .get(&player)
            .is_none_or(|&starts| starts == session);
        if !(saved.insert(player) && its_own && sound) {
            return Err(DbError::InvalidBatch(refused(player.get())));
        }
    }
    Ok(())
}

/// Whether `held` are at most `most`, each with a name, no name twice; `name` gives none for one that no table takes.
fn named_once<'a, T>(held: &'a [T], most: usize, name: impl Fn(&'a T) -> Option<&'a str>) -> bool {
    let mut names = BTreeSet::new();
    held.len() <= most && (held.iter()).all(|one| name(one).is_some_and(|name| names.insert(name)))
}

/// The rows of the tick's new players: each `player`, its identity and its state at
/// [`PlayerSession::FIRST`]. An id already taken (an allocator bug) fails on the key.
pub(super) async fn write_new_players(
    tx: &mut Transaction<'static, Sqlite>,
    new_players: &[NewPlayer],
    now_ms: i64,
) -> Result<(), DbError> {
    for NewPlayer {
        player,
        identity,
        snapshot,
    } in new_players
    {
        sqlx::query("INSERT INTO player (id, created_ms) VALUES (?1, ?2)")
            .bind(i64::from(player.get()))
            .bind(now_ms)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "INSERT INTO player_identity (provider, subject, player, created_ms) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(identity.provider().as_db())
        .bind(identity.subject())
        .bind(i64::from(player.get()))
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
        let [x, y, z, yaw, flying, noclip, realm] = columns(snapshot);
        sqlx::query(
            "INSERT INTO player_state \
             (player, session, x, y, z, yaw, flying, noclip, realm, login_ms, saved_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
        )
        .bind(i64::from(player.get()))
        .bind(i64::from(PlayerSession::FIRST.get()))
        .bind(x)
        .bind(y)
        .bind(z)
        .bind(yaw)
        .bind(flying)
        .bind(noclip)
        .bind(realm)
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
    for join in joins {
        let (player, from) = (join.player(), join.from());
        let done = sqlx::query(
            "UPDATE player_state SET session = ?3, login_ms = ?4 \
             WHERE player = ?1 AND session = ?2",
        )
        .bind(i64::from(player.get()))
        .bind(i64::from(from.get()))
        .bind(i64::from(join.to().get()))
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
        if done.rows_affected() != 1 {
            return Err(DbError::StaleSession {
                player,
                session: from,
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
        let [x, y, z, yaw, flying, noclip, realm] = columns(&snapshot);
        let done = sqlx::query(
            "UPDATE player_state SET x = ?3, y = ?4, z = ?5, yaw = ?6, flying = ?7, \
             noclip = ?8, realm = ?9, saved_ms = ?10 WHERE player = ?1 AND session = ?2",
        )
        .bind(i64::from(player.get()))
        .bind(i64::from(session.get()))
        .bind(x)
        .bind(y)
        .bind(z)
        .bind(yaw)
        .bind(flying)
        .bind(noclip)
        .bind(realm)
        .bind(now_ms)
        .execute(&mut **tx)
        .await?;
        if done.rows_affected() != 1 {
            return Err(DbError::StaleSession { player, session });
        }
    }
    Ok(())
}

/// The tick's gauges: each player's rows, only if the database holds its session. A row whose gauge
/// the save does not name is left.
pub(super) async fn write_gauges(
    tx: &mut Transaction<'static, Sqlite>,
    saves: &[GaugeSave],
) -> Result<(), DbError> {
    for save in saves {
        let player = in_session(tx, save.player, save.session).await?;
        for StoredGauge { gauge, value } in &save.gauges {
            sqlx::query(
                "INSERT INTO player_gauge (player, gauge, value) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (player, gauge) DO UPDATE SET value = excluded.value",
            )
            .bind(player)
            .bind(gauge)
            .bind(i64::from(*value))
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The tick's statuses: each player's rows, all in place of those it had, only if the database holds
/// its session.
pub(super) async fn write_statuses(
    tx: &mut Transaction<'static, Sqlite>,
    saves: &[StatusSave],
) -> Result<(), DbError> {
    for save in saves {
        let player = in_session(tx, save.player, save.session).await?;
        sqlx::query("DELETE FROM player_status WHERE player = ?1")
            .bind(player)
            .execute(&mut **tx)
            .await?;
        for StoredStatus {
            status,
            times,
            left,
        } in &save.statuses
        {
            sqlx::query(
                "INSERT INTO player_status (player, status, times, left_ticks) \
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(player)
            .bind(status)
            .bind(i64::from(*times))
            .bind(left.map(i64::from))
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The tick's cooldowns: each player's rows, all in place of those it had, only if the database holds its
/// session.
pub(super) async fn write_cooldowns(
    tx: &mut Transaction<'static, Sqlite>,
    saves: &[CooldownSave],
) -> Result<(), DbError> {
    for save in saves {
        let player = in_session(tx, save.player, save.session).await?;
        sqlx::query("DELETE FROM player_cooldown WHERE player = ?1")
            .bind(player)
            .execute(&mut **tx)
            .await?;
        for StoredCooldown { name, left, lasts } in &save.cooldowns {
            sqlx::query(
                "INSERT INTO player_cooldown (player, name, left_ticks, lasts_ticks) \
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(player)
            .bind(name)
            .bind(i64::from(*left))
            .bind(i64::from(*lasts))
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The tick's modes: each player's rows, all in place of those it had, only if the database holds its
/// session.
pub(super) async fn write_modes(
    tx: &mut Transaction<'static, Sqlite>,
    saves: &[ModeSave],
) -> Result<(), DbError> {
    for save in saves {
        let player = in_session(tx, save.player, save.session).await?;
        sqlx::query(
            "INSERT INTO player_mode (player, mode, holds) VALUES (?1, ?2, ?3) \
             ON CONFLICT (player) DO UPDATE SET mode = excluded.mode, holds = excluded.holds",
        )
        .bind(player)
        .bind(&save.mode)
        .bind(&save.holds)
        .execute(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM player_inventory WHERE player = ?1")
            .bind(player)
            .execute(&mut **tx)
            .await?;
        for (number, name) in &save.aside {
            sqlx::query("INSERT INTO player_inventory (player, number, name) VALUES (?1, ?2, ?3)")
                .bind(player)
                .bind(i64::from(number.get()))
                .bind(name)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}

/// The tick's ways back: each player's rows, all in place of those it had, only if the database holds its session.
pub(super) async fn write_ways(
    tx: &mut Transaction<'static, Sqlite>,
    saves: &[WaySave],
) -> Result<(), DbError> {
    for save in saves {
        let player = in_session(tx, save.player, save.session).await?;
        sqlx::query("DELETE FROM player_way WHERE player = ?1")
            .bind(player)
            .execute(&mut **tx)
            .await?;
        for (depth, place) in (0_i64..).zip(&save.places) {
            sqlx::query(
                "INSERT INTO player_way (player, depth, realm, x, y, z, yaw) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .bind(player)
            .bind(depth)
            .bind(i64::from(place.realm.get()))
            .bind(i64::from(place.pos.x))
            .bind(i64::from(place.pos.y))
            .bind(i64::from(place.pos.z))
            .bind(i64::from(place.yaw))
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// `player`'s id as its rows hold it, if the database holds `session` for it.
async fn in_session(
    tx: &mut Transaction<'static, Sqlite>,
    player: PlayerId,
    session: PlayerSession,
) -> Result<i64, DbError> {
    let id = i64::from(player.get());
    let current: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM player_state WHERE player = ?1 AND session = ?2")
            .bind(id)
            .bind(i64::from(session.get()))
            .fetch_optional(&mut **tx)
            .await?;
    match current {
        Some(_) => Ok(id),
        None => Err(DbError::StaleSession { player, session }),
    }
}

/// `snapshot` as its `player_state` columns `x`, `y`, `z`, `yaw`, `flying`, `noclip`, `realm`.
fn columns(snapshot: &PlayerSnapshot) -> [i64; 7] {
    [
        i64::from(snapshot.pos.x),
        i64::from(snapshot.pos.y),
        i64::from(snapshot.pos.z),
        i64::from(snapshot.yaw),
        i64::from(snapshot.flying),
        i64::from(snapshot.noclip),
        i64::from(snapshot.realm.get()),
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
