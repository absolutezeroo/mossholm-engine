//! So many of an item taken from a player into a container: whole or not at all, nothing made
//! nor lost.

use std::collections::BTreeMap;

use game_protocol::PlayerId;
use game_voxel::BlockPos;

use super::*;
use crate::inventory::HeldStack;
use game_persistence::RealmId;

const NAME: &str = "ns:item";

fn number(n: u64) -> ItemId {
    ItemId::new(n).expect("not 0")
}

/// An inventory holding `stacks` as `(slot, name, quantity, wear)`, `first` numbering them.
fn inventory(first: u64, stacks: &[(u16, &str, u16, u16)]) -> Inventory {
    let stacks = (stacks.iter().zip(first..))
        .map(|(&(slot, name, quantity, wear), id)| {
            let stack = HeldStack {
                item: number(id),
                name: name.to_owned(),
                quantity: NonZeroU16::new(quantity).expect("not 0"),
                wear,
                data: None,
                inside: None,
            };
            (slot, stack)
        })
        .collect::<BTreeMap<_, _>>();
    Inventory {
        stacks,
        revision: 0,
    }
}

fn player() -> ItemOwner {
    ItemOwner::Player(PlayerId::FIRST)
}

fn cell() -> ItemOwner {
    ItemOwner::Block(RealmId::MAIN, BlockPos::new(1, 2, 3))
}

/// Takes `count` from `from` into the `slots` of `into`, stacks of 10 at most.
fn moved(
    from: &Inventory,
    into: &Inventory,
    slots: u16,
    count: u32,
) -> Result<(Vec<ItemOp>, Inventory, Inventory), &'static str> {
    let from = Holder {
        owner: player(),
        inventory: from,
        slots: u16::MAX,
        takes: &|_| true,
    };
    let into = Holder {
        owner: cell(),
        inventory: into,
        slots,
        takes: &|_| true,
    };
    plan(from, into, NAME, 10, count, || Some(number(1000)))
}

fn stacks(inventory: &Inventory) -> Vec<(u16, u64, u16, u16)> {
    (inventory.iter())
        .map(|(slot, held)| (slot, held.item.get(), held.quantity.get(), held.wear))
        .collect()
}

#[test]
fn a_stack_moved_whole_keeps_its_id_and_its_wear() {
    let from = inventory(1, &[(4, NAME, 1, 7)]);
    let (ops, from, into) = moved(&from, &inventory(100, &[]), 9, 1).expect("moved");
    assert!(matches!(ops.as_slice(), [ItemOp::Move { .. }]), "{ops:?}");
    assert_eq!(stacks(&from), []);
    assert_eq!(stacks(&into), [(0, 1, 1, 7)]);
}

#[test]
fn what_is_moved_tops_up_then_takes_a_free_slot_from_the_last_stacks_first() {
    let from = inventory(1, &[(0, NAME, 8, 0), (1, NAME, 6, 0)]);
    let into = inventory(100, &[(0, NAME, 7, 0), (1, "ns:other", 1, 0)]);
    let (_, from, into) = moved(&from, &into, 3, 9).expect("moved");
    // Slot 1 goes first: 3 onto the stack of 7, 3 into the free slot; then 3 of slot 0.
    assert_eq!(held(&from, u16::MAX, NAME), 5);
    assert_eq!(held(&into, 3, NAME), 16);
    assert_eq!(stacks(&from), [(0, 1, 5, 0)]);
    assert_eq!(
        stacks(&into),
        [(0, 100, 10, 0), (1, 101, 1, 0), (2, 2, 6, 0)]
    );
}

#[test]
fn part_of_a_stack_gets_an_id_of_its_own() {
    let from = inventory(1, &[(0, NAME, 8, 0)]);
    let (ops, from, into) = moved(&from, &inventory(100, &[]), 9, 3).expect("moved");
    assert!(matches!(ops.as_slice(), [ItemOp::Split { .. }]), "{ops:?}");
    assert_eq!(stacks(&from), [(0, 1, 5, 0)]);
    assert_eq!(stacks(&into), [(0, 1000, 3, 0)]);
}

#[test]
fn what_does_not_fit_or_is_not_held_moves_nothing() {
    let from = inventory(1, &[(0, NAME, 8, 0)]);
    let empty = inventory(100, &[]);
    assert_eq!(moved(&from, &empty, 9, 9).err(), Some("fewer are held"));
    let full = inventory(100, &[(0, NAME, 9, 0), (1, "ns:other", 1, 0)]);
    assert_eq!(moved(&from, &full, 2, 2).err(), Some("no room for them"));
    // A free slot past those the screen counts is none.
    let taken = inventory(100, &[(0, "ns:other", 1, 0)]);
    assert_eq!(moved(&from, &taken, 1, 1).err(), Some("no room for them"));
    assert!(moved(&from, &full, 2, 1).is_ok());
}

#[test]
fn room_counts_what_the_stacks_alike_and_the_free_slots_take() {
    let inventory = inventory(
        1,
        &[(0, NAME, 4, 0), (1, "ns:other", 1, 0), (5, NAME, 1, 0)],
    );
    assert_eq!(room(&inventory, 3, NAME, None, 10), 16);
    assert_eq!(held(&inventory, 3, NAME), 4);
}

#[test]
fn a_change_is_what_went_out_then_what_came_in() {
    let before = inventory(1, &[(0, NAME, 4, 0), (1, "ns:other", 1, 0)]);
    let moved_about = inventory(
        1,
        &[(2, NAME, 3, 0), (0, NAME, 1, 0), (1, "ns:other", 1, 0)],
    );
    let swapped = inventory(1, &[(0, "ns:new", 2, 0), (1, "ns:other", 1, 0)]);
    let before = totals(&before, 9);
    assert_eq!(changes(&before, &totals(&moved_about, 9)), []);
    let out = (NAME.to_owned(), 4, false);
    let came = ("ns:new".to_owned(), 2, true);
    assert_eq!(changes(&before, &totals(&swapped, 9)), [out, came]);
}

#[test]
fn a_slot_changes_by_what_it_loses_then_what_it_gains() {
    let before = inventory(1, &[(0, NAME, 4, 0), (1, "ns:other", 1, 0)]);
    let after = inventory(1, &[(0, NAME, 6, 0), (2, "ns:other", 1, 0)]);
    let change = |slot, item: &str, count, put| SlotChange {
        slot,
        item: item.to_owned(),
        count,
        put,
    };
    assert_eq!(
        slot_changes(&before, &after, 3),
        [
            change(1, "ns:other", 1, false),
            change(0, NAME, 2, true),
            change(2, "ns:other", 1, true),
        ]
    );
    // A slot the screen does not count is not the container's.
    assert_eq!(slot_changes(&before, &after, 1), [change(0, NAME, 2, true)]);
}
