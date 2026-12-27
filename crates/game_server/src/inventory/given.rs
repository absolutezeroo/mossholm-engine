//! What is in each player's hand gives it statuses (ADR 0086): which ones is worked out again only when its
//! hand or what it holds changes ([`count_given`]). `gauges` gives them and takes them off.

use bevy::prelude::*;
use game_sim::Items;

use super::{Inventory, SelectedSlot};
use crate::gauges::{BodyRules, ItemsGive};

/// Says what the items of each player whose inventory or hand changed give it: nothing for one that is worn
/// out, as it mines nothing either.
pub(super) fn count_given(
    items: Option<Res<'_, Items>>,
    bodies: Option<Res<'_, BodyRules>>,
    mut players: Query<
        '_,
        '_,
        (&Inventory, &SelectedSlot, &mut ItemsGive),
        Or<(Changed<Inventory>, Changed<SelectedSlot>)>,
    >,
) {
    let (Some(items), Some(bodies)) = (items, bodies) else {
        return;
    };
    for (inventory, selected, mut gives) in &mut players {
        let in_hand = inventory.get(selected.0).filter(|held| {
            let kind = items.id_of(&held.name).and_then(|id| items.get(id));
            kind.is_some_and(|kind| !kind.is_worn_out(held.wear))
        });
        let given = in_hand.map_or(&[][..], |held| bodies.given.held(&held.name));
        gives.set_if_neq(ItemsGive::of(given.iter().copied()));
    }
}

#[cfg(test)]
mod tests {
    use game_content::test_support::shipped;
    use game_persistence::StoredStack;
    use game_protocol::ItemId;

    use super::*;
    use crate::gauges::GivenKinds;

    const PICK: &str = "mossholm_survival:wooden_pickaxe";
    const STICK: &str = "mossholm_survival:stick";

    /// Only the stack of the selected slot counts, whatever its number, and not once it is worn out.
    #[test]
    fn the_item_in_hand_gives_until_it_is_worn_out() {
        let mut app = App::new();
        let mut bodies = BodyRules::default();
        bodies.given = GivenKinds::of_tests(&[(PICK, &[4, 7]), (STICK, &[1])]);
        app.insert_resource(Items(shipped().items))
            .insert_resource(bodies)
            .add_systems(Update, count_given);
        let stack = |slot, name: &str, wear| StoredStack {
            slot,
            item: ItemId::new(u64::from(slot) + 1).unwrap(),
            name: name.to_owned(),
            quantity: std::num::NonZeroU16::MIN,
            wear,
            data: None,
            inside: Vec::new(),
        };
        let held = vec![
            stack(0, PICK, 0),
            stack(1, STICK, 0),
            stack(2, PICK, u16::MAX),
            stack(3, "gone:thing", 0),
        ];
        let inventory = Inventory::from_stored(held);
        let player = app.world_mut().spawn(inventory).id();
        for (slot, expected) in [(0, &[4, 7][..]), (1, &[1]), (2, &[]), (3, &[]), (8, &[])] {
            app.world_mut()
                .entity_mut(player)
                .insert(SelectedSlot(slot));
            app.update();
            let gives = app.world().get::<ItemsGive>(player).unwrap();
            assert_eq!(*gives, ItemsGive::of(expected.iter().copied()), "{slot}");
        }
    }
}
