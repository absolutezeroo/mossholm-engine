//! What is taken of the catalogue and made to go: who may, how much, where, and what it leaves alone.

use game_content::items::ItemRegistry;
use game_persistence::{ItemOwner, StoredStack};
use game_protocol::{FIRST_GRID_SLOT, PlayerId, SlotAction};

use super::super::{Drawn, OpenGrid, Planned, Rules, apply, plan};
use super::*;
use crate::inventory::Inventory;

const BLOCK: &str = "mossholm_survival:amethyst_block";
const OTHER: &str = "mossholm_survival:amber_lamp";
const PICK: &str = "mossholm_survival:wooden_pickaxe";
const SLOTS: u16 = 3;

fn items() -> ItemRegistry {
    game_content::test_support::shipped().items
}

fn count(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap()
}

fn stored(slot: u16, name: &str, quantity: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: count(quantity),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }
}

fn inventory(stacks: &[(u16, &str, u16)]) -> Inventory {
    let stacks = stacks.iter();
    Inventory::from_stored(
        stacks
            .map(|&(slot, name, n)| stored(slot, name, n))
            .collect(),
    )
}

fn held(inventory: &Inventory) -> Vec<(u16, &str, u16)> {
    (inventory.iter())
        .map(|(slot, stack)| (slot, stack.name.as_str(), stack.quantity.get()))
        .collect()
}

