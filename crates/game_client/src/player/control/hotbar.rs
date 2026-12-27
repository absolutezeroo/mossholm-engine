//! What each place of the block bar holds. Where blocks are free: every block that can be placed,
//! in registry order, then the tools, what works a block and what is consumed. In a world where
//! placed blocks are paid for (`game_net::PaysForBlocks`): the first places of the inventory as the
//! server told it, and the server is told which one is picked, to take from it.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_content::recipes::{InHand, WorkedTable};
use game_net::{IntentChannel, PaysForBlocks};
use game_protocol::{ClientIntent, SlotAction};
use game_sim::{Blocks, Items, Recipes};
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
    /// How many there are, where what is held is paid for.
    pub count: u16,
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

    /// What `slot` may work a block with, as the server counts it.
    pub fn in_use(&self, slot: usize) -> Option<InHand> {
        let held = self.get(slot);
        Some(InHand {
            item: held.item.filter(|_| !held.worn_out)?,
            count: self.paid.then_some(held.count),
        })
    }

    /// The tool in `slot`, if it holds one with a use left.
    pub fn tool(&self, slot: usize, items: Option<&Items>) -> Option<ItemTypeId> {
        let held = self.get(slot);
        let item = held.item.filter(|_| !held.worn_out)?;
        items?.get(item)?.tool.as_ref()?;
        Some(item)
    }
}

/// The block bar of a world where blocks are free, `worked` naming the items that work some and those that take and
/// pour fluids.
fn free(
    blocks: &BlockRegistry,
    items: Option<&Items>,
    worked: Option<&WorkedTable>,
) -> Vec<HotbarSlot> {
    let work: BTreeSet<ItemTypeId> = (worked.into_iter())
        .flat_map(|worked| worked.iter().flat_map(|(_, rules)| rules))
        .flat_map(|rule| rule.by.iter().copied())
        .chain(
            (worked.into_iter())
                .flat_map(|worked| worked.pours().iter())
                .flat_map(|fluid| &fluid.vessels)
                .flat_map(|vessel| [vessel.full, vessel.empty]),
        )
        .collect();
    let work = &work;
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
        ..HotbarSlot::default()
    });
    // One that places a block is already there.
    let others = items.into_iter().flat_map(|items| {
        items
            .iter()
            .filter(move |(id, item)| {
                item.tool.is_some() || item.consumed.is_some() || work.contains(id)
            })
            .filter(|(_, item)| item.places.is_none())
            .map(|(id, _)| HotbarSlot {
                block: None,
                item: Some(id),
                ..HotbarSlot::default()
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
                count: stack.map_or(0, |stack| stack.count.get()),
            }
        })
        .collect()
}

/// Makes the bar again when what it shows changed: it goes through every block.
pub(super) fn fill_hotbar(
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    recipes: Option<Res<'_, Recipes>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    players: Query<'_, '_, Has<PaysForBlocks>, With<LocalPlayer>>,
    mut hotbar: ResMut<'_, Hotbar>,
) {
    let paid = players.iter().any(|paid| paid);
    let changed = hotbar.paid != paid
        || hotbar.slots.is_empty()
        || blocks.is_changed()
        || items.as_ref().is_some_and(DetectChanges::is_changed)
        || recipes.as_ref().is_some_and(DetectChanges::is_changed)
        || (paid && mirror.as_ref().is_some_and(DetectChanges::is_changed));
    if !changed {
        return;
    }
    let slots = if paid {
        carried(&blocks, items.as_deref(), mirror.as_deref())
    } else {
        {
            let worked = recipes.as_deref().map(|recipes| recipes.0.worked());
            free(&blocks, items.as_deref(), worked)
        }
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
                count: 1,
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
        // The same for what it may work a block with, counted where it is paid for.
        let in_use = |item, count| Some(InHand { item, count });
        assert_eq!(hotbar.in_use(0), in_use(kind, Some(1)));
        assert_eq!(hotbar.in_use(3), in_use(pick, Some(1)));
        assert_eq!((hotbar.in_use(1), hotbar.in_use(4)), (None, None));
        let free = Hotbar {
            paid: false,
            ..hotbar
        };
        assert_eq!(free.in_use(3), in_use(pick, None));
    }

    /// An item that is no tool and is not consumed is there where blocks are free if it works a block.
    #[test]
    fn a_free_bar_shows_what_works_a_block() {
        use game_content::recipes::{Makes, Work};
        let shipped = game_content::test_support::shipped();
        let items = Items(shipped.items);
        let stick = items.id_of("mossholm_survival:stick").unwrap();
        let states = shipped.registry.type_defs();
        let states = states
            .iter()
            .find(|def| def.name == "mossholm_survival:coarse_dirt")
            .unwrap()
            .state_keys()
            .len();
        let work = Work {
            by: vec![stick],
            takes: 0,
            faces: vec![0x3f; states],
            clear: false,
            makes: Makes::Block("mossholm_survival:dirt".to_owned()),
            leaves: None,
            gives: None,
        };
        let blocks = vec![("mossholm_survival:coarse_dirt".to_owned(), vec![work])];
        let worked = WorkedTable::new(blocks, &shipped.registry, &items).unwrap();
        let shows = |worked| {
            let bar = free(&shipped.registry, Some(&items), worked);
            bar.iter().any(|slot| slot.item == Some(stick))
        };
        assert!(shows(Some(&worked)) && !shows(None));
    }
}
