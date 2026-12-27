//! What a player waits for before they use some items again (`player_cooldown`), by the name of what those
//! items share. One no item has any more is handed back as it was, for the server to save again.

use game_protocol::PlayerId;

use super::{PlayerSession, valid_name};
use crate::DbError;

/// The longest name of a cooldown (`player_cooldown.name`), in bytes: an item's.
pub const MAX_COOLDOWN_NAME_LEN: usize = 96;
/// The most ticks one may last.
pub const MAX_COOLDOWN_TICKS: u32 = i32::MAX as u32;
/// The most a player is saved with.
pub const MAX_SAVED_COOLDOWNS: usize = 64;

/// A cooldown under way.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredCooldown {
    /// `pack:name`.
    pub name: String,
    /// The ticks left, from 1 to `lasts`.
    pub left: u32,
    /// The ticks it lasts in all.
    pub lasts: u32,
}

impl StoredCooldown {
    /// Whether the table takes it.
    pub(crate) fn valid(&self) -> bool {
        valid_name(&self.name, MAX_COOLDOWN_NAME_LEN)
            && (1..=self.lasts).contains(&self.left)
            && self.lasts <= MAX_COOLDOWN_TICKS
    }

    /// One read from `player_cooldown`: its name, what is left of it and what it lasts.
    pub(crate) fn from_db(
        (name, left, lasts): (Option<String>, i64, i64),
    ) -> Result<Self, DbError> {
        let read = || {
            Some(Self {
                name: name?,
                left: u32::try_from(left).ok()?,
                lasts: u32::try_from(lasts).ok()?,
            })
        };
        read().filter(Self::valid).ok_or_else(|| {
            DbError::corrupt(
                "player_cooldown",
                format!("a cooldown that is none, {left} ticks left of {lasts}"),
            )
        })
    }
}

/// Every cooldown of a player at the end of the tick, in place of all they had, written only if its session
/// is still `session`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CooldownSave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub cooldowns: Vec<StoredCooldown>,
}
