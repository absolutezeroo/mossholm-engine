//! The end of a realm made on demand (ADR 0109): how long it lasts once it is left, and what becomes of what players brought there.

use super::RealmId;

/// How a realm ends, as its file said when it was made: its pack may be gone by then.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RealmEnds {
    /// How long it lasts once nobody is in it, in ticks of the world's clock.
    pub lasts: u64,
    pub brought: Brought,
}

/// Which realms nobody is in any more ([`crate::Request::LeaveRealms`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LeftRealms {
    /// Those the last run left open, or stopped with: at start-up.
    Open,
    One(RealmId),
    /// The one of that name and key, if it is not open.
    Named {
        name: String,
        key: String,
    },
}

/// What becomes of what players brought in a realm and is there still as it ends. What nobody brought goes with it. Its number in
/// the database (`realm.brought`) is append only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Brought {
    Destroyed,
    /// Held for each of them, `ticks` of the world's clock.
    Held {
        ticks: u64,
    },
    /// Likewise, and given back without being asked for, as they have room.
    GivenBack {
        ticks: u64,
    },
}

impl Brought {
    /// The columns `brought` and `held_for`.
    pub(crate) const fn columns(self) -> (i64, u64) {
        match self {
            Self::Destroyed => (0, 0),
            Self::Held { ticks } => (1, ticks),
            Self::GivenBack { ticks } => (2, ticks),
        }
    }

    pub(crate) const fn from_columns((code, ticks): (i64, u64)) -> Option<Self> {
        match code {
            0 => Some(Self::Destroyed),
            1 => Some(Self::Held { ticks }),
            2 => Some(Self::GivenBack { ticks }),
            _ => None,
        }
    }
}
