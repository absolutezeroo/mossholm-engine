//! The sets of slots a player has aside (ADR 0099): what they held in modes that have another set than the one
//! they are in. The stacks stay whole, each in the slot it was in, under the owner `ItemOwner::Aside`; nothing
//! changes them there.

use std::collections::BTreeMap;
use std::num::NonZeroU8;

use bevy::prelude::Entity;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, MAX_ASIDE_SETS, Stack, StoredAside};
use game_protocol::PlayerId;

use super::{Inventory, ItemSystem};
use crate::world::ChunkSaves;

/// Those of one player with something in them, by the number the database knows each by, with its name (empty for
/// the set without one).
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct AsideSets(BTreeMap<NonZeroU8, (String, Inventory)>);

/// Why a set did not take the place of another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NotExchanged {
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// It holds no inventory: not a player, or gone (INV-27).
    NoInventory,
    /// The player has as many aside as one may ([`most_aside`]).
    TooMany,
}

/// How many sets a player may have aside: one fewer where its realm lends it something, so that what it holds there has its
/// place as it leaves. Nobody is kept in a realm by what they carry.
fn most_aside(is_lent: bool) -> usize {
    MAX_ASIDE_SETS - usize::from(is_lent)
}

impl AsideSets {
    pub(crate) fn from_stored(stored: Vec<StoredAside>) -> Self {
        let sets = stored
            .into_iter()
            .map(|set| (set.number, (set.name, Inventory::from_stored(set.items))));
        Self(sets.collect())
    }

    /// Each with its number, as the database keeps them.
    pub(crate) fn names(&self) -> Vec<(NonZeroU8, String)> {
        (self.0.iter())
            .map(|(&number, (name, _))| (number, name.clone()))
            .collect()
    }

    /// Whether there are as many as may be where something is lent, or not (`is_lent`).
    pub(crate) fn fits(&self, is_lent: bool) -> bool {
        self.0.len() <= most_aside(is_lent)
    }

    /// What `player` holds, `held`, the set `out`, goes aside whole, and what the set `back` has comes in its
    /// place, in the tick's batch; or nothing at all. Two different sets. `is_lent`: by a realm that lends something.
    pub(crate) fn exchange(
        &mut self,
        saves: &mut ChunkSaves,
        player: PlayerId,
        held: &mut Inventory,
        (out, back): (&str, &str),
        is_lent: bool,
    ) -> Result<(), NotExchanged> {
        if !saves.accepts_edits() {
            return Err(NotExchanged::NotSaving);
        }
        let coming = (self.0.iter())
            .find(|(_, (name, _))| name == back)
            .map(|(&number, _)| number);
        // Not that of the set that comes back: its slots are still taken when the first stacks go.
        let free = (1..=u8::MAX)
            .filter_map(NonZeroU8::new)
            .find(|number| !self.0.contains_key(number));
        let goes = !held.stacks.is_empty();
        let then = self.0.len() - usize::from(coming.is_some()) + usize::from(goes);
        if then > most_aside(is_lent) {
            return Err(NotExchanged::TooMany);
        }
        let going = if goes {
            Some(free.ok_or(NotExchanged::TooMany)?)
        } else {
            None
        };
        let own = ItemOwner::Player(player);
        let come = coming.and_then(|number| Some((number, self.0.remove(&number)?.1)));
        let mut record = |stacks: &Inventory, from: ItemOwner, to: ItemOwner| {
            for (slot, stack) in stacks.all() {
                let from = Stack {
                    item: stack.item,
                    at: ItemSlot { owner: from, slot },
                    quantity: stack.quantity,
                };
                let to = ItemSlot { owner: to, slot };
                // Never refused here: the saves accept edits, and only a reply halts them.
                let _ = saves.record_item_op(ItemOp::Move { from, to });
            }
        };
        if let Some(number) = going {
            record(held, own, ItemOwner::Aside(player, number));
        }
        if let Some((number, stacks)) = &come {
            record(stacks, ItemOwner::Aside(player, *number), own);
        }
        let stacks = come.map(|(_, set)| set.stacks).unwrap_or_default();
        let gone = std::mem::replace(&mut held.stacks, stacks);
        // What a client asks of the slots it saw before is then of none of these.
        held.revision = held.revision.wrapping_add(1);
        if let Some(number) = going {
            let set = Inventory {
                stacks: gone,
                revision: 0,
            };
            self.0.insert(number, (out.to_owned(), set));
        }
        Ok(())
    }
}

