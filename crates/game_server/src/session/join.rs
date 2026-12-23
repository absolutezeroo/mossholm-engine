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

use crate::appearance::{AppearanceRequest, PlayerLooks, default_appearance};
use game_net::PlayerAppearance;
use std::collections::BTreeMap;
use std::fmt;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_net::{held_input, replicated_player};
use game_persistence::{
    DbError, IdentityKey, NewPlayer, PendingPlayerLoad, PlayerJoin, PlayerLoadAnswer, PlayerLookup,
    PlayerSession, PlayerSnapshot, StoredGrants, StoredPlayer, TryLoadError,
};
use game_protocol::{MoveInput, PlayerId, PreGameToClient, RefusalReason};
use game_sim::{MoveAbilities, MoveState, TICK_HZ, Tick, player_bundle};
use game_voxel::SubBlockPos;
use lightyear::prelude::{MessageSender, PeerId, ReplicationSender};

use super::LinkIdentity;
use super::ids::PlayerIds;
use super::move_abilities;
use super::placement::{DEFAULT_MAX_RISE_BLOCKS, Placing, in_world};
use super::pre_game::{LinkPhase, Refusal};
use super::saves::{DEFAULT_SAVE_INTERVAL_TICKS, LastSaved};
use crate::commands::{ServerRights, SessionGrants, StoredRights};
use crate::edit::{EditLimiter, EditLimits};
use crate::streaming::{ChunkStream, StreamingLimits};
use crate::world::{ChunkSaves, SpawnPoint, WorldDatabase, WorldLimits, WorldPlayerLoads};

#[cfg(test)]
mod tests;

/// Default of `player_load_timeout_ms` in `server.ron`: how long a join may wait for its
/// player's load (and for the confirmation of the player's earlier saves).
pub const DEFAULT_PLAYER_LOAD_TIMEOUT_MS: u32 = 10_000;
/// Range of `player_load_timeout_ms`.
pub const PLAYER_LOAD_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 100..=120_000;

/// How long a join may take, from `server.ron` (`ServerConfig::join_limits`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct JoinLimits {
    /// Server ticks a join may wait before its login is refused.
    pub load_timeout_ticks: u32,
    /// Blocks a returning player found inside blocks may be lifted (`player_max_rise_blocks`,
    /// `placement.rs`).
    pub max_rise_blocks: u32,
    /// Server ticks between two interval saves of a player (`player_save_interval_ticks`,
    /// `saves.rs`).
    pub save_interval_ticks: u32,
    /// Server ticks a connected client may take to answer `Ready` (`pre_game_timeout_ms`,
    /// `pre_game.rs`, step N8-4).
    pub pre_game_timeout_ticks: u32,
    /// A link is refused at this many out-of-turn pre-game messages
    /// (`pre_game_violation_limit`).
    pub pre_game_violation_limit: u32,
}

impl Default for JoinLimits {
    fn default() -> Self {
        Self::from_timeout_ms(DEFAULT_PLAYER_LOAD_TIMEOUT_MS)
    }
}

impl JoinLimits {
    /// The limits of a timeout of `ms` milliseconds, rounded up to whole ticks (at least 1).
    pub fn from_timeout_ms(ms: u32) -> Self {
        Self {
            load_timeout_ticks: ticks_of_ms(ms),
            max_rise_blocks: DEFAULT_MAX_RISE_BLOCKS,
            save_interval_ticks: DEFAULT_SAVE_INTERVAL_TICKS,
            pre_game_timeout_ticks: ticks_of_ms(super::pre_game::DEFAULT_PRE_GAME_TIMEOUT_MS),
            pre_game_violation_limit: super::pre_game::DEFAULT_PRE_GAME_VIOLATION_LIMIT,
        }
    }
}