fn slot(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

/// Does `action` for a player with the catalogue, or without.
fn act(inventory: &mut Inventory, action: &SlotAction, catalogue: bool) -> Result<(), Rejected> {
    let items = items();
    let grid = OpenGrid {
        columns: 2,
        count: 4,
        kinds: Vec::new(),
    };
    let rules = Rules {
        items: &items,
        slots: SLOTS,
        groups: &[],
        shown: &[],
        worn: None,
        grid: Some(&grid),
        recipes: None,
        catalogue,
        drawn: Drawn::ALL,
        owner: ItemOwner::Player(PlayerId::FIRST),
        other: None,
        ground: None,
    };
    let mut next = 100;
    let planned = plan(inventory, &rules, action, || {
        next += 1;
        ItemId::new(next)
    })?;
    let Planned::Ops(ops) = planned else {
        panic!("{planned:?}");
    };
    for op in &ops {
        apply(inventory, op);
    }
    Ok(())
}

fn take(name: &str, n: u16, to: Option<SlotRef>) -> SlotAction {
    SlotAction::Take {
        item: items().id_of(name).unwrap(),
        count: count(n),
        to,
        revision: 0,
    }
}

/// `action` by a client that saw `inventory` as it is.
fn now(inventory: &Inventory, action: SlotAction) -> SlotAction {
    let revision = inventory.revision();
    match action {
        SlotAction::Take {
            item, count, to, ..
        } => SlotAction::Take {
            item,
            count,
            to,
            revision,
        },
        _ => SlotAction::DiscardAll { revision },
    }
}

fn all(inventory: &Inventory) -> SlotAction {
    now(inventory, SlotAction::DiscardAll { revision: 0 })
}

fn seen(inventory: &Inventory, at: u16) -> Seen {
    let stack = inventory.get(at).unwrap();
    Seen {
        at: slot(at),
        item: stack.item,
        count: stack.quantity,
        revision: inventory.revision(),
    }
}

/// None of it is for a player whose mode has no catalogue, whatever its client says.
#[test]
fn a_mode_without_a_catalogue_takes_and_destroys_nothing() {
    let mut mine = inventory(&[(0, BLOCK, 5)]);
    let discard = SlotAction::Discard {
        from: seen(&mine, 0),
        count: count(1),
    };
    for action in [take(OTHER, 1, None), discard, all(&mine)] {
        let refused = act(&mut mine, &action, false);
        assert_eq!(refused, Err(Rejected::Invalid), "{action:?}");
    }
    assert_eq!(held(&mine), [(0, BLOCK, 5)]);
}

#[test]
fn what_is_taken_tops_up_its_stacks_then_a_free_slot() {
    let max = items()
        .get(items().id_of(BLOCK).unwrap())
        .unwrap()
        .max_stack;
    let mut mine = inventory(&[(0, OTHER, 1), (1, BLOCK, max - 1)]);
    act(&mut mine, &take(BLOCK, 3, None), true).unwrap();
    assert_eq!(held(&mine), [(0, OTHER, 1), (1, BLOCK, max), (2, BLOCK, 2)]);
    // Full: what fits, then nothing.
    act(&mut mine, &take(BLOCK, max, None), true).unwrap();
    assert_eq!(mine.get(2).unwrap().quantity.get(), max);
    let full = act(&mut mine, &take(BLOCK, 1, None), true);
    assert_eq!(full, Err(Rejected::NoRoom));
}

/// No more than a stack at once, no type there is not, no slot there is not nor of another container.
#[test]
fn what_cannot_be_is_refused() {
    let mut mine = inventory(&[]);
    let screen = SlotRef {
        container: Container::Screen { session: 1 },
        slot: 0,
    };
    let unknown = SlotAction::Take {
        item: ItemTypeId(u16::MAX),
        count: count(1),
        to: None,
        revision: 0,
    };
    for action in [
        take(PICK, 2, None),
        take(BLOCK, u16::MAX, None),
        take(BLOCK, 1, Some(slot(SLOTS))),
        take(BLOCK, 1, Some(slot(FIRST_GRID_SLOT + 4))),
        take(BLOCK, 1, Some(screen)),
        unknown,
        all(&mine),
    ] {
        let refused = act(&mut mine, &action, true);
        assert_eq!(refused, Err(Rejected::Invalid), "{action:?}");
    }
    assert_eq!(held(&mine), []);
}

/// What lay in the slot goes to a free one, for good without one; a stack with others inside stays.
#[test]
fn a_slot_named_is_given_up_to_what_is_taken() {
    let mut mine = inventory(&[(0, BLOCK, 5), (1, OTHER, 2)]);
    act(&mut mine, &take(PICK, 1, Some(slot(0))), true).unwrap();
    assert_eq!(held(&mine), [(0, PICK, 1), (1, OTHER, 2), (2, BLOCK, 5)]);
    // Nothing is destroyed for a client that saw other stacks: those of another mode, or before one came.
    let revision = mine.revision().wrapping_add(1);
    let elsewhere = SlotAction::Take {
        item: items().id_of(BLOCK).unwrap(),
        count: count(1),
        to: Some(slot(1)),
        revision,
    };
    for stale in [elsewhere, SlotAction::DiscardAll { revision }] {
        assert_eq!(act(&mut mine, &stale, true), Err(Rejected::Stale));
    }
    let over = take(BLOCK, 1, Some(slot(1)));
    let over = now(&mine, over);
    act(&mut mine, &over, true).unwrap();
    assert_eq!(held(&mine), [(0, PICK, 1), (1, BLOCK, 1), (2, BLOCK, 5)]);
    act(&mut mine, &take(BLOCK, 4, Some(slot(1))), true).unwrap();
    assert_eq!(mine.get(1).unwrap().quantity.get(), 5);

    let full = StoredStack {
        inside: vec![stored(0, OTHER, 1)],
        ..stored(0, BLOCK, 1)
    };
    let others = [stored(1, BLOCK, 1), stored(2, BLOCK, 1)];
    let mut mine = Inventory::from_stored([vec![full], others.into()].concat());
    let refused = act(&mut mine, &take(PICK, 1, Some(slot(0))), true);
    assert_eq!(refused, Err(Rejected::Invalid));
    let everything = all(&mine);
    act(&mut mine, &everything, true).unwrap();
    assert_eq!(held(&mine), [(0, BLOCK, 1)]);
}

#[test]
fn stacks_go_for_good() {
    let mut mine = inventory(&[(0, BLOCK, 5), (2, OTHER, 2), (FIRST_GRID_SLOT, PICK, 1)]);
    let discard = |mine: &Inventory, n| SlotAction::Discard {
        from: seen(mine, 0),
        count: count(n),
    };
    let too_many = discard(&mine, 6);
    assert_eq!(act(&mut mine, &too_many, true), Err(Rejected::Invalid));
    let some = discard(&mine, 2);
    act(&mut mine, &some, true).unwrap();
    assert_eq!(mine.get(0).unwrap().quantity.get(), 3);
    // What its client saw is no longer there.
    assert_eq!(act(&mut mine, &some, true), Err(Rejected::Stale));
    let everything = all(&mine);
    act(&mut mine, &everything, true).unwrap();
    assert_eq!(held(&mine), []);
}
