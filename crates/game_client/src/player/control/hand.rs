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

    use super::super::hotbar::fill_hotbar;
    use super::*;
    use crate::net::inventory::InventoryMirror;

    /// What the place picked holds, whether it places a block or not; past the last, nothing.
    #[test]
    fn the_hand_holds_what_the_place_picked_does() {
        use game_protocol::{ItemId, WireStack};
        use std::num::NonZeroU16;
        let shipped = game_content::test_support::shipped();
        let named = |name| shipped.items.id_of(name).unwrap();
        let stack = |id, kind| WireStack {
            item: ItemId::new(id).unwrap(),
            kind,
            count: NonZeroU16::MIN,
            wear: 0,
            mark: 0,
        };
        let block = named("mossholm_survival:amethyst_block");
        let pick = named("mossholm_survival:wooden_pickaxe");
        let mut app = App::new();
        app.init_resource::<SelectedBlock>()
            .init_resource::<LocalHand>()
            .init_resource::<Hotbar>()
            .insert_resource(Blocks(shipped.registry.clone()))
            .insert_resource(Items(shipped.items.clone()))
            .insert_resource(InventoryMirror::with(
                1,
                [(0, stack(1, block)), (2, stack(2, pick))],
            ))
            .add_systems(Update, (fill_hotbar, follow_slot).chain());
        for (slot, item) in [(0, Some(block)), (1, None), (2, Some(pick)), (9, None)] {
            app.insert_resource(SelectedBlock(slot));
            app.update();
            assert_eq!(app.world().resource::<LocalHand>().item, item, "{slot}");
        }
    }
}
