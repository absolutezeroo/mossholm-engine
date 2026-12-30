//! Joins (step S4c-5b of `reports/Player persistence S4c.md`; ADR 0006 amendment "player
//! persistence design", INV-28 and INV-29): from a link's `Connected` to its player.
//!
//! A connected link's identity (`identity.rs`) is admitted only if no other link of it is
//! joining or online (refuse-new: lightyear 0.31.0 cannot disconnect one client, #1812; the
//! duplicate is unreachable before accounts anyway) and the saves have not halted. With a
//! world database the join then waits until every save of a player this run already knows is
//! confirmed, loads the identity's player on the reader lane (never in the tick: started with
//! `try_load`, polled each tick), and:
//! - `Absent`: a first login; a new `PlayerId` (from the database's floor) and its rows ride
//!   this tick's batch, and the player spawns at the spawn point, session 1;
//! - `Found`: the join's session bump rides this tick's batch, and the player spawns at its
//!   saved position, in the new session;
//! - `Corrupt`, a closed database, a timeout (`player_load_timeout_ms`): the login is refused,
//!   **never** turned into a new player at the spawn point (its next save would overwrite the
//!   real row); a transient error is retried until the timeout.
//!
//! A refused login tells the client why ([`JoinRefusal::reason`]) and quarantines its link, as
//! every refusal of the handshake does (`pre_game::Refusal`): the client disconnects itself (no
//! single-client disconnect before X1). Without a world database (tests), nothing is saved:
//! each identity gets a player of this run at once.

mod limits;
mod steps;

use crate::appearance::PlayerLooks;
use crate::ticks::ticks_of_ms;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{
    IdentityKey, PendingPlayerLoad, PlayerSession, PlayerSnapshot, StoredCooldown, StoredGauge,
    StoredGrants, StoredStatus,
};
use game_protocol::{PlayerId, PreGameToClient, RefusalReason};
use game_sim::{Bodies, GaugeNames, Items, PlayModes, Tick};
use game_voxel::SubBlockPos;
use lightyear::prelude::{ControlledBy, MessageSender};

use super::LinkIdentity;
use super::ids::PlayerIds;
use super::modes::{KeptMode, WorldMode};
use super::pre_game::{LinkPhase, Refusal};
use crate::commands::ServerRights;
use crate::edit::EditLimits;
use crate::gauges::{BodyRules, GaugeRules};
use crate::inventory::{Inventory, InventoryLimits, WornItems};
use crate::streaming::StreamingLimits;
use crate::world::{
    ChunkSaves, SpawnPoint, WorldClock, WorldDatabase, WorldLimits, WorldPlayerLoads,
};

pub use limits::{
    DEFAULT_MAX_NEW_PLAYERS_PER_HOUR, DEFAULT_MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS,
    DEFAULT_PLAYER_LOAD_TIMEOUT_MS, JoinLimits, MAX_NEW_PLAYERS_PER_HOUR_PER_ADDRESS_RANGE,
    MAX_NEW_PLAYERS_PER_HOUR_RANGE, PLAYER_LOAD_TIMEOUT_MS_RANGE,
};

#[cfg(test)]
mod tests;

/// Why a login gets no player.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum JoinRefusal {
    /// Another link of the identity is joining.
    AlreadyJoining,
    /// The identity's player is online.
    AlreadyOnline,
    /// The saves halted: nothing more can be saved this run.
    SavesHalted,
    /// The join took longer than `player_load_timeout_ms`.
    Timeout,
    /// The player's rows cannot be read: never replaced by a new player.
    Corrupt,
    /// The world database stopped.
    DatabaseClosed,
    /// `max_new_players_per_hour` players were created this hour, or
    /// `max_new_players_per_hour_per_address` from the link's address: no new one for now.
    TooManyNewPlayers,
    /// Every `PlayerId` was given (or the allocator is missing): no new player.
    NoPlayerIds,
    /// The player logged in `u32::MAX` times: its session cannot move on.
    LastSession,
    /// A world database without the player loads: never join without them.
    NoPlayerLoads,
    /// The tick could not record the player's rows (a bug: they would fail the commit).
    NotRecorded,
    /// The loaded player is already this run's player of another identity: its load may have
    /// read a row older than that identity's join (review of S4c-5b). Never reached until
    /// several identities share a player (the LAN step links a device to the host's player).
    PlayerOfAnotherIdentity,
}

