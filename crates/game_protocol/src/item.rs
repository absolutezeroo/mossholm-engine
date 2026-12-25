//! Ids of item stacks (ADR 0024): a stack's own id, kept for as long as it lives.

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

/// A stack of items of a world, never reused (INV-25): the server takes its ids from blocks the
/// world database reserved. Never 0 (a wire 0 does not decode).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct ItemId(NonZeroU64);

impl ItemId {
    /// The id `raw`, `None` for 0.
    pub const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    /// Its value (the database's `item.item_id`).
    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// The id after this one, `None` past `u64::MAX`.
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_never_zero_and_ends_at_the_last_u64() {
        assert_eq!(ItemId::new(0), None);
        assert_eq!(
            ItemId::new(1).and_then(ItemId::next).map(ItemId::get),
            Some(2)
        );
        assert_eq!(ItemId::new(u64::MAX).and_then(ItemId::next), None);
    }
}
