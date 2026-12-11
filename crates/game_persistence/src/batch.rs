//! [`TickBatch`]: what one server tick saves, committed in one `BEGIN IMMEDIATE` transaction
//! (ADR 0024's ordered stream; ADR 0006 amendments "chunk persistence design" and "player
//! persistence design"): its new players, their joins, its chunk edits and checkpoints, then
//! its player saves. After a crash the database holds every tick up to some tick, whole, and
//! none after it, so a player is never saved in a world state that was not saved.

use game_protocol::PlayerId;

use crate::chunk::{Checkpoint, JournalEdit};
use crate::player::{IdentityKey, PlayerSession, PlayerSnapshot};

/// A player allocated this tick (its first login): its `player`, `player_identity` and
/// `player_state` rows, the state at session [`PlayerSession::FIRST`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NewPlayer {
    pub id: PlayerId,
    pub identity: IdentityKey,
    /// Where it starts (the spawn point).
    pub snapshot: PlayerSnapshot,
}

/// A login of a player saved before: its session moves from `from` (the one the database
/// holds) to `to` (`from.next()`), so a save of an older session can never land after it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlayerJoin {
    pub player: PlayerId,
    pub from: PlayerSession,
    pub to: PlayerSession,
}

/// A player's state at the end of the tick, written only if its session is still `session`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlayerSave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub snapshot: PlayerSnapshot,
}

/// What a tick saves, in the order it is written: new players first (anything citing a
/// player comes after its row), then joins, the block edits in the order the server applied
/// them, the checkpoints chosen for the tick (each holding the chunk's bytes at the end of the
/// tick, every edit of the tick included), then the player saves.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TickBatch {
    pub new_players: Vec<NewPlayer>,
    pub joins: Vec<PlayerJoin>,
    pub edits: Vec<JournalEdit>,
    pub checkpoints: Vec<Checkpoint>,
    pub player_saves: Vec<PlayerSave>,
}

impl TickBatch {
    pub fn is_empty(&self) -> bool {
        self.new_players.is_empty()
            && self.joins.is_empty()
            && self.edits.is_empty()
            && self.checkpoints.is_empty()
            && self.player_saves.is_empty()
    }
}
