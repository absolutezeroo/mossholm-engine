//! What this client's player holds, as an item: that of the slot picked, until the inventory rules the
//! hand. Told to the server for the others to see (`net::hand`), and drawn (`character::held`).

use bevy::prelude::*;
use game_sim::{Blocks, Items};
use game_voxel::{BlockRegistry, ItemTypeId};

use super::editing::{SelectedBlock, placeable_blocks, tool_in_slot};

/// The hand of this client's player.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct LocalHand {
    /// `None`: nothing, or a block that no item places.
    pub item: Option<ItemTypeId>,
    /// The blocks it placed or used so far, wrapping: a change is one more.
    pub used: u32,
}

pub(super) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<LocalHand>(app);
    app.init_resource::<LocalHand>().add_systems(
        Update,
        follow_slot
            .run_if(resource_exists::<Blocks>)
            .in_set(crate::schedule::ClientSet::Controls),
    );
}

/// Only when the slot or the world's content changes: it goes through every block.
fn follow_slot(
    selected: Res<'_, SelectedBlock>,
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    mut hand: ResMut<'_, LocalHand>,
) {
    let changed = selected.is_changed()
        || blocks.is_changed()
        || items.as_ref().is_some_and(DetectChanges::is_changed);
    if changed {
        let item = item_in_slot(&blocks, items.as_deref(), selected.0);
        let used = hand.used;
        hand.set_if_neq(LocalHand { item, used });
    }
}

/// The tool of the slot, or the item that places its block.
fn item_in_slot(blocks: &BlockRegistry, items: Option<&Items>, slot: usize) -> Option<ItemTypeId> {
    let Some(block) = placeable_blocks(blocks).nth(slot) else {
        return tool_in_slot(blocks, items, slot);
    };
    let key = blocks.state_key(block)?;
    let name = key.split('[').next()?;
    items?
        .iter()
        .find(|(_, item)| item.places.as_deref() == Some(name))
        .map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each slot holds the item that places its block, or its tool; past the last, nothing.
    #[test]
    fn a_slot_holds_the_item_of_its_block_or_its_tool() {
        let shipped = game_content::test_support::shipped();
        let mut app = App::new();
        app.init_resource::<SelectedBlock>()
            .init_resource::<LocalHand>()
            .insert_resource(Blocks(shipped.registry.clone()))
            .insert_resource(Items(shipped.items.clone()))
            .add_systems(Update, follow_slot);
        let blocks = placeable_blocks(&shipped.registry).count();
        let tools = (shipped.items.iter())
            .filter(|(_, item)| item.tool.is_some())
            .count();
        for slot in 0..blocks + tools {
            app.insert_resource(SelectedBlock(slot));
            app.update();
            let held = app.world().resource::<LocalHand>().item.unwrap();
            let held = shipped.items.get(held).unwrap();
            assert_eq!(held.tool.is_some(), slot >= blocks, "{held:?}");
            if let Some(block) = placeable_blocks(&shipped.registry).nth(slot) {
                let key = shipped.registry.state_key(block).unwrap();
                assert!(key.starts_with(held.places.as_ref().unwrap()), "{key}");
            }
        }
        app.insert_resource(SelectedBlock(blocks + tools));
        app.update();
        assert_eq!(app.world().resource::<LocalHand>().item, None);
    }
}