impl JoinRefusal {
    /// What the client is told: what its player can do about it. The precise cause stays in the
    /// server's log and counters.
    pub fn reason(self) -> RefusalReason {
        match self {
            Self::AlreadyJoining | Self::AlreadyOnline => RefusalReason::AlreadyPlaying,
            Self::SavesHalted | Self::DatabaseClosed | Self::NoPlayerLoads | Self::NotRecorded => {
                RefusalReason::NotSaving
            }
            Self::Timeout => RefusalReason::PlayerLoadTimeout,
            Self::Corrupt
            | Self::TooManyNewPlayers
            | Self::NoPlayerIds
            | Self::LastSession
            | Self::PlayerOfAnotherIdentity => RefusalReason::PlayerUnavailable,
        }
    }
}

impl fmt::Display for JoinRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AlreadyJoining => "another link of this identity is joining",
            Self::AlreadyOnline => "this identity's player is online",
            Self::SavesHalted => "the world cannot be saved any more",
            Self::Timeout => "the player's load took too long",
            Self::Corrupt => "the player's saved rows cannot be read",
            Self::DatabaseClosed => "the world database stopped",
            Self::TooManyNewPlayers => {
                "too many new players this hour (max_new_players_per_hour, or its share per address)"
            }
            Self::NoPlayerIds => "no player id left for a new player",
            Self::LastSession => "the player's sessions are used up",
            Self::NoPlayerLoads => "the server has no player loads",
            Self::NotRecorded => "the player's rows could not be recorded",
            Self::PlayerOfAnotherIdentity => "the player belongs to another identity this run",
        })
    }
}

/// Who plays this run: one live session per `PlayerId` (INV-28).
#[derive(Resource, Debug, Default)]
pub struct Sessions {
    /// Players online, with their player entity.
    online: BTreeMap<PlayerId, Entity>,
    /// Identities joining, with their link.
    joining: BTreeMap<IdentityKey, Entity>,
    /// Identities of the players online or whose saves are not all confirmed, with their player
    /// (without a world database, which holds the others, every identity of the run).
    known: BTreeMap<IdentityKey, PlayerId>,
    /// The other way round: whose each of these players is.
    identities: BTreeMap<PlayerId, IdentityKey>,
    /// Players that left, known until their saves are confirmed ([`forget_players_that_left`]).
    leaving: BTreeSet<PlayerId>,
    /// Players created in the current hour (`max_new_players_per_hour`).
    created: CreatedPlayers,
    /// Ids of a run without a world database (tests): nothing is saved.
    memory_ids: PlayerIds,
    /// Logins refused, by reason.
    refused: BTreeMap<JoinRefusal, u64>,
}

impl Sessions {
    /// The entity of `player`, while it is online.
    pub(crate) fn entity_of(&self, player: PlayerId) -> Option<Entity> {
        self.online.get(&player).copied()
    }

    /// `player` has a player entity.
    pub fn is_online(&self, player: PlayerId) -> bool {
        self.online.contains_key(&player)
    }

    /// Marks `player` online with its entity, as a spawn does (tests driving commands
    /// without a join).
    #[cfg(test)]
    pub(crate) fn mark_online(&mut self, player: PlayerId, entity: Entity) {
        self.online.insert(player, entity);
    }

    /// Records that `identity` is `player` this run, as a join does (tests driving commands
    /// without a join).
    #[cfg(test)]
    pub(crate) fn mark_known(&mut self, identity: IdentityKey, player: PlayerId) {
        self.know(identity, player);
    }

    /// Records that `identity` is `player`.
    fn know(&mut self, identity: IdentityKey, player: PlayerId) {
        self.identities.insert(player, identity.clone());
        self.known.insert(identity, player);
    }

    /// Whether this run knows `player` under another identity than `identity`.
    fn is_of_another(&self, player: PlayerId, identity: &IdentityKey) -> bool {
        self.identities
            .get(&player)
            .is_some_and(|known| known != identity)
    }

