//! What this client's player holds, as an item: that of the place picked in the block bar. Told to the server for the others to see (`net::hand`), and drawn (`character::held`).

use bevy::prelude::*;

use super::editing::SelectedBlock;
use super::hotbar::Hotbar;
use crate::local_player::LocalHand;
use crate::net::inventory::InventoryMirror;

pub(super) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<LocalHand>(app);
    app.init_resource::<LocalHand>().add_systems(
        Update,
        follow_slot.in_set(crate::schedule::ClientSet::Controls),
    );
}

/// Only when the place picked, what the bar holds or the inventory changes.
fn follow_slot(
    selected: Res<'_, SelectedBlock>,
    hotbar: Res<'_, Hotbar>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mut hand: ResMut<'_, LocalHand>,
) {
    let told = mirror.as_ref().is_some_and(DetectChanges::is_changed);
    if selected.is_changed() || hotbar.is_changed() || told {
        let item = hotbar.get(selected.0).item;
        let stack = mirror.as_ref().and_then(|mirror| {
            let stack = mirror.get(u16::try_from(selected.0).ok()?)?;
            Some((Some(stack.kind), mirror.is_improved(stack.mark)))
        });
        let improved = stack == Some((item, true));
        let used = hand.used;
        hand.set_if_neq(LocalHand {
            item,
            improved,
            used,
        });
    }
}

#[cfg(test)]
mod tests {
    use game_sim::{Blocks, Items};

    use super::super::hotbar::fill_hotbar;
    use super::*;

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

    /// As the stack of the place picked is, told after it or with it.
    #[test]
    fn the_hand_is_improved_as_its_stack_is() {
        use game_protocol::{BoundedList, Improved, ItemId, Label, UiToClient, WireStack};
        use std::num::NonZeroU16;
        let shipped = game_content::test_support::shipped();
        let pick = shipped.items.id_of("mossholm_survival:wooden_pickaxe");
        let stack = WireStack {
            item: ItemId::new(1).unwrap(),
            kind: pick.unwrap(),
            count: NonZeroU16::MIN,
            wear: 0,
            mark: 5,
        };
        let mut app = App::new();
        app.init_resource::<SelectedBlock>()
            .init_resource::<LocalHand>()
            .init_resource::<Hotbar>()
            .insert_resource(Blocks(shipped.registry))
            .insert_resource(Items(shipped.items))
            .insert_resource(InventoryMirror::with(1, [(0, stack)]))
            .add_systems(Update, (fill_hotbar, follow_slot).chain());
        let improved = |app: &mut App, number| {
            let one = Improved { number, level: 1 };
            let label = Label {
                improved: BoundedList::new(vec![one]).unwrap(),
                ..Label::default()
            };
            let mut mirror = app.world_mut().resource_mut::<InventoryMirror>();
            mirror.apply(UiToClient::Label { mark: 5, label });
            app.update();
            app.world().resource::<LocalHand>().improved
        };
        assert!(improved(&mut app, Some(0)));
        // By what no pack of this world has any more: as any other.
        assert!(!improved(&mut app, None));
        assert!(improved(&mut app, Some(0)));
        app.insert_resource(SelectedBlock(1));
        app.update();
        assert!(!app.world().resource::<LocalHand>().improved);
    }
}
