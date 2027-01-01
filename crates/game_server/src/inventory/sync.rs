//! What each client is told of its player's inventory (ADR 0025): the whole of it once the
//! player exists, then the slots that differ from what it was told, at the inventory's revision.
//! Only an inventory that changed is looked at (ADR 0029).

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_net::UiChannel;
use game_protocol::{
    BoundedList, Container, Improved, Label, MAX_SLOT_CHANGES, SlotChange, UiToClient, WireStack,
};
use game_sim::Items;
use lightyear::prelude::{ControlledBy, MessageSender};

use super::improved::kept;
use super::{Inventory, StackData};
use crate::streaming::ChunkStream;

/// What a player's link was last told of its inventory.
#[derive(Component, Debug)]
pub(super) struct Told {
    /// `None` once forgotten: the whole inventory is sent again.
    revision: Option<u32>,
    slots: BTreeMap<u16, WireStack>,
}

impl Told {
    /// What the client holds is not to be counted on: it is sent the whole inventory again.
    pub(super) fn forget(&mut self) {
        self.revision = None;
    }
}

/// Tells each player's link what changed in its inventory. Nothing to a link cut off
/// ([`ChunkStream::cut_off`]).
#[expect(
    clippy::type_complexity,
    reason = "a Bevy query's tuple of components and filters"
)]
pub(crate) fn send_inventories(
    mut players: Query<
        '_,
        '_,
        (Entity, &Inventory, &ControlledBy, Option<&mut Told>),
        Or<(Changed<Inventory>, Changed<Told>)>,
    >,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&ChunkStream>)>,
    items: Option<Res<'_, Items>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(items) = items else {
        return;
    };
    for (player, inventory, controlled, told) in &mut players {
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        let now = shown(inventory, &items);
        let revision = inventory.revision();
        // What the client was told, unless it was never told or that is forgotten.
        let known = told.as_deref().filter(|told| told.revision.is_some());
        if known.is_some_and(|told| told.revision == Some(revision) && told.slots == now) {
            continue;
        }
        // Whole: every stack, on a client that empties what it held.
        let whole = known.is_none();
        let changes = known.map_or_else(
            || differences(&BTreeMap::new(), &now),
            |told| differences(&told.slots, &now),
        );
        let mut labels = labels(inventory, &items);
        // Even told all again, the client still has the labels of what it was told.
        leave_out(&mut labels, told.as_deref().map(|told| &told.slots));
        for message in messages((Container::Player, revision), whole, &changes, &labels) {
            sender.send::<UiChannel>(message);
        }
        let now = Told {
            revision: Some(revision),
            slots: now,
        };
        match told {
            Some(mut told) => *told = now,
            None => {
                commands.entity(player).insert(now);
            }
        }
    }
}

/// What a client is shown of `inventory`: a stack of a type the content no longer has stays on
/// the server, saved, and is not shown.
pub(super) fn shown(inventory: &Inventory, items: &ItemRegistry) -> BTreeMap<u16, WireStack> {
    inventory
        .all()
        .filter_map(|(slot, held)| {
            let stack = WireStack {
                kind: items.id_of(&held.name)?,
                item: held.item,
                count: held.quantity,
                wear: held.wear,
                mark: held.data.as_ref().map_or(0, StackData::mark),
            };
            Some((slot, stack))
        })
        .collect()
}

/// What the mods show on the stacks of `inventory` and what these are improved by, by the mark of each.
pub(super) fn labels(inventory: &Inventory, items: &ItemRegistry) -> BTreeMap<u32, Label> {
    let table = items.improvements();
    let label = |data: &StackData| {
        let improved = kept(Some(data)).into_iter().map(|(name, level)| Improved {
            number: table.number(name),
            level,
        });
        let label = Label {
            improved: BoundedList::new(improved.collect()).unwrap_or_default(),
            ..data.label().unwrap_or_default()
        };
        (label != Label::default()).then(|| (data.mark(), label))
    };
    (inventory.all())
        .filter_map(|(_, held)| label(held.data.as_ref()?))
        .collect()
}

/// Takes out of `labels` those of the marks a client was `told`: it has them for as long as its
/// stacks show them.
pub(super) fn leave_out(
    labels: &mut BTreeMap<u32, Label>,
    told: Option<&BTreeMap<u16, WireStack>>,
) {
    for stack in told.into_iter().flat_map(BTreeMap::values) {
        labels.remove(&stack.mark);
    }
}