    /// The player entity of `player`, if online.
    pub fn player_entity(&self, player: PlayerId) -> Option<Entity> {
        self.online.get(&player).copied()
    }

    /// Players online.
    pub fn online(&self) -> usize {
        self.online.len()
    }

    /// Identities joining (their player loading).
    pub fn joining(&self) -> usize {
        self.joining.len()
    }

    /// The player of `identity`, if it is online or left with saves still unconfirmed.
    pub fn player_of(&self, identity: &IdentityKey) -> Option<PlayerId> {
        self.known.get(identity).copied()
    }

    /// The player entity `link` controls: its identity's player this run ([`Self::player_of`]),
    /// that player's entity if online ([`Self::player_entity`]), kept only when `owner_of`
    /// (its `ControlledBy` link) is `link` itself. Never a walk over the players (ADR 0029: the
    /// cost per link must not grow with the server's population). The owner check is what
    /// keeps a second link of an online identity (refused, quarantined, INV-28) from acting on
    /// the first link's player.
    pub(crate) fn player_of_link(
        &self,
        link: Entity,
        identity: Option<&LinkIdentity>,
        owner_of: impl Fn(Entity) -> Option<Entity>,
    ) -> Option<Entity> {
        let player = self.player_of(&identity?.0)?;
        let entity = self.player_entity(player)?;
        (owner_of(entity) == Some(link)).then_some(entity)
    }

    /// Logins refused this run.
    pub fn refused(&self) -> u64 {
        self.refused.values().sum()
    }

    /// Logins refused this run for `reason`.
    pub fn refused_for(&self, reason: JoinRefusal) -> u64 {
        self.refused.get(&reason).copied().unwrap_or(0)
    }

    /// Refuse-new: a second link of an identity joining or online gets no player.
    fn admit(&self, identity: &IdentityKey) -> Result<(), JoinRefusal> {
        if self.joining.contains_key(identity) {
            return Err(JoinRefusal::AlreadyJoining);
        }
        match self.known.get(identity) {
            Some(player) if self.online.contains_key(player) => Err(JoinRefusal::AlreadyOnline),
            _ => Ok(()),
        }
    }
}

/// Players created this hour, on the server's ticks: `max_new_players_per_hour` in all,
/// `max_new_players_per_hour_per_address` for each address.
#[derive(Debug, Default)]
struct CreatedPlayers {
    since: Tick,
    count: u32,
    /// Of those, how many from each address. Never a zero entry, so no more of them than players
    /// created.
    by_address: BTreeMap<IpAddr, u32>,
}

impl CreatedPlayers {
    /// Whether one more player may be created at `now`, which it counts: for `address` too,
    /// unless there is none to count ([`Joining::address`]).
    fn take(&mut self, now: Tick, address: Option<IpAddr>, limits: &JoinLimits) -> bool {
        if now.0.wrapping_sub(self.since.0) >= ticks_of_ms(HOUR_MS) {
            *self = Self {
                since: now,
                ..Self::default()
            };
        }
        let from_there = address.and_then(|address| self.by_address.get(&address));
        if self.count >= limits.max_new_players_per_hour
            || from_there.is_some_and(|&n| n >= limits.max_new_players_per_hour_per_address)
        {
            return false;
        }
        self.count += 1;
        if let Some(address) = address {
            *self.by_address.entry(address).or_insert(0) += 1;
        }
        true
    }
}

const HOUR_MS: u32 = 3_600_000;

/// On a link whose join waits (for its player's confirmations, a room in the load queue or
/// the load's answer).
#[derive(Component, Debug)]
pub(crate) struct Joining {
    identity: IdentityKey,
    /// The address a new player is counted for; none for the host and this machine's programs.
    address: Option<IpAddr>,
    started: Tick,
    /// The load in progress: dropping it (the link despawned) gives it up.
    load: Option<PendingPlayerLoad>,
    /// Ticks to wait before loading again after a transient error (`chunk_load_retry_ticks`,
    /// the same back-off as a chunk's: a failing database is not asked 30 times a second).
    retry_in: u32,
    /// The latest view distance the client asked for while joining (it asks once, when
    /// connected): applied to its chunk stream when the player spawns, never lost.
    view_request: Option<u8>,
    /// `ChunkSaves::player_events` when the load started: its answer is thrown away when
    /// the player's rows changed since (review of D5-5b2).
    load_events: u64,
    /// A player whose answer was thrown away: wait until nothing of it is unconfirmed
    /// before loading again.
    wait_for: Option<PlayerId>,
}

