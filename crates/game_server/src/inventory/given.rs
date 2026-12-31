//! What is in each player's hand and what it wears give it statuses (ADR 0086): which ones is worked out again
//! only when its hand or what it holds changes ([`count_given`]). `gauges` gives them and takes them off.

use bevy::prelude::*;
use game_sim::Items;

use super::{Inventory, SelectedSlot, WornItems, given_by};
use crate::gauges::{BodyRules, ItemsGive};

/// On a player: whether the item in its hand is drawn (`crate::drawing`), so gives what it does then.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Draws(pub bool);

/// Says what the items of each player whose inventory or hand changed give it.
pub(super) fn count_given(
    items: Option<Res<'_, Items>>,
    bodies: Option<Res<'_, BodyRules>>,
    worn: Option<Res<'_, WornItems>>,
    mut players: Query<
        '_,
        '_,
        (&Inventory, &SelectedSlot, &Draws, &mut ItemsGive),
        Or<(Changed<Inventory>, Changed<SelectedSlot>, Changed<Draws>)>,
    >,
) {
    let (Some(items), Some(bodies)) = (items, bodies) else {
        return;
    };
    for (inventory, selected, draws, mut gives) in &mut players {
        let held = (inventory, Some(*selected));
        let all = given_by(held, &items, (&bodies.given, worn.as_deref()));
        let drawn = inventory.get(selected.0).filter(|_| draws.0);
        let drawn = drawn.map_or(&[][..], |held| bodies.given.drawn(&held.name));
        gives.set_if_neq(all.and(drawn));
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
        bodies.given =
            GivenKinds::of_tests(&[(PICK, &[4, 7]), (STICK, &[1])]).and_drawn(STICK, &[1, 9]);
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
        // Drawn, it gives more; another in the hand, or let go, no longer.
        for (slot, draws, expected) in [
            (1, true, &[1, 1, 9][..]),
            (0, true, &[4, 7]),
            (1, false, &[1]),
        ] {
            app.world_mut()
                .entity_mut(player)
                .insert((SelectedSlot(slot), Draws(draws)));
            app.update();
            let gives = app.world().get::<ItemsGive>(player).unwrap();
            assert_eq!(
                *gives,
                ItemsGive::of(expected.iter().copied()),
                "{slot} {draws}"
            );
        }
    }
}
