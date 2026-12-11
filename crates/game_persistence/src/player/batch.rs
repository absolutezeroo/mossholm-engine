//! What one server tick saves of its players (the player part of `crate::TickBatch`, step
//! S4c-2; ADR 0006 amendment "player persistence design"): new players, joins and saves.

use game_protocol::PlayerId;

use super::{IdentityKey, PlayerSession, PlayerSnapshot};

/// A player allocated this tick (its first login): its `player`, `player_identity` and
/// `player_state` rows, the state at session [`PlayerSession::FIRST`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NewPlayer {
    pub player: PlayerId,
    pub identity: IdentityKey,
    /// Where it starts (the spawn point).
    pub snapshot: PlayerSnapshot,
}

/// A login of a player saved before: its session moves from [`PlayerJoin::from`] (the one the
/// database holds) to [`PlayerJoin::to`], always `from.next()`, so a save of an older session
/// can never land after it. Built only by [`PlayerJoin::new`], so `to` cannot be anything else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlayerJoin {
    player: PlayerId,
    from: PlayerSession,
    to: PlayerSession,
}

impl PlayerJoin {
    /// The join of `player`, whose session in the database is `from`. `None` once `from` is
    /// the last session (`u32::MAX` logins of one player).
    #[must_use]
    pub const fn new(player: PlayerId, from: PlayerSession) -> Option<Self> {
        match from.next() {
            Some(to) => Some(Self { player, from, to }),
            None => None,
        }
    }

    /// The player who joins.
    pub const fn player(self) -> PlayerId {
        self.player
    }

    /// The session the database must hold for the join to be written.
    pub const fn from(self) -> PlayerSession {
        self.from
    }

    /// The session the join starts: `from.next()`.
    pub const fn to(self) -> PlayerSession {
        self.to
    }
}

/// A player's state at the end of the tick, written only if its session is still `session`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlayerSave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub snapshot: PlayerSnapshot,
}
