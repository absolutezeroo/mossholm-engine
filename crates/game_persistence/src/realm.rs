//! [`RealmId`]: which of a world's realms a row is of (ADR 0109).
//!
//! The main realm is all that a world made before realms has: its rows keep the keys they always had. The
//! tables of the others (`realm`, `realm_land`, `player_way`, and `player_state.realm`) come with the migration
//! `20270102120000_realms`; nothing writes them yet.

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

#[cfg(test)]
mod tests;
