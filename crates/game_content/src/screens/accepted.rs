//! What the slots of the blocks' containers take, once the items that their groups name are found
//! ([`Accepts`](super::Accepts), ADR 0092).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use game_voxel::ItemTypeId;

/// By the number of a screen, the runs of slots of its block that do not take everything, and what they
/// take.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SlotRules(pub(crate) BTreeMap<u16, Vec<(Range<u16>, BTreeSet<ItemTypeId>)>>);

impl SlotRules {
    /// Whether the slot numbered `slot` of the block that the screen `screen` shows takes `item`.
    #[must_use]
    pub fn accepts(&self, screen: u16, slot: u16, item: ItemTypeId) -> bool {
        self.run(screen, slot)
            .is_none_or(|(_, items)| items.contains(&item))
    }

    /// Whether both slots take the same by one rule: what lies in one may go to the other, whatever it is.
    #[must_use]
    pub fn alike(&self, screen: u16, one: u16, other: u16) -> bool {
        let run = |slot| self.run(screen, slot).map(|(slots, _)| slots);
        run(one) == run(other)
    }

    fn run(&self, screen: u16, slot: u16) -> Option<&(Range<u16>, BTreeSet<ItemTypeId>)> {
        let runs = self.0.get(&screen)?;
        runs.iter().find(|(slots, _)| slots.contains(&slot))
    }

    /// Whether every slot of the block that `screen` shows takes anything.
    #[must_use]
    pub fn takes_all(&self, screen: u16) -> bool {
        !self.0.contains_key(&screen)
    }
}
