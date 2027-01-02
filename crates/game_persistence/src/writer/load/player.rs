//! Player loads (step S4c-3 of `reports/Player persistence S4c.md`; ADR 0006 amendment "player
//! persistence design"): an identity's player, session and saved state, read on the chunk
//! readers' queue (the reader lane), never on the writer, so a join never waits behind queued
//! writes.
//!
//! The tick starts a load without waiting ([`PlayerLoads::try_load`]: a full queue is a typed
//! refusal, INV-09) and polls its [`PendingPlayerLoad`] once per tick. Dropping the pending
//! load gives the answer up: a reader skips a load given up before it took it (a link that
//! left meanwhile), like a chunk load.

use async_channel::{Receiver, Sender, TryRecvError, TrySendError};
use game_protocol::PlayerId;
use sqlx::Connection;
use sqlx::sqlite::SqliteConnection;

use super::LoadRequest;
use crate::item::{MAX_PLAYER_STACKS, StoredStack, aside_columns, stacks_of};
use crate::permission::{MAX_GRANTS, StoredGrants, capability_from_db, role_from_db};
use crate::player::{
    MAX_ASIDE_SETS, MAX_COOLDOWN_NAME_LEN, MAX_GAUGE_NAME_LEN, MAX_MODE_NAME_LEN,
    MAX_SAVED_COOLDOWNS, MAX_SAVED_STATUSES, MAX_STATUS_NAME_LEN, MAX_STORED_GAUGES,
    MAX_WAY_PLACES, ModeRow, StoredAside, StoredCooldown, StoredGauge, StoredMode, StoredStatus,
    WayPlace, WayRow, player_id_from_db,
};
use crate::realm::{MAX_STORED_NAME_BYTES, NamedRealm};
use crate::{DbError, IdentityKey, PlayerSession, PlayerSnapshot};

#[cfg(test)]
mod tests;

/// A row of `player_state`: its session, `x`, `y`, `z`, `yaw`, `flying`, `noclip` and realm.
type StateRow = (i64, i64, i64, i64, i64, i64, i64, i64);

/// A player as the database holds it: who the identity is, the session its last join
/// started (the next join moves from it, [`crate::PlayerJoin::new`]), what its last save
/// (or its creation) wrote, and its stored role and grants.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredPlayer {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub snapshot: PlayerSnapshot,
    /// What it holds beyond the server's default role (none: the default).
    pub grants: StoredGrants,
    /// Its stacks of items, in slot order.
    pub items: Vec<StoredStack>,
    /// What it has of its gauges, in name order; none for one never saved.
    pub gauges: Vec<StoredGauge>,
    /// The statuses it has, in name order.
    pub statuses: Vec<StoredStatus>,
    /// What it waits for before it uses items again, in name order.
    pub cooldowns: Vec<StoredCooldown>,
    /// The mode it is in and the sets of slots it has aside; `None` for one never saved.
    pub mode: Option<StoredMode>,
    /// The places it goes back to, from the oldest.
    pub way: Vec<WayPlace>,
    /// The realms that `snapshot` and `way` are of and that may still be entered, by number; the main one has no name.
    pub realms: Vec<NamedRealm>,
}

/// What the database knows of an identity.
#[derive(Clone, PartialEq, Eq, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one at a time, for each login: a `Box` would save nothing"
)]
pub enum PlayerLookup {
    /// Never seen in this world: a first login (allocate a `PlayerId`, spawn at the spawn
    /// point).
    Absent,
    Found(StoredPlayer),
}

/// The answer to one player load. [`DbError::Corrupt`]: rows this build cannot read (an
/// identity without its state, a value past what the decoders accept): refuse the login,
/// never spawn the player afresh (its next save would overwrite the real row).
/// [`DbError::Closed`]: the database stopped. Any other error is transient: load again later.
pub type PlayerLoadAnswer = Result<PlayerLookup, DbError>;

/// Why [`PlayerLoads::try_load`] could not start a load.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum TryLoadError {
    /// The load queue is full (shared with chunk loads): try again on a later tick.
    #[error("the world database's load queue is full")]
    Full,
    /// The database stopped.
    #[error("the world database is closed")]
    Closed,
}

/// The server's side of player loads: the same bounded queue as [`crate::ChunkLoads`], served
/// by the same readers.
#[derive(Clone, Debug)]
pub struct PlayerLoads {
    requests: Sender<LoadRequest>,
}

impl PlayerLoads {
    pub(super) fn new(requests: Sender<LoadRequest>) -> Self {
        Self { requests }
    }

    /// Starts loading `identity`'s player without waiting: for a system (INV-09). Poll the
    /// answer with [`PendingPlayerLoad::try_answer`].
    pub fn try_load(&self, identity: IdentityKey) -> Result<PendingPlayerLoad, TryLoadError> {
        let (reply, answer) = async_channel::bounded(1);
        match self
            .requests
            .try_send(LoadRequest::Player { identity, reply })
        {
            Ok(()) => Ok(PendingPlayerLoad { answer }),
            Err(TrySendError::Full(_)) => Err(TryLoadError::Full),
            Err(TrySendError::Closed(_)) => Err(TryLoadError::Closed),
        }
    }