/// `ms` milliseconds in whole server ticks, rounded up (at least 1).
pub fn ticks_of_ms(ms: u32) -> u32 {
    // From the exact rate, not `TICK_DURATION` (truncated to the nanosecond, it would make
    // 10 s last 300.000003 ticks, rounded up to 301).
    let ticks = (u64::from(ms) * u64::from(TICK_HZ)).div_ceil(1_000).max(1);
    u32::try_from(ticks).unwrap_or(u32::MAX)
}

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
    /// Identities resolved this run (created or loaded), with their player.
    known: BTreeMap<IdentityKey, PlayerId>,
    /// Ids of a run without a world database (tests): nothing is saved.
    memory_ids: PlayerIds,
    /// Logins refused, by reason.
    refused: BTreeMap<JoinRefusal, u64>,
}

impl Sessions {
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
        self.known.insert(identity, player);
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

    /// The player `identity` resolved to this run, if it did.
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

/// On a link whose join waits (for its player's confirmations, a room in the load queue or
/// the load's answer).
#[derive(Component, Debug)]
pub(crate) struct Joining {
    identity: IdentityKey,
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
    /// Its stored role and grants (step D5-5b2): its rights at spawn.
    grants: StoredGrants,
}

/// On a player entity: whose it is, and the session its save must carry (the session fence,
/// INV-29).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SessionPlayer {
    pub player: PlayerId,
    pub session: PlayerSession,
}

/// What a load's answer leads to: a step, or another load after the back-off.
enum Answered {
    Step(Step),
    Retry,
    /// The answer predates a row of its player (recorded or confirmed since the load
    /// started): thrown away, loaded again once that player is confirmed.
    Stale(PlayerId),
}

/// What a join does next.
#[derive(Debug)]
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
    },
}

/// Everything a join reads and changes.
#[derive(SystemParam)]
pub(crate) struct JoinContext<'w> {
    tick: Res<'w, Tick>,
    limits: Res<'w, JoinLimits>,
    spawn: Res<'w, SpawnPoint>,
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
}