impl Joining {
    /// Keeps `chunks` as the view distance to apply at spawn (the latest wins, like
    /// `ChunkStream::request_view`; constant work per message).
    pub(crate) fn request_view(&mut self, chunks: u8) {
        self.view_request = Some(chunks);
    }
}

/// A join that succeeded: the player to spawn.
#[derive(Clone, Debug)]
struct Joined {
    player: PlayerId,
    session: PlayerSession,
    feet: SubBlockPos,
    /// Spawned at the spawn point, not at its saved feet: `placement::place_players` checks it
    /// either way, but lifts it there as far as it takes.
    at_spawn: bool,
    /// The snapshot its row holds now (`saves::LastSaved`).
    saved: PlayerSnapshot,
    /// The view distance the client asked for while joining.
    view_request: Option<u8>,
    /// Its stored role and grants: its rights at spawn.
    grants: StoredGrants,
    /// Its stored stacks.
    inventory: Inventory,
    /// What it had of its gauges.
    gauges: Vec<StoredGauge>,
    /// The statuses it had.
    statuses: Vec<StoredStatus>,
    /// What it waited for before it used items again.
    cooldowns: Vec<StoredCooldown>,
    /// The mode it is in.
    mode: KeptMode,
}

/// On a player entity: whose it is, and the session its save must carry (the session fence,
/// INV-29).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SessionPlayer {
    pub player: PlayerId,
    pub session: PlayerSession,
}

/// On a link, kept by Bevy: what it controls, which is its player alone. It gives the player of
/// a link where its identity is not at hand ([`Sessions::player_of_link`]), never by a walk over
/// the players.
pub(crate) type LinkControls = <ControlledBy as Relationship>::RelationshipTarget;

/// What a join does next.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one at a time, on the stack of the join it is of: a `Box` would save nothing"
)]
enum Step {
    Wait,
    Refuse(JoinRefusal),
    Spawn {
        player: PlayerId,
        session: PlayerSession,
        feet: SubBlockPos,
        /// Spawned at the spawn point, not at its saved feet (S4c-6).
        at_spawn: bool,
        /// The snapshot its row holds now.
        saved: PlayerSnapshot,
        /// Its stored role and grants (none for a new player).
        grants: StoredGrants,
        /// Its stored stacks (none for a new player).
        inventory: Inventory,
        /// What it had of its gauges (none for a new player).
        gauges: Vec<StoredGauge>,
        /// The statuses it had (none for a new player).
        statuses: Vec<StoredStatus>,
        /// What it waited for before it used items again (nothing for a new player).
        cooldowns: Vec<StoredCooldown>,
        /// The mode it is in.
        mode: KeptMode,
    },
}

/// Everything a join reads and changes.
#[derive(SystemParam)]
pub(crate) struct JoinContext<'w> {
    tick: Res<'w, Tick>,
    limits: Res<'w, JoinLimits>,
    spawn: Res<'w, SpawnPoint>,
    bodies: Res<'w, Bodies>,
    /// This run's roles (`None` in apps without commands: no rights, fail closed).
    rights: Option<Res<'w, ServerRights>>,
    edit_limits: Res<'w, EditLimits>,
    streaming: Res<'w, StreamingLimits>,
    sessions: ResMut<'w, Sessions>,
    saves: ResMut<'w, ChunkSaves>,
    ids: Option<ResMut<'w, PlayerIds>>,
    loads: Option<Res<'w, WorldPlayerLoads>>,
    database: Option<Res<'w, WorldDatabase>>,
    world_limits: Res<'w, WorldLimits>,
    /// The game's player character (`None`: players get no appearance).
    looks: Option<Res<'w, PlayerLooks>>,
    /// The packs' gauges (none in apps without content).
    gauges: Option<Res<'w, GaugeRules>>,
    gauge_names: Option<Res<'w, GaugeNames>>,
    /// The packs' statuses, among the rest of what the content does to bodies.
    body_rules: Option<Res<'w, BodyRules>>,
    /// What its items are, how many slots they have, and where they are worn.
    items: Option<Res<'w, Items>>,
    inventory_limits: Option<Res<'w, InventoryLimits>>,
    worn: Option<Res<'w, WornItems>>,
    clock: Res<'w, WorldClock>,
    modes: PlayModes<'w>,
    /// The mode of who has none kept.
    world_mode: Option<Res<'w, WorldMode>>,
}