    /// Loads `identity`'s player, blocking the calling thread: start-up and tests only.
    pub fn load_blocking(&self, identity: IdentityKey) -> PlayerLoadAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send_blocking(LoadRequest::Player { identity, reply })
            .map_err(|_| DbError::Closed)?;
        answer.recv_blocking().map_err(|_| DbError::Closed)?
    }
}

/// A player load on its way: its answer comes back once. Dropping it gives the answer up.
#[derive(Debug)]
#[must_use = "dropping a pending load gives its answer up"]
pub struct PendingPlayerLoad {
    answer: Receiver<PlayerLoadAnswer>,
}

impl PendingPlayerLoad {
    /// The answer if it came, else the load itself back (still pending). Never waits.
    pub fn try_answer(self) -> Result<PlayerLoadAnswer, Self> {
        match self.answer.try_recv() {
            Ok(answer) => Ok(answer),
            Err(TryRecvError::Empty) => Err(self),
            // The reader dropped the request unanswered: the database stopped.
            Err(TryRecvError::Closed) => Ok(Err(DbError::Closed)),
        }
    }
}

/// `identity`'s player, state, grants, items, gauges, statuses, cooldowns, mode, way back and the realms it may come in, read in **one** read transaction: they are the
/// ones committed with the identity seen, never a later tick's rows beside an earlier one (the
/// same rule as a chunk's checkpoint and journal).
///
/// `between` runs after the identity is read, inside the transaction, when it was found (a
/// test commits a join there to prove the snapshot holds); nothing otherwise.
pub(super) async fn load_player_with(
    connection: &mut SqliteConnection,
    identity: &IdentityKey,
    between: impl AsyncFnOnce(),
) -> PlayerLoadAnswer {
    let mut tx = connection.begin().await?;
    let player: Option<i64> = sqlx::query_scalar(
        "SELECT player FROM player_identity WHERE provider = ?1 AND subject = ?2",
    )
    .bind(identity.provider().as_db())
    .bind(identity.subject())
    .fetch_optional(&mut *tx)
    .await?;
    let Some(player) = player else {
        tx.commit().await?;
        return Ok(PlayerLookup::Absent);
    };
    between().await;
    let state: Option<StateRow> = sqlx::query_as(
        "SELECT session, x, y, z, yaw, flying, noclip, realm FROM player_state WHERE player = ?1",
    )
    .bind(player)
    .fetch_optional(&mut *tx)
    .await?;
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM player_role WHERE player = ?1")
        .bind(player)
        .fetch_optional(&mut *tx)
        .await?;
    // Bounded: one past the most a player may hold, so too many is seen, never allocated.
    let capabilities: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT capability, expires_ms FROM player_capability WHERE player = ?1 \
         ORDER BY capability LIMIT ?2",
    )
    .bind(player)
    .bind(i64::try_from(MAX_GRANTS + 1).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    let items = stacks_of(&mut tx, (0, player), MAX_PLAYER_STACKS).await?;
    let gauges: Vec<(Option<String>, i64)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(gauge AS BLOB)) <= ?3 THEN gauge END, value \
         FROM player_gauge WHERE player = ?1 ORDER BY gauge LIMIT ?2",
    )
    .bind(player)
    .bind(i64::try_from(MAX_STORED_GAUGES + 1).unwrap_or(i64::MAX))
    .bind(i64::try_from(MAX_GAUGE_NAME_LEN).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    let statuses: Vec<(Option<String>, i64, Option<i64>)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(status AS BLOB)) <= ?3 THEN status END, times, left_ticks \
         FROM player_status WHERE player = ?1 ORDER BY status LIMIT ?2",
    )
    .bind(player)
    .bind(i64::try_from(MAX_SAVED_STATUSES + 1).unwrap_or(i64::MAX))
    .bind(i64::try_from(MAX_STATUS_NAME_LEN).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    let cooldowns: Vec<(Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(name AS BLOB)) <= ?3 THEN name END, left_ticks, lasts_ticks \
         FROM player_cooldown WHERE player = ?1 ORDER BY name LIMIT ?2",
    )
    .bind(player)
    .bind(i64::try_from(MAX_SAVED_COOLDOWNS + 1).unwrap_or(i64::MAX))
    .bind(i64::try_from(MAX_COOLDOWN_NAME_LEN).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    let mode = mode_of(&mut tx, player).await?;
    let way: Vec<WayRow> = sqlx::query_as(
        "SELECT depth, realm, x, y, z, yaw FROM player_way WHERE player = ?1 \
         ORDER BY depth LIMIT ?2",
    )
    .bind(player)
    .bind(i64::try_from(MAX_WAY_PLACES + 1).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    // No more than the places it has.
    let realms: Vec<(i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, CASE WHEN length(CAST(name AS BLOB)) <= ?2 THEN name END, \
         CASE WHEN length(CAST(key AS BLOB)) <= ?2 THEN key END FROM realm \
         WHERE state = 0 AND id IN (SELECT realm FROM player_state WHERE player = ?1 \
         UNION SELECT realm FROM player_way WHERE player = ?1) ORDER BY id",
    )
    .bind(player)
    .bind(i64::try_from(MAX_STORED_NAME_BYTES).unwrap_or(i64::MAX))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let player = player_id_from_db("player_identity", player)?;
    let Some((session, x, y, z, yaw, flying, noclip, realm)) = state else {
        return Err(DbError::corrupt(
            "player_state",
            format!("player {} has an identity but no state", player.get()),
        ));
    };
    if capabilities.len() > MAX_GRANTS {
        return Err(DbError::corrupt(
            "player_capability",
            format!("player {} has more than {MAX_GRANTS} grants", player.get()),
        ));
    }
    if gauges.len() > MAX_STORED_GAUGES {
        return Err(DbError::corrupt(
            "player_gauge",
            format!(
                "player {} has more than {MAX_STORED_GAUGES} gauges",
                player.get()
            ),
        ));
    }
    if statuses.len() > MAX_SAVED_STATUSES {
        return Err(DbError::corrupt(
            "player_status",
            format!(
                "player {} has more than {MAX_SAVED_STATUSES} statuses",
                player.get()
            ),
        ));
    }
    if cooldowns.len() > MAX_SAVED_COOLDOWNS {
        return Err(DbError::corrupt(
            "player_cooldown",
            format!(
                "player {} has more than {MAX_SAVED_COOLDOWNS} cooldowns",
                player.get()
            ),
        ));
    }
    let cooldowns = cooldowns
        .into_iter()
        .map(StoredCooldown::from_db)
        .collect::<Result<Vec<_>, _>>()?;
    let statuses = statuses
        .into_iter()
        .map(|row| StoredStatus::from_db("player_status", row))
        .collect::<Result<Vec<_>, _>>()?;
    let gauges = gauges
        .into_iter()
        .map(|(gauge, value)| StoredGauge::from_db("player_gauge", gauge, value))
        .collect::<Result<Vec<_>, _>>()?;
    let grants = StoredGrants {
        role: role.map(role_from_db).transpose()?,
        capabilities: capabilities
            .into_iter()
            .map(|(name, end)| capability_from_db(name, end))
            .collect::<Result<_, _>>()?,
    };
    Ok(PlayerLookup::Found(StoredPlayer {
        player,
        session: PlayerSession::from_db("player_state", session)?,
        snapshot: PlayerSnapshot::from_db("player_state", realm, (x, y, z), yaw, (flying, noclip))?,
        grants,
        items,
        gauges,
        statuses,
        cooldowns,
        mode,
        way: WayPlace::all_from_db(way)?,
        realms: (realms.into_iter())
            .map(NamedRealm::from_db)
            .collect::<Result<_, _>>()?,
    }))
}

/// The mode of the player whose id is `player`, with the stacks of each set of slots it has aside.
async fn mode_of(
    connection: &mut SqliteConnection,
    player: i64,
) -> Result<Option<StoredMode>, DbError> {
    let longest = i64::try_from(MAX_MODE_NAME_LEN).unwrap_or(i64::MAX);
    let row: Option<ModeRow> = sqlx::query_as(
        "SELECT mode IS NOT NULL, CASE WHEN length(CAST(mode AS BLOB)) <= ?2 THEN mode END, \
         CASE WHEN length(CAST(holds AS BLOB)) <= ?2 THEN holds END \
         FROM player_mode WHERE player = ?1",
    )
    .bind(player)
    .bind(longest)
    .fetch_optional(&mut *connection)
    .await?;
    let sets: Vec<(i64, Option<String>)> = sqlx::query_as(
        "SELECT number, CASE WHEN length(CAST(name AS BLOB)) <= ?3 THEN name END \
         FROM player_inventory WHERE player = ?1 ORDER BY number LIMIT ?2",
    )
    .bind(player)
    .bind(i64::try_from(MAX_ASIDE_SETS + 1).unwrap_or(i64::MAX))
    .bind(longest)
    .fetch_all(&mut *connection)
    .await?;
    let corrupt =
        |what: &str| DbError::corrupt("player_inventory", format!("player {player}: {what}"));
    let Some(row) = row else {
        // Written together: a set without the mode is a file that is not to be believed.
        return if sets.is_empty() {
            Ok(None)
        } else {
            Err(corrupt("sets of slots aside, and no mode"))
        };
    };
    if sets.len() > MAX_ASIDE_SETS {
        return Err(corrupt("more sets of slots than one has aside"));
    }
    let mut stored = StoredMode::from_db(row)?;
    let id = player_id_from_db("player_mode", player)?;
    for (number, name) in sets {
        let mut set = StoredAside::from_db(number, name)?;
        let owner = aside_columns(id, set.number);
        set.items = stacks_of(&mut *connection, owner, MAX_PLAYER_STACKS).await?;
        stored.aside.push(set);
    }
    Ok(Some(stored))
}