impl ItemSystem<'_, '_> {
    /// [`AsideSets::exchange`] on what `player` holds.
    pub(crate) fn exchange_sets(
        &mut self,
        player: Entity,
        aside: &mut AsideSets,
        sets: (&str, &str),
        is_lent: bool,
    ) -> Result<(), NotExchanged> {
        let (session, mut held) =
            (self.players.get_mut(player)).map_err(|_| NotExchanged::NoInventory)?;
        aside.exchange(&mut self.saves, session.player, &mut held, sets, is_lent)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use game_persistence::StoredStack;
    use game_protocol::ItemId;

    use super::*;

    fn stack(item: u64, slot: u16) -> StoredStack {
        StoredStack {
            item: ItemId::new(item).unwrap(),
            name: "ns:thing".to_owned(),
            quantity: NonZeroU16::new(3).unwrap(),
            slot,
            wear: 2,
            data: Some(Box::from([1])),
            inside: Vec::new(),
        }
    }

    fn player() -> PlayerId {
        PlayerId::new(7).unwrap()
    }

    fn items(held: &Inventory) -> Vec<(u16, u64)> {
        (held.iter())
            .map(|(slot, stack)| (slot, stack.item.get()))
            .collect()
    }

    /// There and back, each stack is whole and where it was, and the database is told each move once: those that
    /// go first, never into a slot still taken.
    #[test]
    fn a_set_goes_aside_whole_and_comes_back() {
        let mut saves = ChunkSaves::default();
        let mut sets = AsideSets::default();
        let before = Inventory::from_stored(vec![stack(1, 0), stack(2, 5)]);
        let mut held = before.clone();
        sets.exchange(&mut saves, player(), &mut held, ("", "ns:other"), false)
            .unwrap();
        assert_eq!((items(&held), held.revision()), (vec![], 1));
        assert_eq!(sets.names(), [(NonZeroU8::MIN, String::new())]);

        held = Inventory::from_stored(vec![stack(3, 0)]);
        sets.exchange(&mut saves, player(), &mut held, ("ns:other", ""), false)
            .unwrap();
        assert_eq!(held.stacks, before.stacks);
        let second = NonZeroU8::new(2).unwrap();
        assert_eq!(sets.names(), [(second, "ns:other".to_owned())]);

        let own = ItemOwner::Player(player());
        let aside = |number| ItemOwner::Aside(player(), number);
        let moves: Vec<_> = (saves.pending_item_ops().into_iter())
            .map(|op| match op {
                ItemOp::Move { from, to } => {
                    assert_eq!(from.at.slot, to.slot);
                    (from.item.get(), from.at.owner, to.owner)
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            moves,
            [
                (1, own, aside(NonZeroU8::MIN)),
                (2, own, aside(NonZeroU8::MIN)),
                (3, own, aside(second)),
                (1, aside(NonZeroU8::MIN), own),
                (2, aside(NonZeroU8::MIN), own),
            ]
        );
    }

    /// A set with nothing in it takes no number, and one too many changes nothing.
    #[test]
    fn only_sets_with_something_in_them_count() {
        let mut saves = ChunkSaves::default();
        let mut sets = AsideSets::default();
        let mut held = Inventory::default();
        sets.exchange(&mut saves, player(), &mut held, ("a:a", "a:b"), false)
            .unwrap();
        assert_eq!(sets, AsideSets::default());
        for number in 0..MAX_ASIDE_SETS {
            held = Inventory::from_stored(vec![stack(number as u64 + 1, 0)]);
            let out = format!("a:s{number}");
            sets.exchange(&mut saves, player(), &mut held, (&out, "a:empty"), false)
                .unwrap();
        }
        held = Inventory::from_stored(vec![stack(99, 0)]);
        let recorded = saves.pending_item_ops().len();
        let before = (sets.clone(), held.clone());
        let more = sets.exchange(
            &mut saves,
            player(),
            &mut held,
            ("a:more", "a:empty"),
            false,
        );
        assert_eq!(more, Err(NotExchanged::TooMany));
        assert_eq!((sets.clone(), held.clone()), before);
        assert_eq!(saves.pending_item_ops().len(), recorded);
        // In the place of one that comes back, it may.
        sets.exchange(&mut saves, player(), &mut held, ("a:more", "a:s0"), false)
            .unwrap();
        assert_eq!(items(&held), [(0, 1)]);
    }

    /// Whoever goes where something is lent keeps a place for what it will hold there: it always leaves.
    #[test]
    fn who_is_lent_a_set_has_room_to_leave_with_something() {
        let mut saves = ChunkSaves::default();
        let mut sets = AsideSets::default();
        let mut held = Inventory::default();
        for number in 0..MAX_ASIDE_SETS - 1 {
            held = Inventory::from_stored(vec![stack(number as u64 + 1, 0)]);
            let out = format!("a:s{number}");
            sets.exchange(&mut saves, player(), &mut held, (&out, "a:own"), false)
                .unwrap();
        }
        // With nothing in hand, and with something: one more aside would be one too many.
        assert!(sets.fits(true));
        let mut empty = held.clone();
        (sets.clone())
            .exchange(&mut saves, player(), &mut empty, ("a:own", "r:arena"), true)
            .unwrap();
        held = Inventory::from_stored(vec![stack(90, 0)]);
        let own = ("a:own", "r:arena");
        let refused = sets.exchange(&mut saves, player(), &mut held, own, true);
        assert_eq!(refused, Err(NotExchanged::TooMany));

        held = Inventory::from_stored(vec![stack(91, 0)]);
        sets.exchange(&mut saves, player(), &mut held, ("r:arena", "a:own"), false)
            .unwrap();
        assert!(held.stacks.is_empty() && !sets.fits(true) && sets.fits(false));
    }
}
