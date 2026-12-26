//! The statuses a player has (`player_status`, ADR 0086), by the status's name. What each does is the
//! content's; one no pack has any more is handed back as it was, for the server to save again.

use game_protocol::PlayerId;

use super::{PlayerSession, valid_name};
use crate::DbError;

/// The longest status name (`player_status.status`), in bytes.
pub const MAX_STATUS_NAME_LEN: usize = 64;
/// The most ticks a status may still last.
pub const MAX_STATUS_LEFT: u32 = i32::MAX as u32;
/// The most statuses a player is saved with, those of packs taken away since included.
pub const MAX_SAVED_STATUSES: usize = 256;

/// A status a player has.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredStatus {
    /// Its full name, `pack:name`.
    pub status: String,
    /// How many times it counts, from 1.
    pub times: u8,
    /// The ticks it still lasts, from 1; `None`: something else ends it.
    pub left: Option<u32>,
}

impl StoredStatus {
    /// Whether the table takes it.
    pub(crate) fn valid(&self) -> bool {
        valid_name(&self.status, MAX_STATUS_NAME_LEN)
            && self.times > 0
            && (self.left).is_none_or(|left| (1..=MAX_STATUS_LEFT).contains(&left))
    }

    /// One read from `table`: its name, its times and what is left of it.
    pub(crate) fn from_db(
        table: &'static str,
        (status, times, left): (Option<String>, i64, Option<i64>),
    ) -> Result<Self, DbError> {
        let read = || {
            Some(Self {
                status: status?,
                times: u8::try_from(times).ok()?,
                left: left.map(u32::try_from).transpose().ok()?,
            })
        };
        read()
            .filter(Self::valid)
            .ok_or_else(|| DbError::corrupt(table, format!("a status that is none, {times} times")))
    }
}

/// Every status a player has at the end of the tick, in place of all it had, written only if its
/// session is still `session`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StatusSave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub statuses: Vec<StoredStatus>,
}
