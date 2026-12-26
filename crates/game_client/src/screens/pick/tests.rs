use std::num::NonZeroU16;

use bevy::prelude::*;
use game_protocol::{ItemId, SlotAction, WireStack};
use game_voxel::ItemTypeId;

use super::{Pick, clicked, place};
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
    };
    InventoryMirror::with(7, [(0, stack(0, 1, 9)), (1, stack(1, 2, 1))])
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
    clicked(&inventory(), picked, screen(), slot, secondary, clicks)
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
