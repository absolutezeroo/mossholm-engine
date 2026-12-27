//! The mode a player is in and the sets of slots their other modes hold (`player_mode`, `player_inventory`; ADR
//! 0099), by name: one no pack has any more is handed back as it was, for the server to save again. The stacks
//! of a set put aside are [`crate::ItemOwner::Aside`]'s.

use std::num::NonZeroU8;

use game_protocol::PlayerId;

use super::{PlayerSession, valid_name};
use crate::{DbError, StoredStack};

/// The longest name of a mode or of a set of slots, in bytes.
pub const MAX_MODE_NAME_LEN: usize = 64;
/// The most sets with stacks a player has aside: a bound on what a load allocates, far above any.
pub const MAX_ASIDE_SETS: usize = 32;

/// The mode of a player, and what they have aside.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredMode {
    /// Its full name; `None` follows the world's.
    pub mode: Option<String>,
    /// The set of slots their own stacks are, empty for the one without a name.
    pub holds: String,
    /// The sets put aside, in the order of their numbers.
    pub aside: Vec<StoredAside>,
}

/// A set of slots put aside.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredAside {
    pub number: NonZeroU8,
    /// Empty for the one without a name.
    pub name: String,
    /// Its stacks, in slot order.
    pub items: Vec<StoredStack>,
}

/// The mode of a player at the end of the tick, and the names of all the sets it has aside, in place of what
/// the database held, written only if its session is still `session`. The stacks move by the tick's own
/// [`crate::ItemOp`]s.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ModeSave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub mode: Option<String>,
    pub holds: String,
    pub aside: Vec<(NonZeroU8, String)>,
}

impl ModeSave {
    /// Whether the tables take it.
    pub(crate) fn valid(&self) -> bool {
        self.mode.as_deref().is_none_or(is_mode)
            && is_set(&self.holds)
            && self.aside.len() <= MAX_ASIDE_SETS
            && (self.aside.iter()).all(|(_, name)| is_set(name) && *name != self.holds)
            && (1..).zip(&self.aside).all(|(next, (number, name))| {
                (self.aside.iter().skip(next)).all(|(other, set)| other != number && set != name)
            })
    }
}

/// The columns of `player_mode`, each `None` once longer than a name, and whether it has a mode.
pub(crate) type ModeRow = (bool, Option<String>, Option<String>);

impl StoredMode {
    /// One read from `player_mode`; what is aside is read after it.
    pub(crate) fn from_db((has_mode, mode, holds): ModeRow) -> Result<Self, DbError> {
        let corrupt = |what: &str| DbError::corrupt("player_mode", what.to_owned());
        if has_mode != mode.is_some() || !mode.as_deref().is_none_or(is_mode) {
            return Err(corrupt("not the name of a mode"));
        }
        let holds = (holds.filter(|holds| is_set(holds)))
            .ok_or_else(|| corrupt("not the name of a set of slots"))?;
        Ok(Self {
            mode,
            holds,
            aside: Vec::new(),
        })
    }
}

impl StoredAside {
    /// One read from `player_inventory`, without its stacks.
    pub(crate) fn from_db(number: i64, name: Option<String>) -> Result<Self, DbError> {
        let number = u8::try_from(number).ok().and_then(NonZeroU8::new);
        let name = name.filter(|name| is_set(name));
        match (number, name) {
            (Some(number), Some(name)) => Ok(Self {
                number,
                name,
                items: Vec::new(),
            }),
            _ => Err(DbError::corrupt(
                "player_inventory",
                "not a set of slots".to_owned(),
            )),
        }
    }
}

fn is_mode(name: &str) -> bool {
    valid_name(name, MAX_MODE_NAME_LEN)
}

fn is_set(name: &str) -> bool {
    name.is_empty() || is_mode(name)
}
