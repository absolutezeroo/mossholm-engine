//! What is in each player's hand, what it wears and the realm it is in give it statuses (ADR 0086, 0109): which ones is
//! worked out again only when one of them changes ([`count_given`]). `gauges` gives them and takes them off.

use bevy::prelude::*;
use game_sim::Items;

use super::{Improves, Inventory, SelectedSlot, WornItems, given_by};
use crate::gauges::{BodyRules, ItemsGive, RealmGives};
use crate::realm::{InRealm, Realms};

/// On a player: the slot of the item it draws (`crate::drawing`), if it draws one, which gives what it does then.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Draws(pub Option<u16>);

/// Who has other items than a moment ago, or is elsewhere.
type Otherwise = Or<(
    Changed<Inventory>,
    Changed<SelectedSlot>,
    Changed<Draws>,
    Changed<InRealm>,
)>;

/// Says what the items of each player whose inventory, hand or realm changed give it, and its realm.
pub(super) fn count_given(
    items: Option<Res<'_, Items>>,
    bodies: Option<Res<'_, BodyRules>>,
    (worn, improves): (Option<Res<'_, WornItems>>, Option<Res<'_, Improves>>),
    mut players: Query<
        '_,
        '_,
        (
            &Inventory,
            &SelectedSlot,
            &Draws,
            Option<&InRealm>,
            &mut ItemsGive,
        ),
        Otherwise,
    >,
    realms: Realms<'_, '_, Option<&'static RealmGives>>,
) {
    let (Some(items), Some(bodies)) = (items, bodies) else {
        return;
    };
    for (inventory, selected, draws, of, mut gives) in &mut players {
        let held = (inventory, Some(*selected));
        let all = given_by(
            held,
            &items,
            (&bodies.given, worn.as_deref(), improves.as_deref()),
        );
        let drawn = (draws.0.and_then(|slot| inventory.get(slot))).filter(|held| {
            let kind = items.id_of(&held.name).and_then(|id| items.get(id));
            kind.is_some_and(|kind| !kind.is_worn_out(held.wear))
        });
        let drawn = drawn.map_or(&[][..], |held| bodies.given.drawn(&held.name));
        let of_realm = of.and_then(|of| realms.get(of.0)).flatten();
        let of_realm = of_realm.map_or(&[][..], |gives| &gives.0);
        gives.set_if_neq(all.and(drawn).and(of_realm));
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
        // Drawn, it gives more, whatever is in the hand a moment later; let go, no longer.
        for (slot, draws, expected) in [
            (1, Some(1), &[1, 1, 9][..]),
            (0, Some(1), &[4, 7, 1, 9]),
            (0, Some(0), &[4, 7]),
            (1, None, &[1]),
        ] {
            app.world_mut()
                .entity_mut(player)
                .insert((SelectedSlot(slot), Draws(draws)));
            app.update();
            let gives = app.world().get::<ItemsGive>(player).unwrap();
            assert_eq!(
                *gives,
                ItemsGive::of(expected.iter().copied()),
                "{slot} {draws:?}"
            );
        }
    }

    /// What its realm gives comes with it and goes with it, whatever it holds.
    #[test]
    fn a_realm_gives_whoever_is_in_it() {
        use game_persistence::RealmId;

        let mut app = App::new();
        app.insert_resource(Items(shipped().items))
            .insert_resource(BodyRules::default())
            .add_systems(Update, count_given);
        let other = RealmId::new(4).unwrap();
        let world = app.world_mut();
        crate::realm::open_realm(world, RealmId::MAIN);
        let realm = crate::realm::open_realm(world, other);
        world.entity_mut(realm).insert(RealmGives(vec![3, 5]));
        let player = world
            .spawn((Inventory::default(), InRealm(RealmId::MAIN)))
            .id();
        for (realm, expected) in [
            (RealmId::MAIN, &[][..]),
            (other, &[3, 5]),
            (RealmId::MAIN, &[]),
        ] {
            app.world_mut().entity_mut(player).insert(InRealm(realm));
            app.update();
            let gives = app.world().get::<ItemsGive>(player).unwrap();
            assert_eq!(*gives, ItemsGive::of(expected.iter().copied()), "{realm:?}");
        }
    }
}