/// The slots of `now` that differ from `told`, those emptied first.
pub(super) fn differences(
    told: &BTreeMap<u16, WireStack>,
    now: &BTreeMap<u16, WireStack>,
) -> Vec<SlotChange> {
    let emptied = told
        .keys()
        .filter(|slot| !now.contains_key(slot))
        .map(|&slot| SlotChange { slot, stack: None });
    let set = now
        .iter()
        .filter(|(slot, stack)| told.get(slot) != Some(stack))
        .map(|(&slot, &stack)| SlotChange {
            slot,
            stack: Some(stack),
        });
    emptied.chain(set).collect()
}

/// `changes` as messages of at most [`MAX_SLOT_CHANGES`] each, the first emptying the client's
/// copy when the inventory is sent whole. One message without a change when there is only the
/// revision to say. Before each, the `labels` its stacks' marks name: sent with each change of a
/// slot, so that nothing is remembered of what a client holds.
pub(super) fn messages(
    (container, revision): (Container, u32),
    whole: bool,
    changes: &[SlotChange],
    labels: &BTreeMap<u32, Label>,
) -> Vec<UiToClient> {
    let mut parts: Vec<&[SlotChange]> = changes.chunks(MAX_SLOT_CHANGES).collect();
    if parts.is_empty() {
        parts.push(&[]);
    }
    parts
        .into_iter()
        .enumerate()
        .flat_map(|(index, part)| {
            let marks: BTreeSet<u32> = (part.iter())
                .filter_map(|change| Some(change.stack?.mark))
                .collect();
            let named = marks.into_iter().filter_map(|mark| {
                let label = labels.get(&mark)?.clone();
                Some(UiToClient::Label { mark, label })
            });
            // Never past the bound: `chunks` cut at it.
            let slots = BoundedList::new(part.to_vec()).map(|changes| UiToClient::Slots {
                container,
                revision,
                clear: whole && index == 0,
                changes,
            });
            named.chain(slots).collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use game_protocol::ItemId;
    use game_voxel::ItemTypeId;

    use super::*;

    fn stack(item: u16, count: u16) -> WireStack {
        WireStack {
            kind: ItemTypeId(0),
            item: ItemId::new(item.into()).unwrap(),
            count: NonZeroU16::new(count).unwrap(),
            wear: 0,
            mark: 0,
        }
    }

    fn parts(messages: &[UiToClient]) -> Vec<(u32, bool, usize)> {
        messages
            .iter()
            .filter_map(|message| match message {
                UiToClient::Slots {
                    revision,
                    clear,
                    changes,
                    ..
                } => Some((*revision, *clear, changes.as_slice().len())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_whole_inventory_is_cut_in_bounded_messages_and_clears_once() {
        let now: BTreeMap<u16, WireStack> =
            (0..100).map(|slot| (slot, stack(slot + 1, 1))).collect();
        let changes = differences(&BTreeMap::new(), &now);
        assert_eq!(
            parts(&messages(
                (Container::Player, 7),
                true,
                &changes,
                &BTreeMap::new()
            )),
            [(7, true, 42), (7, false, 42), (7, false, 16)]
        );
        // An empty inventory still empties the client's copy.
        assert_eq!(
            parts(&messages(
                (Container::Player, 0),
                true,
                &[],
                &BTreeMap::new()
            )),
            [(0, true, 0)]
        );
        assert_eq!(
            parts(&messages(
                (Container::Player, 3),
                false,
                &[],
                &BTreeMap::new()
            )),
            [(3, false, 0)]
        );
    }

    #[test]
    fn a_label_comes_before_the_slots_that_show_it_once_a_message() {
        let marked = |mark| WireStack {
            mark,
            ..stack(1, 1)
        };
        let now: BTreeMap<u16, WireStack> = (0..50).map(|slot| (slot, marked(5))).collect();
        let changes = differences(&BTreeMap::new(), &now);
        let labels = BTreeMap::from([(5, Label::default()), (6, Label::default())]);
        let told: Vec<Option<u32>> = (messages((Container::Player, 1), true, &changes, &labels)
            .iter())
        .map(|message| match message {
            UiToClient::Label { mark, .. } => Some(*mark),
            _ => None,
        })
        .collect();
        assert_eq!(told, [Some(5), None, Some(5), None]);
    }

    #[test]
    fn only_the_slots_that_differ_are_told_the_emptied_ones_first() {
        let told = BTreeMap::from([(0, stack(1, 5)), (1, stack(2, 1)), (2, stack(3, 9))]);
        let now = BTreeMap::from([(0, stack(1, 5)), (2, stack(3, 8)), (4, stack(4, 1))]);
        assert_eq!(
            differences(&told, &now),
            [
                SlotChange {
                    slot: 1,
                    stack: None
                },
                SlotChange {
                    slot: 2,
                    stack: Some(stack(3, 8))
                },
                SlotChange {
                    slot: 4,
                    stack: Some(stack(4, 1))
                },
            ]
        );
    }
}
