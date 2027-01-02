//! [`RealmId`]: which of a world's realms a row is of (ADR 0109).
//!
//! The main realm is all that a world made before realms has: its rows keep the keys they always had, and it has no row of
//! its own. Another is made of what the server asks ([`NewRealm`]) the first time it opens, and is what it was made of
//! ever after ([`StoredRealm`]): the pack that describes it may change, the ground under what was built does not.

use std::sync::Arc;

use game_protocol::PlayerId;

use crate::DbError;

mod ends;

pub use ends::{Brought, LeftRealms, RealmEnds};

/// The most players that a realm lets in, when it does not let in anyone.
pub const MAX_REALM_MEMBERS: usize = 64;

/// The most bytes of a land: what its table takes.
pub const MAX_STORED_LAND_BYTES: usize = 16 * 1024 * 1024;

/// The number of a realm in its world: 0 for the main one, and for each of the others one that is never given
/// again.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct RealmId(u32);

impl RealmId {
    /// The realm every world has.
    pub const MAIN: Self = Self(0);

    /// The largest number. What a container's stacks are owned by sets it (`item::cell_id`): 42 bits name a cell
    /// of the world, and one more is taken by counting from 1, so the largest id stays within an `i64`.
    pub const MOST: u32 = (1 << 21) - 2;

    /// `None` past [`Self::MOST`].
    pub const fn new(number: u32) -> Option<Self> {
        if number <= Self::MOST {
            Some(Self(number))
        } else {
            None
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub const fn is_main(self) -> bool {
        self.0 == 0
    }
}

/// What generates a realm, as the server writes it: bytes that mean something in their format alone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredLand {
    /// 1 or more.
    pub format: u8,
    /// Shared by whoever holds it: it may be some megabytes.
    pub data: Arc<[u8]>,
}

/// A realm to be opened ([`crate::Request::OpenRealm`]): found by its name and its key, and made of all the rest where there
/// is none.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NewRealm {
    /// The file that describes it, `pack:name`.
    pub name: String,
    /// Whose it is among those of one file; empty for the only one of a file.
    pub key: String,
    pub seed: u64,
    pub land: StoredLand,
    /// The version of the generator that makes its land.
    pub generator: u32,
    /// The world's clock.
    pub made: u64,
    /// `None` for one that is kept.
    pub ends: Option<RealmEnds>,
    /// Who may enter it from now on, be it made or found, [`MAX_REALM_MEMBERS`] at most, anyone if there is none; `None`: as it
    /// was, anyone in one that is made.
    pub members: Option<Vec<PlayerId>>,
    /// The one player it is for if it is made now and `members` says nobody: alone to enter it, until somebody says otherwise.
    pub belongs_to: Option<PlayerId>,
    /// Whether it is made if there is none; else [`DbError::NoRealm`].
    pub may_make: bool,
}

/// The most bytes of the name of a realm, and of its key: what its table takes.
pub(crate) const MAX_STORED_NAME_BYTES: usize = 64;

/// A realm that may be entered, as one asks for it to be opened again: a row says only its number.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NamedRealm {
    pub id: RealmId,
    /// As [`NewRealm::name`] and [`NewRealm::key`].
    pub name: String,
    pub key: String,
}

impl NamedRealm {
    /// That of a row `id`, `name`, `key`, whose texts are `None` past [`MAX_STORED_NAME_BYTES`].
    pub(crate) fn from_db(
        (id, name, key): (i64, Option<String>, Option<String>),
    ) -> Result<Self, DbError> {
        let realm = u32::try_from(id).ok().and_then(RealmId::new);
        match (realm, name, key) {
            (Some(id), Some(name), Some(key)) => Ok(Self { id, name, key }),
            _ => Err(DbError::corrupt(
                "realm",
                format!("the realm {id} has no number, name or key that one may have"),
            )),
        }
    }
}

/// A realm of the world, as it was made.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredRealm {
    pub id: RealmId,
    pub name: String,
    pub key: String,
    pub seed: u64,
    pub land: StoredLand,
    pub generator: u32,
    pub made: u64,
    /// As [`NewRealm::ends`] said when it was made.
    pub ends: Option<RealmEnds>,
    /// Who may enter it, by number: anyone if there is none.
    pub members: Vec<PlayerId>,
}

#[cfg(test)]
mod tests;
