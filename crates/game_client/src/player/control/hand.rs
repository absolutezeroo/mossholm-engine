//! What this client's player holds, as an item: that of the place picked in the block bar. Told to the server for the others to see (`net::hand`), and drawn (`character::held`).

use bevy::prelude::*;
use game_voxel::ItemTypeId;

use super::editing::SelectedBlock;
use super::hotbar::Hotbar;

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
        follow_slot.in_set(crate::schedule::ClientSet::Controls),
    );
}

/// Only when the place picked or what the bar holds changes.
fn follow_slot(
    selected: Res<'_, SelectedBlock>,
    hotbar: Res<'_, Hotbar>,
    mut hand: ResMut<'_, LocalHand>,
) {
    if selected.is_changed() || hotbar.is_changed() {
        let item = hotbar.get(selected.0).item;
        let used = hand.used;
        hand.set_if_neq(LocalHand { item, used });
    }
}

#[cfg(test)]
mod tests {
    use game_sim::{Blocks, Items};

    use super::super::editing::placeable_blocks;
    use super::super::hotbar::fill_hotbar;
    use super::*;

    /// Each slot holds the item that places its block, or a tool or what is consumed; past the last,
    /// nothing.
    #[test]
    fn a_slot_holds_the_item_of_its_block_or_one_that_places_none() {
        let shipped = game_content::test_support::shipped();
        let mut app = App::new();
        app.init_resource::<SelectedBlock>()
            .init_resource::<LocalHand>()
            .init_resource::<Hotbar>()
            .insert_resource(Blocks(shipped.registry.clone()))
            .insert_resource(Items(shipped.items.clone()))
            .add_systems(Update, (fill_hotbar, follow_slot).chain());
        let blocks = placeable_blocks(&shipped.registry).count();
        let others = (shipped.items.iter())
            .filter(|(_, item)| item.tool.is_some() || item.consumed.is_some())
            .count();
        for slot in 0..blocks + others {
            app.insert_resource(SelectedBlock(slot));
            app.update();
            let held = app.world().resource::<LocalHand>().item.unwrap();
            let held = shipped.items.get(held).unwrap();
            let other = held.tool.is_some() || held.consumed.is_some();
            assert_eq!(other, slot >= blocks, "{held:?}");
            if let Some(block) = placeable_blocks(&shipped.registry).nth(slot) {
                let key = shipped.registry.state_key(block).unwrap();
                assert!(key.starts_with(held.places.as_ref().unwrap()), "{key}");
            }
        }
        app.insert_resource(SelectedBlock(blocks + others));
        app.update();
        assert_eq!(app.world().resource::<LocalHand>().item, None);
    }
}
