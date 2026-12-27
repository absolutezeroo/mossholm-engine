//! Taking in hand the item of the block aimed at: the place of the block bar that holds it is picked, or its stack
//! comes there from the rest of the inventory, or, in a mode that has the catalogue (ADR 0099), a new one does.

use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, Container, FIRST_GRID_SLOT, SlotAction, SlotRef};
use game_sim::{Blocks, Items, VoxelWorld};
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};
use std::num::NonZeroU16;

use super::editing::{SelectedBlock, Senders, broken};
use super::mode::OwnMode;
use crate::input::{Actions, action};
use crate::net::inventory::InventoryMirror;
use crate::player::aim::{TargetedBlock, break_edit};

/// The item of `block`, whatever its state.
fn item_of(blocks: &BlockRegistry, items: &ItemRegistry, block: BlockId) -> Option<ItemTypeId> {
    items.of_block(blocks.type_name(blocks.block_type(block)?)?)
}

const fn own(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

/// The place to pick for `item`, and what is asked of the server for it to be there. `None` for what the player has
/// not and may not take of the `catalogue`.
fn pick(
    mirror: &InventoryMirror,
    item: ItemTypeId,
    selected: usize,
    catalogue: bool,
) -> Option<(usize, Option<SlotAction>)> {
    let bar = u16::try_from(action::SLOTS.len()).ok()?;
    let has = |slot: u16| mirror.get(slot).is_some_and(|stack| stack.kind == item);
    // The one picked before the others.
    let selected = u16::try_from(selected).ok().filter(|slot| *slot < bar);
    if let Some(slot) = selected.into_iter().chain(0..bar).find(|slot| has(*slot)) {
        return Some((usize::from(slot), None));
    }
    let mut places = selected.into_iter().chain(0..bar);
    let free = places.find(|slot| mirror.get(*slot).is_none());
    let to = free.or(selected).unwrap_or(0);
    let mut carried = mirror.iter().map(|(slot, _)| slot);
    let from = carried.find(|slot| (bar..FIRST_GRID_SLOT).contains(slot) && has(*slot));
    let ask = if let Some(from) = from.and_then(|slot| mirror.seen(own(slot))) {
        // With an empty place too: it only goes there.
        SlotAction::Swap { from, to: own(to) }
    } else if catalogue {
        SlotAction::Take {
            item,
            count: NonZeroU16::MIN,
            to: Some(own(to)),
            revision: mirror.revision_of(Container::Player)?,
        }
    } else {
        return None;
    };
    Some((usize::from(to), Some(ask)))
}

pub(super) fn pick_block(
    actions: Actions<'_, '_>,
    targeted: Res<'_, TargetedBlock>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mode: OwnMode<'_, '_>,
    mut selected: ResMut<'_, SelectedBlock>,
    mut senders: Senders<'_, '_>,
) {
    if !actions.just_pressed(action::PICK_BLOCK) {
        return;
    }
    let (Some(hit), Some(items), Some(mirror)) = (targeted.0, items, mirror) else {
        return;
    };
    // The part of the cell that a break would take.
    let block = break_edit(&world, &hit).and_then(|edit| broken(&world, &blocks, &hit, edit));
    let item = block.and_then(|(_, block)| item_of(&blocks, &items.0, block));
    let picked = item.and_then(|item| pick(&mirror, item, selected.0, mode.rules().catalogue));
    let Some((slot, ask)) = picked else {
        return;
    };
    selected.0 = slot;
    if let (Some(ask), Ok(mut sender)) = (ask, senders.single_mut()) {
        sender.send::<IntentChannel>(ClientIntent::Slot(ask));
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::{ItemId, WireStack};

    use super::*;

    const WANTED: ItemTypeId = ItemTypeId(7);

    fn stack(kind: ItemTypeId, slot: u16) -> (u16, WireStack) {
        let stack = WireStack {
            item: ItemId::new(u64::from(slot) + 1).unwrap(),
            kind,
            count: NonZeroU16::new(4).unwrap(),
            wear: 0,
            mark: 0,
        };
        (slot, stack)
    }

    /// Other things in the places `full`, the one wanted in `at`.
    fn holding(full: impl Iterator<Item = u16>, at: Option<u16>) -> InventoryMirror {
        let others = full.map(|slot| stack(ItemTypeId(1), slot));
        InventoryMirror::with(3, others.chain(at.map(|slot| stack(WANTED, slot))))
    }

    #[test]
    fn what_is_in_the_bar_is_picked_there() {
        let mirror = holding(0..5, Some(6));
        assert_eq!(pick(&mirror, WANTED, 2, true), Some((6, None)));
        // The one in hand already, before another of the same.
        let both = InventoryMirror::with(3, [stack(WANTED, 1), stack(WANTED, 4)]);
        assert_eq!(pick(&both, WANTED, 4, true), Some((4, None)));
    }

    #[test]
    fn what_is_carried_comes_to_a_free_place_or_in_hand() {
        for (full, place) in [(5, 5), (9, 2)] {
            let mirror = holding(0..full, Some(20));
            let (slot, ask) = pick(&mirror, WANTED, 2, false).unwrap();
            assert_eq!(slot, usize::from(place));
            assert!(matches!(ask, Some(SlotAction::Swap { from, to })
                if from.at == own(20) && to == own(place)));
        }
    }

    /// What lies in the grid is not carried, and only a mode with the catalogue gives what is missing.
    #[test]
    fn what_is_not_carried_comes_of_the_catalogue_alone() {
        for at in [None, Some(FIRST_GRID_SLOT)] {
            let mirror = holding(0..1, at);
            assert_eq!(pick(&mirror, WANTED, 0, false), None);
            let (slot, ask) = pick(&mirror, WANTED, 0, true).unwrap();
            assert_eq!(slot, 1);
            let taken = SlotAction::Take {
                item: WANTED,
                count: NonZeroU16::MIN,
                to: Some(own(1)),
                revision: 3,
            };
            assert_eq!(ask, Some(taken));
        }
    }

    #[test]
    fn a_block_in_any_state_has_its_item() {
        let shipped = game_content::test_support::shipped();
        let blocks = &shipped.registry;
        let stairs = "mossholm_survival:oak_planks_stairs";
        let item = shipped.items.id_of(stairs);
        let states: Vec<_> = (blocks.ids())
            .filter(|&id| blocks.block_type(id) == blocks.type_of(stairs))
            .collect();
        assert!(item.is_some() && states.len() > 1);
        for state in states {
            assert_eq!(item_of(blocks, &shipped.items, state), item);
        }
    }
}
