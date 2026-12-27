use std::num::NonZeroU16;

use bevy::prelude::*;
use game_protocol::{Container, ItemId, SlotAction, SlotRef, WireStack};
use game_voxel::ItemTypeId;

use super::{Pick, clicked, split, spreads, thrown};
use crate::net::inventory::InventoryMirror;

fn count(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap()
}

/// Slot 0: nine of type 0. Slot 1: one of type 1. Slot 2: empty.
fn inventory() -> InventoryMirror {
    let stack = |kind, item, n| WireStack {
        kind: ItemTypeId(kind),
        item: ItemId::new(item).unwrap(),
        count: count(n),
        wear: 0,
        mark: 0,
    };
    InventoryMirror::with(7, [(0, stack(0, 1, 9)), (1, stack(1, 2, 1))])
}

fn place(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

fn screen() -> Entity {
    Entity::from_bits(1)
}

fn click(
    picked: Option<Pick>,
    slot: u16,
    secondary: bool,
    clicks: u8,
) -> (Option<SlotAction>, Option<Pick>) {
    clicked(
        &inventory(),
        picked,
        screen(),
        place(slot),
        secondary,
        clicks,
    )
}

#[test]
fn a_stack_is_picked_up_then_put_down_or_swapped() {
    let (action, picked) = click(None, 0, false, 1);
    assert_eq!(action, None);

    let (action, left) = click(picked, 2, false, 1);
    assert!(
        matches!(action, Some(SlotAction::Move { from, to, count: n })
            if from.at == place(0) && from.revision == 7 && to == place(2) && n == count(9)),
        "{action:?}"
    );
    assert_eq!(left, None);

    let (action, left) = click(picked, 1, false, 1);
    assert!(
        matches!(action, Some(SlotAction::Swap { to, .. }) if to == place(1)),
        "{action:?}"
    );
    assert_eq!(left, None);

    assert_eq!(click(picked, 0, false, 1), (None, None), "put back");
    assert_eq!(click(None, 2, false, 1), (None, None), "nothing there");
}

#[test]
fn half_a_stack_goes_down_one_at_a_time_and_never_swaps() {
    let (action, picked) = click(None, 0, true, 1);
    assert_eq!(action, None);

    let (action, left) = click(picked, 2, true, 1);
    assert!(
        matches!(action, Some(SlotAction::Move { count: n, .. }) if n == count(1)),
        "{action:?}"
    );
    let (action, _) = click(left, 2, false, 1);
    assert!(
        matches!(action, Some(SlotAction::Move { count: n, .. }) if n == count(4)),
        "the rest of the half: {action:?}"
    );

    assert_eq!(click(picked, 1, false, 1), (None, picked));
}

#[test]
fn a_double_click_gathers_and_a_stack_gone_is_let_go() {
    let (_, picked) = click(None, 0, false, 1);
    let (action, left) = click(picked, 0, false, 2);
    assert!(
        matches!(action, Some(SlotAction::Merge { into }) if into.at == place(0)),
        "{action:?}"
    );
    assert_eq!(left, None);

    let gone = picked.map(|pick| Pick {
        item: ItemId::new(99).unwrap(),
        ..pick
    });
    assert_eq!(click(gone, 2, false, 1), (None, None));
}

#[test]
fn a_drag_spreads_a_whole_stack_over_the_slots_it_takes() {
    let mirror = inventory();
    let (_, picked) = click(None, 0, false, 1);
    let pick = picked.unwrap();
    // Not its own slot, nor another type, nor a slot twice.
    assert!(spreads(&mirror, pick, &[], place(2)));
    assert!(!spreads(&mirror, pick, &[], place(0)));
    assert!(!spreads(&mirror, pick, &[], place(1)));
    assert!(!spreads(&mirror, pick, &[place(2)], place(2)));
    // Half a stack is not spread.
    let (_, half) = click(None, 0, true, 1);
    assert!(!spreads(&mirror, half.unwrap(), &[], place(2)));

    assert_eq!(split(&mirror, pick, vec![place(2)]), None);
    assert!(
        matches!(split(&mirror, pick, vec![place(2), place(3)]), Some(SlotAction::Split { from, over })
            if from.at == place(0) && over.as_slice() == [place(2), place(3)]),
    );
}

/// A stack of the inventory goes to a container's slot, each side at its own revision.
#[test]
fn a_stack_goes_down_in_the_container_the_screen_shows() {
    let mirror = inventory().showing(3, 1, []);
    let there = |session| SlotRef {
        container: Container::Screen { session },
        slot: 0,
    };
    let at = |picked, slot| clicked(&mirror, picked, screen(), slot, false, 1);
    let (_, picked) = at(None, place(0));
    let (action, _) = at(picked, there(3));
    assert!(
        matches!(action, Some(SlotAction::Move { from, to, .. })
            if from.revision == 7 && to == there(3)),
        "{action:?}"
    );
    // A container that is not held takes nothing.
    assert_eq!(at(picked, there(4)), (None, None));
}

#[test]
fn what_is_picked_is_thrown_around_the_window() {
    let mirror = inventory();
    let (_, picked) = click(None, 0, false, 1);
    let pick = picked.unwrap();
    let of = |action: Option<SlotAction>| match action {
        Some(SlotAction::Drop { from, count: n }) if from.at == place(0) => n.get(),
        other => panic!("{other:?}"),
    };
    let (action, left) = thrown(&mirror, pick, false);
    assert_eq!((of(action), left), (9, None));
    let (action, left) = thrown(&mirror, pick, true);
    assert_eq!((of(action), left.unwrap().count), (1, count(8)));
    // In the catalogue it goes for good, as much of it.
    let mut hand = super::Picked {
        pick: picked,
        asked: None,
    };
    assert!(
        hand.discarded(&mirror, Entity::from_bits(2), true)
            .is_none()
    );
    let one = hand.discarded(&mirror, screen(), true);
    assert!(matches!(one, Some(SlotAction::Discard { count: n, .. }) if n == count(1)));
    let rest = hand.discarded(&mirror, screen(), false);
    assert!(matches!(rest, Some(SlotAction::Discard { count: n, .. }) if n == count(8)));
    assert!(!hand.is_some());
    // Another stack is there by now.
    let other = InventoryMirror::with(8, []);
    assert_eq!(thrown(&other, pick, false), (None, None));
}