impl JoinContext<'_> {
    /// Starts the join of `link` (identity `identity`, netcode peer `peer`, the view
    /// distance its client asked for before `Ready`): refused (counted and logged here, told to
    /// the client by the caller), done at once (no world database), or left to
    /// [`advance_joins`].
    pub(crate) fn start(
        &mut self,
        commands: &mut Commands<'_, '_>,
        link: Entity,
        peer: PeerId,
        identity: IdentityKey,
        view_request: Option<u8>,
    ) -> Result<(), JoinRefusal> {
        if let Err(refusal) = self.sessions.admit(&identity) {
            return Err(self.refuse(&identity, refusal));
        }
        if self.saves.halted() {
            return Err(self.refuse(&identity, JoinRefusal::SavesHalted));
        }
        if self.loads.is_none() {
            if self.database.is_some() {
                // Never: both binaries insert the loads with the database.
                error!("the world database has no player loads: logins are refused");
                return Err(self.refuse(&identity, JoinRefusal::NoPlayerLoads));
            }
            // No world database: nothing is saved, an identity is a player of this run only.
            let player = match self.sessions.known.get(&identity) {
                Some(&player) => Some(player),
                None => self.sessions.memory_ids.allocate(),
            };
            let Some(player) = player else {
                return Err(self.refuse(&identity, JoinRefusal::NoPlayerIds));
            };
            self.sessions.known.insert(identity.clone(), player);
            let feet = self.spawn.0;
            let joined = Joined {
                player,
                session: PlayerSession::FIRST,
                feet,
                at_spawn: true,
                // Nothing is saved without a world database: never differs.
                saved: PlayerSnapshot {
                    pos: feet,
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
                view_request,
                grants: StoredGrants::default(),
            };
            self.spawn_player(commands, link, peer, &identity, joined);
            return Ok(());
        }
        self.sessions.joining.insert(identity.clone(), link);
        commands.entity(link).insert(Joining {
            identity,
            started: *self.tick,
            load: None,
            retry_in: 0,
            view_request,
            load_events: 0,
            wait_for: None,
        });
        Ok(())
    }

    /// The next step of a join: its load's answer, or the load started once the player's
    /// earlier saves are confirmed.
    fn advance(&mut self, joining: &mut Joining) -> Step {
        if self.saves.halted() {
            return Step::Refuse(JoinRefusal::SavesHalted);
        }
        if self.tick.0.wrapping_sub(joining.started.0) >= self.limits.load_timeout_ticks {
            return Step::Refuse(JoinRefusal::Timeout);
        }
        if let Some(pending) = joining.load.take() {
            return match pending.try_answer() {
                Ok(answer) => match self.answered(&joining.identity, answer, joining.load_events) {
                    Answered::Step(step) => step,
                    Answered::Retry => {
                        joining.retry_in = self.world_limits.load_retry_ticks();
                        Step::Wait
                    }
                    Answered::Stale(player) => {
                        joining.wait_for = Some(player);
                        Step::Wait
                    }
                },
                Err(pending) => {
                    joining.load = Some(pending);
                    Step::Wait
                }
            };
        }
        if joining.retry_in > 0 {
            joining.retry_in -= 1;
            return Step::Wait;
        }
        if let Some(player) = joining.wait_for {
            if self.saves.is_player_unconfirmed(player) {
                return Step::Wait;
            }
            joining.wait_for = None;
        }
        if let Some(&player) = self.sessions.known.get(&joining.identity) {
            if self.sessions.online.contains_key(&player) {
                return Step::Refuse(JoinRefusal::AlreadyOnline);
            }
            // Its row would be older than what the server holds (INV-28).
            if self.saves.is_player_unconfirmed(player) {
                return Step::Wait;
            }
        }
        let Some(loads) = &self.loads else {
            return Step::Refuse(JoinRefusal::NoPlayerLoads);
        };
        match loads.0.try_load(joining.identity.clone()) {
            Ok(pending) => {
                joining.load_events = self.saves.player_events();
                joining.load = Some(pending);
                Step::Wait
            }
            // Shared with the chunk loads: tried again next tick, within the timeout.
            Err(TryLoadError::Full) => Step::Wait,
            Err(TryLoadError::Closed) => Step::Refuse(JoinRefusal::DatabaseClosed),
        }
    }

    fn answered(
        &mut self,
        identity: &IdentityKey,
        answer: PlayerLoadAnswer,
        load_events: u64,
    ) -> Answered {
        Answered::Step(match answer {
            Ok(PlayerLookup::Absent) => {
                if self.sessions.known.contains_key(identity) {
                    // Created this run and confirmed, yet not found: never create it again.
                    error!(
                        provider = identity.provider().as_db(),
                        "a player created this run is missing from the world database"
                    );
                    return Answered::Step(Step::Refuse(JoinRefusal::Corrupt));
                }
                self.create(identity)
            }
            Ok(PlayerLookup::Found(stored))
                if self.saves.player_changed_since(stored.player, load_events) =>
            {
                debug!(
                    player_id = stored.player.get(),
                    "a player load predates a row of the player: loaded again"
                );
                return Answered::Stale(stored.player);
            }
            Ok(PlayerLookup::Found(stored)) => {
                // The wait for confirmations covers this identity's player only: a player this
                // run knows under another identity may have been read before that identity's
                // join was committed (a stale session would fail the commit and halt the saves).
                // ponytail: refused until identities are linked (the LAN step); then date the
                // load against the player's latest recorded row instead.
                let other = self
                    .sessions
                    .known
                    .iter()
                    .any(|(known, &player)| player == stored.player && known != identity);
                if other {
                    Step::Refuse(JoinRefusal::PlayerOfAnotherIdentity)
                } else {
                    self.rejoin(identity, stored)
                }
            }
            Err(DbError::Corrupt { .. }) => Step::Refuse(JoinRefusal::Corrupt),
            Err(DbError::Closed) => Step::Refuse(JoinRefusal::DatabaseClosed),
            Err(e) => {
                // Transient (a lock held elsewhere, an I/O error): loaded again after the
                // back-off, within the timeout.
                debug!(error = %e, "a player load failed: tried again");
                return Answered::Retry;
            }
        })
    }

    /// A first login: a new player at the spawn point, its rows in this tick's batch.
    fn create(&mut self, identity: &IdentityKey) -> Step {
        let Some(player) = self.ids.as_mut().and_then(|ids| ids.allocate()) else {
            if self.ids.is_none() {
                error!("the server has no player id allocator: new players are refused");
            }
            return Step::Refuse(JoinRefusal::NoPlayerIds);
        };
        let feet = self.spawn.0;
        let saved = PlayerSnapshot {
            pos: feet,
            yaw: 0,
            flying: false,
            noclip: false,
        };
        let row = NewPlayer {
            player,
            identity: identity.clone(),
            snapshot: saved,
        };
        // An id allocated but never written is simply never used: ids are not reused.
        if !self.saves.record_new_player(row) {
            return Step::Refuse(JoinRefusal::NotRecorded);
        }
        self.sessions.known.insert(identity.clone(), player);
        Step::Spawn {
            player,
            session: PlayerSession::FIRST,
            feet,
            at_spawn: true,
            saved,
            grants: StoredGrants::default(),
        }
    }

    /// A player saved before: its session bump in this tick's batch, spawned where it was.
    fn rejoin(&mut self, identity: &IdentityKey, stored: StoredPlayer) -> Step {
        if self.sessions.online.contains_key(&stored.player) {
            return Step::Refuse(JoinRefusal::AlreadyOnline);
        }
        let Some(join) = PlayerJoin::new(stored.player, stored.session) else {
            return Step::Refuse(JoinRefusal::LastSession);
        };
        if !self.saves.record_join(join) {
            // Something of it is not confirmed: never here today (an identity waits for its
            // own player's confirmations before loading, and another identity's player is
            // refused above); loaded again next tick, within the timeout.
            return Step::Wait;
        }
        self.sessions.known.insert(identity.clone(), stored.player);
        // Step S4c-6: a saved position outside the world goes to the spawn point; any other
        // is checked once its chunks are in the world (`placement.rs`).
        // ponytail: S4c-8 restores the flying mode.
        let saved = stored.snapshot.pos;
        let (feet, at_spawn) = if in_world(saved) {
            (saved, false)
        } else {
            warn!(
                player_id = stored.player.get(),
                "a returning player was saved outside the world: moved to the spawn point"
            );
            (self.spawn.0, true)
        };
        Step::Spawn {
            player: stored.player,
            session: join.to(),
            feet,
            at_spawn,
            saved: stored.snapshot,
            grants: stored.grants,
        }
    }

    /// Spawns `player`, controlled and predicted by `link`'s client only, with the movement
    /// abilities its rights give (step D5-5d: `mossholm.fly` and its role's fly speed quota), and
    /// gives the link its rights, its edit rate limiter and its [`ChunkStream`] (the client
    /// never asks for chunks, INV-18).
    fn spawn_player(
        &mut self,
        commands: &mut Commands<'_, '_>,
        link: Entity,
        peer: PeerId,
        identity: &IdentityKey,
        joined: Joined,
    ) {
        let Joined {
            player,
            session,
            feet,
            at_spawn,
            saved,
            view_request,
            grants,
        } = joined;
        // Its rights (step D5-5b2): from what the world database holds of it. Without the
        // server's rights (an app without commands), none: fail closed, no flight.
        let rights = self.rights.as_ref().map(|server| {
            server.rights_for(
                identity.provider(),
                Some(player),
                &grants,
                crate::commands::now_ms(),
            )
        });
        let abilities = match (&self.rights, &rights) {
            (Some(server), Some(rights)) => move_abilities(server, rights),
            _ => MoveAbilities::default(),
        };
        // `insert` after the bundle: it already holds a default `MoveAbilities`, and a bundle
        // with a component twice panics.
        let entity = commands
            .spawn((
                player_bundle(feet),
                replicated_player(link, peer),
                SessionPlayer { player, session },
                LastSaved(saved),
                AppearanceRequest::default(),
            ))
            .insert(abilities)
            .id();
        // The game's default look until its client declares one (ADR 0043 amendment: sent at
        // every connection, never stored).
        if let Some(look) = self
            .looks
            .as_deref()
            .and_then(|looks| default_appearance(&looks.0))
        {
            commands.entity(entity).insert(PlayerAppearance(look));
        }
        // Step D5-8c (ADR 0031): a player saved noclipping (it was flying too: noclip only
        // while flying) comes back noclipping only if it may still fly and noclip; then it
        // skips the inside-blocks check (blocks are where a noclipper may be: `Placing`'s
        // noclip variant never lifts it, but still sends it to the spawn point next to a chunk
        // that will never load, or past the timeout), and the simulation's stay-inside rule
        // keeps it noclipping there. Otherwise it is placed like anyone (lifted out, or to the
        // spawn point).
        let noclip = saved.noclip && saved.flying && abilities.noclip && abilities.fly;
        commands.entity(entity).insert(if at_spawn {
            Placing::at_spawn(*self.tick)
        } else {
            Placing {
                since: *self.tick,
                noclip,
                at_spawn: false,
            }
        });
        // Step S4c-8: a player saved flying comes back flying, if it may still fly (the grant
        // is its rights', never the row's: step D5-5d). It holds the fly bit (and the noclip
        // mode, above) and its heading until its client's inputs cover the simulated ticks
        // (`game_net::held_input` prefills lightyear's input buffer: its first message would
        // otherwise reset the input to the default, and the player fell for the ticks the
        // client runs ahead); its client seeds its toggles from the replicated `MoveState`.
        if saved.flying && abilities.fly {
            let modes = if noclip { MoveInput::NOCLIP } else { 0 };
            let input = MoveInput {
                yaw: saved.yaw,
                buttons: MoveInput::FLY,
                fly_speed: 0,
                modes,
            };
            commands.entity(entity).insert((
                MoveState {
                    prev_buttons: MoveInput::FLY,
                    prev_modes: modes,
                    ..MoveState::default()
                },
                held_input(*self.tick, input),
            ));
        }
        let mut stream = ChunkStream::new(&self.streaming);
        if let Some(chunks) = view_request {
            stream.request_view(chunks);
        }
        // `ReplicationSender` only now (step N8-3, review): a link replicates nothing before
        // its player exists, not even the other players (lightyear admits a link into
        // replication when it gains the sender, and then sends what already exists).
        commands.entity(link).insert((
            EditLimiter::new(*self.tick, &self.edit_limits),
            stream,
            ReplicationSender,
        ));
        // Its rights, and what the world database holds of it kept on the link for the
        // commands that change it (`session::follow_rights` keeps the abilities in step).
        if let Some(rights) = rights {
            commands.entity(link).insert(rights);
        }
        commands
            .entity(link)
            .insert((StoredRights(grants), SessionGrants::default()));
        self.sessions.online.insert(player, entity);
        // The provider, never the subject (the netcode id of a development client is one).
        info!(
            provider = identity.provider().as_db(),
            player = player.get(),
            session = session.get(),
            can_fly = abilities.fly,
            max_fly_speed = abilities.max_fly_speed,
            "player joined: spawned, chunk stream started"
        );
    }

    /// Counts and logs a refused login: `warn` for what an operator must see (a damaged or
    /// stopped database, a timeout, a missing resource), `debug` otherwise. Returns `refusal`,
    /// which the caller tells the client.
    fn refuse(&mut self, identity: &IdentityKey, refusal: JoinRefusal) -> JoinRefusal {
        let count = self.sessions.refused.entry(refusal).or_default();
        *count = count.saturating_add(1);
        let provider = identity.provider().as_db();
        match refusal {
            JoinRefusal::AlreadyJoining | JoinRefusal::AlreadyOnline | JoinRefusal::SavesHalted => {
                debug!(provider, %refusal, "login refused: no player");
            }
            JoinRefusal::Timeout
            | JoinRefusal::Corrupt
            | JoinRefusal::DatabaseClosed
            | JoinRefusal::NoPlayerIds
            | JoinRefusal::LastSession
            | JoinRefusal::NoPlayerLoads
            | JoinRefusal::NotRecorded
            | JoinRefusal::PlayerOfAnotherIdentity => {
                warn!(provider, %refusal, "login refused: no player");
            }
        }
        refusal
    }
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

/// A player despawned (its client left): its session ends.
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
    }
}
