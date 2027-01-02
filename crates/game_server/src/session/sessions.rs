//! Who plays this run ([`Sessions`]), what says whose a player is ([`SessionPlayer`]), and why a login gets no
//! player ([`JoinRefusal`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;

use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use game_persistence::{IdentityKey, PlayerSession};
use game_protocol::{PlayerId, RefusalReason};
use game_sim::Tick;
use lightyear::prelude::ControlledBy;

use super::identity::LinkIdentity;
use super::ids::PlayerIds;
use super::limits::JoinLimits;
use crate::ticks::ticks_of_ms;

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
    pub(crate) online: BTreeMap<PlayerId, Entity>,
    /// Identities joining, with their link.
    pub(crate) joining: BTreeMap<IdentityKey, Entity>,
    /// Identities of the players online or whose saves are not all confirmed, with their player
    /// (without a world database, which holds the others, every identity of the run).
    pub(crate) known: BTreeMap<IdentityKey, PlayerId>,
    /// The other way round: whose each of these players is.
    pub(crate) identities: BTreeMap<PlayerId, IdentityKey>,
    /// Players that left, known until their saves are confirmed (`forget_players_that_left`).
    pub(crate) leaving: BTreeSet<PlayerId>,
    /// Players created in the current hour (`max_new_players_per_hour`).
    pub(crate) created: CreatedPlayers,
    /// Ids of a run without a world database (tests): nothing is saved.
    pub(crate) memory_ids: PlayerIds,
    /// Logins refused, by reason.
    pub(crate) refused: BTreeMap<JoinRefusal, u64>,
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

    /// Marks `player` online with its entity, as a spawn does (who makes a player without a join: the lab of the
    /// packs, tests driving commands).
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
    pub(crate) fn know(&mut self, identity: IdentityKey, player: PlayerId) {
        self.identities.insert(player, identity.clone());
        self.known.insert(identity, player);
    }

    /// Whether this run knows `player` under another identity than `identity`.
    pub(crate) fn is_of_another(&self, player: PlayerId, identity: &IdentityKey) -> bool {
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
    pub(crate) fn admit(&self, identity: &IdentityKey) -> Result<(), JoinRefusal> {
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
pub(crate) struct CreatedPlayers {
    since: Tick,
    count: u32,
    /// Of those, how many from each address. Never a zero entry, so no more of them than players
    /// created.
    by_address: BTreeMap<IpAddr, u32>,
}

impl CreatedPlayers {
    /// Whether one more player may be created at `now`, which it counts: for `address` too,
    /// unless there is none to count (`Joining::address`).
    pub(crate) fn take(&mut self, now: Tick, address: Option<IpAddr>, limits: &JoinLimits) -> bool {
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

/// On a player entity: whose it is, and the session its save must carry (the session fence,
/// INV-29). Whoever has one is in a realm.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
#[require(crate::realm::InRealm)]
pub struct SessionPlayer {
    pub player: PlayerId,
    pub session: PlayerSession,
}

/// On a link, kept by Bevy: what it controls, which is its player alone. It gives the player of
/// a link where its identity is not at hand ([`Sessions::player_of_link`]), never by a walk over
/// the players.
pub(crate) type LinkControls = <ControlledBy as Relationship>::RelationshipTarget;