/// Advances every join, once per tick: polls its load, starts it once the player's earlier
/// saves are confirmed, spawns the player or refuses the login (the client is told why).
pub(crate) fn advance_joins(
    // A joining link was `Ready`: it has a phase and a sender.
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &lightyear::prelude::RemoteId,
            &mut Joining,
            &mut LinkPhase,
            &mut MessageSender<PreGameToClient>,
        ),
    >,
    mut join: JoinContext<'_>,
    mut commands: Commands<'_, '_>,
) {
    for (link, remote, mut joining, mut phase, mut sender) in &mut links {
        let step = join.advance(&mut joining);
        let done = match step {
            Step::Wait => false,
            Step::Refuse(refusal) => {
                let refusal = join.refuse(&joining.identity, refusal);
                Refusal {
                    link,
                    phase: &mut phase,
                    sender: &mut sender,
                }
                .refuse(refusal.reason(), &mut commands);
                true
            }
            Step::Spawn {
                player,
                session,
                feet,
                at_spawn,
                saved,
                grants,
                inventory,
                gauges,
                statuses,
                cooldowns,
                mode,
            } => {
                let identity = joining.identity.clone();
                let joined = Joined {
                    player,
                    session,
                    feet,
                    at_spawn,
                    saved,
                    view_request: joining.view_request,
                    grants,
                    inventory,
                    gauges,
                    statuses,
                    cooldowns,
                    mode,
                };
                join.spawn_player(&mut commands, link, remote.0, &identity, joined);
                true
            }
        };
        if done {
            join.sessions.joining.remove(&joining.identity);
            commands.entity(link).remove::<Joining>();
        }
    }
}

/// A link that left during its join (despawned by lightyear): its identity is free again,
/// and its load, dropped with the component, is given up.
pub(crate) fn forget_join(
    trigger: On<'_, '_, Remove<Joining>>,
    joins: Query<'_, '_, &Joining>,
    mut sessions: ResMut<'_, Sessions>,
) {
    let Ok(joining) = joins.get(trigger.entity) else {
        return;
    };
    if sessions.joining.get(&joining.identity) == Some(&trigger.entity) {
        sessions.joining.remove(&joining.identity);
    }
}

/// A player despawned (its client left): its session ends. It stays known until its saves are
/// confirmed ([`forget_players_that_left`]).
pub(crate) fn end_session(
    trigger: On<'_, '_, Remove<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    mut sessions: ResMut<'_, Sessions>,
) {
    let Ok(session) = players.get(trigger.entity) else {
        return;
    };
    if sessions.online.get(&session.player) == Some(&trigger.entity) {
        sessions.online.remove(&session.player);
        sessions.leaving.insert(session.player);
    }
}

/// Every tick: forgets the players that left once the world database holds all of them, so that
/// what a run remembers follows the players present, not every identity that ever came. A player
/// that comes back is then loaded like any other; a load started before its last row was
/// confirmed is thrown away (`ChunkSaves::player_changed_since`). Without a world database
/// nothing else knows them: they stay.
pub(crate) fn forget_players_that_left(
    mut sessions: ResMut<'_, Sessions>,
    saves: Res<'_, ChunkSaves>,
    loads: Option<Res<'_, WorldPlayerLoads>>,
) {
    if loads.is_none() || sessions.leaving.is_empty() {
        return;
    }
    let Sessions {
        online,
        known,
        identities,
        leaving,
        ..
    } = &mut *sessions;
    leaving.retain(|player| {
        if online.contains_key(player) {
            return false;
        }
        if saves.is_player_unconfirmed(*player) {
            return true;
        }
        if let Some(identity) = identities.remove(player) {
            known.remove(&identity);
        }
        false
    });
}
