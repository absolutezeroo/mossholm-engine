//! What each place of the block bar holds: the first places of the inventory, as the server told it. The
//! server is told which one is picked, to take from it.

use bevy::prelude::*;
use game_content::recipes::InHand;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, SlotAction};
use game_sim::{Blocks, Items};
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageSender};

use super::editing::SelectedBlock;
use super::mode::OwnMode;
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
    /// How many there are.
    pub count: u16,
}

/// The block bar, [`SelectedBlock`] the place picked in it.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub struct Hotbar {
    pub slots: Vec<HotbarSlot>,
    /// Whatever is used of it stays (the mode's `free_items`): as many as wanted, and nothing is waited for.
    pub free_items: bool,
}

impl Hotbar {
    pub fn get(&self, slot: usize) -> HotbarSlot {
        self.slots.get(slot).copied().unwrap_or_default()
    }

    /// What `slot` may work a block with, as the server counts it.
    pub fn in_use(&self, slot: usize) -> Option<InHand> {
        let held = self.get(slot);
        Some(InHand {
            item: held.item.filter(|_| !held.worn_out)?,
            count: (!self.free_items).then_some(held.count),
        })
    }

    /// The tool in `slot`, if it holds one with a use left.
    pub fn tool(&self, slot: usize, items: Option<&Items>) -> Option<ItemTypeId> {
        let held = self.get(slot);
        let item = held.item.filter(|_| !held.worn_out)?;
        (!items?.get(item)?.tools.is_empty()).then_some(item)
    }
}

/// The first places of the inventory.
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
                count: stack.map_or(0, |stack| stack.count.get()),
            }
        })
        .collect()
}

/// Makes the bar again when what it shows changed: it goes through every block.
pub(super) fn fill_hotbar(
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mode: OwnMode<'_, '_>,
    mut hotbar: ResMut<'_, Hotbar>,
) {
    let free_items = mode.rules().free_items;
    let changed = hotbar.free_items != free_items
        || hotbar.slots.is_empty()
        || blocks.is_changed()
        || items.as_ref().is_some_and(DetectChanges::is_changed)
        || mirror.as_ref().is_some_and(DetectChanges::is_changed);
    if !changed {
        return;
    }
    let slots = carried(&blocks, items.as_deref(), mirror.as_deref());
    hotbar.set_if_neq(Hotbar { slots, free_items });
}

/// Tells the server the place picked, so that it takes what is placed from it: once for each connection, then
/// when it changes.
pub(super) fn tell_selected(
    selected: Res<'_, SelectedBlock>,
    mut senders: Query<
        '_,
        '_,
        (Entity, &mut MessageSender<ClientIntent>),
        (With<Client>, With<Connected>),
    >,
    mut told: Local<'_, Option<(Entity, usize)>>,
) {
    let Ok(slot) = u8::try_from(selected.0) else {
        return;
    };
    if let Ok((link, mut sender)) = senders.single_mut()
        && *told != Some((link, selected.0))
    {
        sender.send::<IntentChannel>(ClientIntent::Slot(SlotAction::SelectHotbar { slot }));
        *told = Some((link, selected.0));
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use game_protocol::{ItemId, WireStack};

    use super::*;

    #[test]
    fn the_bar_shows_the_first_places_of_the_inventory() {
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
                count: 1,
            }
        );
        let hotbar = Hotbar {
            slots: bar,
            free_items: false,
        };
        assert_eq!(hotbar.tool(2, Some(&items)), Some(pick));
        assert_eq!(hotbar.tool(0, Some(&items)), None);
        // Its last use serves; past it, it is still held and mines as a hand does.
        assert_eq!(hotbar.tool(3, Some(&items)), Some(pick));
        assert_eq!(hotbar.tool(4, Some(&items)), None);
        assert_eq!(hotbar.get(4).item, Some(pick));
        // The same for what it may work a block with, counted unless items are free.
        let in_use = |item, count| Some(InHand { item, count });
        assert_eq!(hotbar.in_use(0), in_use(kind, Some(1)));
        assert_eq!(hotbar.in_use(3), in_use(pick, Some(1)));
        assert_eq!((hotbar.in_use(1), hotbar.in_use(4)), (None, None));
        let free = Hotbar {
            free_items: true,
            ..hotbar
        };
        assert_eq!(free.in_use(3), in_use(pick, None));
    }
}
