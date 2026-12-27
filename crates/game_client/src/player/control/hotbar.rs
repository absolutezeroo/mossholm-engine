//! What each place of the block bar holds. Where blocks are free: every block that can be placed,
//! in registry order, then the tools and what is consumed. In a world where placed blocks are paid for
//! (`game_net::PaysForBlocks`): the first places of the inventory as the server told it, and the
//! server is told which one is picked, to take from it.

use bevy::prelude::*;
use game_net::{IntentChannel, PaysForBlocks};
use game_protocol::{ClientIntent, SlotAction};
use game_sim::{Blocks, Items};
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageSender};

use super::LocalPlayer;
use super::editing::{SelectedBlock, placeable_blocks};
use crate::input::action;
use crate::net::inventory::InventoryMirror;

/// One place of the block bar.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct HotbarSlot {
    /// What a place puts down, in its default state.
    pub block: Option<BlockId>,
    /// What the hand holds.
    pub item: Option<ItemTypeId>,
    /// It has no use left: it mines as a hand does.
    pub worn_out: bool,
}

/// The block bar, [`SelectedBlock`] the place picked in it.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub struct Hotbar {
    pub slots: Vec<HotbarSlot>,
    /// It shows the inventory.
    pub paid: bool,
}

impl Hotbar {
    pub fn get(&self, slot: usize) -> HotbarSlot {
        self.slots.get(slot).copied().unwrap_or_default()
    }

    /// The tool in `slot`, if it holds one with a use left.
    pub fn tool(&self, slot: usize, items: Option<&Items>) -> Option<ItemTypeId> {
        let held = self.get(slot);
        let item = held.item.filter(|_| !held.worn_out)?;
        items?.get(item)?.tool.as_ref()?;
        Some(item)
    }
}

/// The block bar of a world where blocks are free.
fn free(blocks: &BlockRegistry, items: Option<&Items>) -> Vec<HotbarSlot> {
    let of_block = |block: BlockId| {
        let key = blocks.state_key(block)?;
        let name = key.split('[').next()?;
        items?
            .iter()
            .find(|(_, item)| item.places.as_deref() == Some(name))
            .map(|(id, _)| id)
    };
    let placed = placeable_blocks(blocks).map(|block| HotbarSlot {
        block: Some(block),
        item: of_block(block),
        worn_out: false,
    });
    // One that places a block is already there.
    let others = items.into_iter().flat_map(|items| {
        items
            .iter()
            .filter(|(_, item)| item.tool.is_some() || item.consumed.is_some())
            .filter(|(_, item)| item.places.is_none())
            .map(|(id, _)| HotbarSlot {
                block: None,
                item: Some(id),
                worn_out: false,
            })
    });
    placed.chain(others).collect()
}

/// The block bar of a world where blocks are paid for.
fn carried(
    blocks: &BlockRegistry,
    items: Option<&Items>,
    mirror: Option<&InventoryMirror>,
) -> Vec<HotbarSlot> {
    (0..action::SLOTS.len())
        .map(|slot| {
            let stack = u16::try_from(slot).ok().and_then(|slot| mirror?.get(slot));
            let item = stack.map(|stack| stack.kind);
            let worn_out = stack.is_some_and(|stack| {
                let kind = items.and_then(|items| items.get(stack.kind));
                kind.is_some_and(|kind| kind.is_worn_out(stack.wear))
            });
            let block = item.and_then(|item| {
                let places = items?.get(item)?.places.as_deref()?;
                blocks.default_state(blocks.type_of(places)?)
            });
            HotbarSlot {
                block,
                item,
                worn_out,
            }
        })
        .collect()
}

/// Makes the bar again when what it shows changed: it goes through every block.
pub(super) fn fill_hotbar(
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    players: Query<'_, '_, Has<PaysForBlocks>, With<LocalPlayer>>,
    mut hotbar: ResMut<'_, Hotbar>,
) {
    let paid = players.iter().any(|paid| paid);
    let changed = hotbar.paid != paid
        || hotbar.slots.is_empty()
        || blocks.is_changed()
        || items.as_ref().is_some_and(DetectChanges::is_changed)
        || (paid && mirror.as_ref().is_some_and(DetectChanges::is_changed));
    if !changed {
        return;
    }
    let slots = if paid {
        carried(&blocks, items.as_deref(), mirror.as_deref())
    } else {
        free(&blocks, items.as_deref())
    };
    hotbar.set_if_neq(Hotbar { slots, paid });
}

/// Tells the server the place picked, so that it takes what is placed from it.
pub(super) fn tell_selected(
    selected: Res<'_, SelectedBlock>,
    hotbar: Res<'_, Hotbar>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
    mut told: Local<'_, Option<usize>>,
) {
    if !hotbar.paid {
        *told = None;
        return;
    }
    let Ok(slot) = u8::try_from(selected.0) else {
        return;
    };
    if *told == Some(selected.0) {
        return;
    }
    if let Ok(mut sender) = senders.single_mut() {
        sender.send::<IntentChannel>(ClientIntent::Slot(SlotAction::SelectHotbar { slot }));
        *told = Some(selected.0);
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use game_protocol::{ItemId, WireStack};

    use super::*;

    #[test]
    fn a_paid_bar_shows_the_first_places_of_the_inventory() {
        let shipped = game_content::test_support::shipped();
        let items = Items(shipped.items.clone());
        let kind = items.id_of("mossholm_survival:amethyst_block").unwrap();
        let pick = items.id_of("mossholm_survival:wooden_pickaxe").unwrap();
        let worn = |id, kind, wear| WireStack {
            item: ItemId::new(id).unwrap(),
            kind,
            count: NonZeroU16::MIN,
            wear,
            mark: 0,
        };
        let stack = |id, kind| worn(id, kind, 0);
        let uses = items.get(pick).unwrap().uses().unwrap();
        let mirror = InventoryMirror::with(
            1,
            [
                (0, stack(1, kind)),
                (2, stack(2, pick)),
                (3, worn(3, pick, uses - 1)),
                (4, worn(4, pick, uses)),
            ],
        );
        let bar = carried(&shipped.registry, Some(&items), Some(&mirror));
        assert_eq!(bar.len(), 9);
        assert!(bar[0].block.is_some() && bar[0].item == Some(kind));
        assert_eq!(bar[1], HotbarSlot::default());
        assert_eq!(
            bar[2],
            HotbarSlot {
                block: None,
                item: Some(pick),
                worn_out: false,
            }
        );
        let hotbar = Hotbar {
            slots: bar,
            paid: true,
        };
        assert_eq!(hotbar.tool(2, Some(&items)), Some(pick));
        assert_eq!(hotbar.tool(0, Some(&items)), None);
        // Its last use serves; past it, it is still held and mines as a hand does.
        assert_eq!(hotbar.tool(3, Some(&items)), Some(pick));
        assert_eq!(hotbar.tool(4, Some(&items)), None);
        assert_eq!(hotbar.get(4).item, Some(pick));
    }
}
