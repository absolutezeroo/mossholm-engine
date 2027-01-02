//! The slot actions on their own: what each one comes to, what is refused, and that whatever a
//! client asks, no item appears nor goes and every operation finds its stacks where the database
//! has them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use game_persistence::{RealmId, StoredStack};
use game_protocol::{BoundedList, PlayerId};
use proptest::prelude::*;

use super::*;

const BLOCK: &str = "mossholm_survival:amethyst_block";
const OTHER: &str = "mossholm_survival:amber_lamp";
const PICK: &str = "mossholm_survival:wooden_pickaxe";
const SLOTS: u16 = 9;
/// A screen's groups: three held slots, then six of storage.
const GROUPS: [(SlotHolder, u16); 2] = [(SlotHolder::Player, 3), (SlotHolder::Player, 6)];

static ITEMS: LazyLock<ItemRegistry> =
    LazyLock::new(|| game_content::test_support::shipped().items);

fn owner() -> ItemOwner {
    ItemOwner::Player(PlayerId::new(1).unwrap())
}

fn count(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap()
}

/// An inventory holding `stacks` as `(slot, type, quantity)`, each with its slot plus one as id.
fn inventory(stacks: &[(u16, &str, u16)]) -> Inventory {
    Inventory::from_stored(
        stacks
            .iter()
            .map(|&(slot, name, quantity)| StoredStack {
                item: ItemId::new(u64::from(slot) + 1).unwrap(),
                name: name.to_owned(),
                quantity: count(quantity),
                slot,
                wear: 0,
                data: None,
                inside: Vec::new(),
            })
            .collect(),
    )
}

fn held(inventory: &Inventory) -> Vec<(u16, &str, u16)> {
    inventory
        .iter()
        .map(|(slot, stack)| (slot, stack.name.as_str(), stack.quantity.get()))
        .collect()
}

fn here(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

/// What a client that is up to date sees in `slot`.
fn seen(inventory: &Inventory, slot: u16) -> Seen {
    let stack = inventory.get(slot).unwrap();
    Seen {
        at: here(slot),
        item: stack.item,
        count: stack.quantity,
        revision: inventory.revision(),
    }
}

fn over(slots: &[u16]) -> BoundedList<SlotRef, { game_protocol::MAX_SPLIT_SLOTS }> {
    BoundedList::new(slots.iter().map(|&slot| here(slot)).collect()).unwrap()
}

/// Plans `action` and applies it, new stacks numbered from 100.
fn act(inventory: &mut Inventory, action: &SlotAction) -> Result<Vec<ItemOp>, Rejected> {
    let rules = Rules {
        items: &ITEMS,
        slots: SLOTS,
        groups: &GROUPS,
        shown: &[],
        worn: None,
        grid: None,
        recipes: None,
        catalogue: false,
        drawn: Drawn::ALL,
        owner: owner(),
        other: None,
        ground: None,
    };
    let mut next = 100
        + inventory
            .iter()
            .map(|(_, s)| s.item.get())
            .max()
            .unwrap_or(0);
    let planned = plan(inventory, &rules, action, || {
        next += 1;
        ItemId::new(next)
    })?;
    let Planned::Ops(ops) = planned else {
        return Ok(Vec::new());
    };
    for op in &ops {
        apply(inventory, op);
    }
    Ok(ops)
}

#[test]
fn a_move_takes_the_whole_stack_part_of_it_or_tops_another_up() {
    let mut mine = inventory(&[(0, BLOCK, 50), (1, BLOCK, 90), (2, OTHER, 3)]);
    let part = SlotAction::Move {
        from: seen(&mine, 0),
        to: here(4),
        count: count(20),
    };
    assert!(matches!(
        act(&mut mine, &part).unwrap().as_slice(),
        [ItemOp::Split { .. }]
    ));
    let whole = SlotAction::Move {
        from: seen(&mine, 4),
        to: here(5),
        count: count(20),
    };
    assert!(matches!(
        act(&mut mine, &whole).unwrap().as_slice(),
        [ItemOp::Move { .. }]
    ));
    // Only what fits goes: 9 of the 30.
    let top_up = SlotAction::Move {
        from: seen(&mine, 0),
        to: here(1),
        count: count(30),
    };
    assert!(matches!(
        act(&mut mine, &top_up).unwrap().as_slice(),
        [ItemOp::Merge { .. }]
    ));
    assert_eq!(
        held(&mine),
        [
            (0, BLOCK, 21),
            (1, BLOCK, 99),
            (2, OTHER, 3),
            (5, BLOCK, 20)
        ]
    );

    for refused in [
        // Onto another type, onto itself, onto a full stack, past the inventory, more than held.
        (0, 2, 1),
        (0, 0, 1),
        (0, 1, 1),
        (0, SLOTS, 1),
        (0, 3, 22),
    ] {
        let (from, to, n) = refused;
        let action = SlotAction::Move {
            from: seen(&mine, from),
            to: here(to),
            count: count(n),
        };
        assert_eq!(
            act(&mut mine, &action),
            Err(Rejected::Invalid),
            "{refused:?}"
        );
    }
}

#[test]
fn stacks_that_carry_different_data_never_merge() {
    let kept = |slot: u16, quantity: u16, data: Option<u8>| StoredStack {
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        name: BLOCK.to_owned(),
        quantity: count(quantity),
        slot,
        wear: 0,
        data: data.map(|byte| vec![byte].into()),
        inside: Vec::new(),
    };
    let mut mine = Inventory::from_stored(vec![kept(0, 10, Some(1)), kept(1, 20, Some(2))]);
    // A part has nowhere to go: the other stack carries something else.
    let part = SlotAction::Move {
        from: seen(&mine, 0),
        to: here(1),
        count: count(5),
    };
    assert!(act(&mut mine, &part).is_err());
    // The whole stack changes places with it.
    let whole = SlotAction::Move {
        from: seen(&mine, 0),
        to: here(1),
        count: count(10),
    };
    assert!(matches!(
        act(&mut mine, &whole).unwrap().as_slice(),
        [ItemOp::Swap { .. }]
    ));
    assert_eq!(held(&mine), [(0, BLOCK, 20), (1, BLOCK, 10)]);
}

#[test]
fn what_the_client_saw_must_still_be_there() {
    let mut mine = inventory(&[(0, BLOCK, 50), (1, OTHER, 3)]);
    let good = seen(&mine, 0);
    for stale in [
        Seen {
            count: count(49),
            ..good
        },
        Seen {
            item: ItemId::new(2).unwrap(),
            ..good
        },
        Seen {
            revision: good.revision.wrapping_add(1),
            ..good
        },
        Seen {
            at: here(7),
            ..good
        },
    ] {
        let action = SlotAction::Swap {
            from: stale,
            to: here(1),
        };
        assert_eq!(act(&mut mine, &action), Err(Rejected::Stale), "{stale:?}");
    }
    // The same move twice: the second no longer finds what it saw.
    let action = SlotAction::Move {
        from: good,
        to: here(3),
        count: count(50),
    };
    assert!(act(&mut mine, &action).is_ok());
    assert_eq!(act(&mut mine, &action), Err(Rejected::Stale));
}

#[test]
fn a_drag_gives_each_slot_the_same_share_and_keeps_the_rest() {
    let mut mine = inventory(&[(0, BLOCK, 20), (2, BLOCK, 98)]);
    let action = SlotAction::Split {
        from: seen(&mine, 0),
        over: over(&[1, 2, 3]),
    };
    act(&mut mine, &action).unwrap();
    // 6 each; the stack at 98 takes 1.
    assert_eq!(
        held(&mine),
        [(0, BLOCK, 7), (1, BLOCK, 6), (2, BLOCK, 99), (3, BLOCK, 6)]
    );
    // All of it, the last share the stack itself.
    let mut mine = inventory(&[(0, BLOCK, 4)]);
    let action = SlotAction::Split {
        from: seen(&mine, 0),
        over: over(&[1, 2]),
    };
    let ops = act(&mut mine, &action).unwrap();
    assert!(matches!(
        ops.as_slice(),
        [ItemOp::Split { .. }, ItemOp::Move { .. }]
    ));
    assert_eq!(held(&mine), [(1, BLOCK, 2), (2, BLOCK, 2)]);

    let mut mine = inventory(&[(0, BLOCK, 2), (4, OTHER, 1)]);
    let before = mine.clone();
    for slots in [
        &[] as &[u16],
        &[1, 2, 3],
        &[1, 1],
        &[0, 1],
        &[1, 4],
        &[1, SLOTS],
    ] {
        let action = SlotAction::Split {
            from: seen(&mine, 0),
            over: over(slots),
        };
        assert_eq!(act(&mut mine, &action), Err(Rejected::Invalid), "{slots:?}");
    }
    assert_eq!(mine, before);
}

#[test]
fn a_gather_fills_one_stack_from_the_others_in_slot_order() {
    let mut mine = inventory(&[
        (0, BLOCK, 40),
        (1, OTHER, 5),
        (2, BLOCK, 30),
        (3, BLOCK, 50),
    ]);
    let action = SlotAction::Merge {
        into: seen(&mine, 2),
    };
    act(&mut mine, &action).unwrap();
    assert_eq!(held(&mine), [(1, OTHER, 5), (2, BLOCK, 99), (3, BLOCK, 21)]);
    // Full, or alone of its type: nothing to do.
    for slot in [2, 1] {
        let action = SlotAction::Merge {
            into: seen(&mine, slot),
        };
        assert_eq!(act(&mut mine, &action), Err(Rejected::Invalid), "{slot}");
    }
}

#[test]
fn a_swap_exchanges_two_stacks_and_a_hotbar_slot_is_one_of_the_inventory() {
    let mut mine = inventory(&[(0, PICK, 1), (1, OTHER, 5)]);
    let action = SlotAction::Swap {
        from: seen(&mine, 0),
        to: here(1),
    };
    act(&mut mine, &action).unwrap();
    assert_eq!(held(&mine), [(0, OTHER, 5), (1, PICK, 1)]);

    let rules = Rules {
        items: &ITEMS,
        slots: SLOTS,
        groups: &GROUPS,
        shown: &[],
        worn: None,
        grid: None,
        recipes: None,
        catalogue: false,
        drawn: Drawn::ALL,
        owner: owner(),
        other: None,
        ground: None,
    };
    let select = |slot| plan(&mine, &rules, &SlotAction::SelectHotbar { slot }, || None);
    assert_eq!(select(8), Ok(Planned::Select(8)));
    assert_eq!(select(9), Err(Rejected::Invalid));
    assert_eq!(
        plan(&mine, &rules, &SlotAction::QuickStack, || None),
        Err(Rejected::NotYet)
    );
}

#[test]
fn a_quick_move_tops_up_the_other_group_then_takes_its_first_empty_slot() {
    let mut mine = inventory(&[(0, BLOCK, 50), (3, BLOCK, 90), (4, OTHER, 3)]);
    let action = SlotAction::QuickMove {
        from: seen(&mine, 0),
    };
    assert!(matches!(
        act(&mut mine, &action).unwrap().as_slice(),
        [ItemOp::Merge { .. }, ItemOp::Move { .. }]
    ));
    assert_eq!(held(&mine), [(3, BLOCK, 99), (4, OTHER, 3), (5, BLOCK, 41)]);
    // And back, from the storage to the held slots.
    let action = SlotAction::QuickMove {
        from: seen(&mine, 4),
    };
    act(&mut mine, &action).unwrap();
    assert_eq!(held(&mine), [(0, OTHER, 3), (3, BLOCK, 99), (5, BLOCK, 41)]);

    // With no screen open there is nowhere to send a stack.
    let rules = Rules {
        items: &ITEMS,
        slots: SLOTS,
        groups: &[],
        shown: &[],
        worn: None,
        grid: None,
        recipes: None,
        catalogue: false,
        drawn: Drawn::ALL,
        owner: owner(),
        other: None,
        ground: None,
    };
    let action = SlotAction::QuickMove {
        from: seen(&mine, 3),
    };
    assert_eq!(
        plan(&mine, &rules, &action, || None),
        Err(Rejected::Invalid)
    );
}

#[test]
fn a_sort_orders_the_storage_and_leaves_the_held_slots() {
    let mut mine = inventory(&[
        (0, BLOCK, 5),
        (4, OTHER, 3),
        (6, BLOCK, 10),
        (7, OTHER, 4),
        (8, BLOCK, 95),
    ]);
    let action = SlotAction::Sort {
        container: Container::Player,
    };
    act(&mut mine, &action).unwrap();
    assert_eq!(
        held(&mine),
        [(0, BLOCK, 5), (3, OTHER, 7), (4, BLOCK, 99), (5, BLOCK, 6)]
    );
    // Already in order: nothing to do.
    assert_eq!(act(&mut mine, &action), Err(Rejected::Invalid));
}

#[test]
fn no_id_left_changes_nothing() {
    let mine = inventory(&[(0, BLOCK, 50)]);
    let rules = Rules {
        items: &ITEMS,
        slots: SLOTS,
        groups: &GROUPS,
        shown: &[],
        worn: None,
        grid: None,
        recipes: None,
        catalogue: false,
        drawn: Drawn::ALL,
        owner: owner(),
        other: None,
        ground: None,
    };
    for action in [
        SlotAction::Move {
            from: seen(&mine, 0),
            to: here(1),
            count: count(10),
        },
        SlotAction::Split {
            from: seen(&mine, 0),
            over: over(&[1, 2]),
        },
    ] {
        assert_eq!(plan(&mine, &rules, &action, || None), Err(Rejected::NoIds));
    }
}

/// The rows of the database: each operation must find exactly the stacks it names, as its
/// statements do.
fn replay(rows: &mut BTreeMap<u16, (ItemId, String, u16)>, op: &ItemOp) {
    fn row(rows: &BTreeMap<u16, (ItemId, String, u16)>, stack: Stack) -> (ItemId, String, u16) {
        let row = rows.get(&stack.at.slot).expect("a stack in the slot named");
        assert_eq!(
            (row.0, row.2),
            (stack.item, stack.quantity.get()),
            "the stack named: {stack:?}"
        );
        row.clone()
    }
    fn set(rows: &mut BTreeMap<u16, (ItemId, String, u16)>, slot: u16, row: (ItemId, String, u16)) {
        if row.2 > 0 {
            rows.insert(slot, row);
        } else {
            rows.remove(&slot);
        }
    }
    match *op {
        ItemOp::Move { from, to } => {
            let moved = row(rows, from);
            rows.remove(&from.at.slot);
            assert!(rows.insert(to.slot, moved).is_none(), "into a free slot");
        }
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => {
            let (item, name, held) = row(rows, from);
            assert!(count.get() < held, "something is left");
            assert!(
                rows.values().all(|row| row.0 != into),
                "an id of no other stack"
            );
            set(rows, from.at.slot, (item, name.clone(), held - count.get()));
            assert!(
                rows.insert(to.slot, (into, name, count.get())).is_none(),
                "into a free slot"
            );
        }
        ItemOp::Merge { from, into, count } => {
            let (item, name, held) = row(rows, from);
            let (kept, kind, there) = row(rows, into);
            assert_eq!(name, kind, "of one type");
            set(rows, into.at.slot, (kept, kind, there + count.get()));
            set(rows, from.at.slot, (item, name, held - count.get()));
        }
        ItemOp::Swap { a, b } => {
            let first = row(rows, a);
            let second = row(rows, b);
            rows.insert(b.at.slot, first);
            rows.insert(a.at.slot, second);
        }
        ItemOp::Create { .. }
        | ItemOp::Destroy { .. }
        | ItemOp::Add { .. }
        | ItemOp::Wear { .. }
        | ItemOp::SetData { .. }
        | ItemOp::Turn { .. }
        | ItemOp::Mend { .. } => {
            panic!("no slot action makes or destroys items: {op:?}")
        }
    }
}

/// An action of kind `kind` on `from`, mostly as an up to date client would ask it.
fn action(
    inventory: &Inventory,
    (kind, from, to, n, stale, slots): (u8, u16, u16, u16, bool, Vec<u16>),
) -> Option<SlotAction> {
    let stack = inventory.get(from)?;
    let mut from = seen(inventory, from);
    if stale {
        from.revision = from.revision.wrapping_sub(1);
    }
    Some(match kind {
        0 => SlotAction::Move {
            from,
            to: here(to),
            count: count(n.min(stack.quantity.get() + 1)),
        },
        1 => SlotAction::Split {
            from,
            over: over(&slots),
        },
        2 => SlotAction::Merge { into: from },
        3 => SlotAction::Swap { from, to: here(to) },
        4 => SlotAction::QuickMove { from },
        _ => SlotAction::Sort {
            container: Container::Player,
        },
    })
}

proptest! {
    #[test]
    fn whatever_is_asked_no_item_appears_nor_goes(
        asked in proptest::collection::vec(
            (
                0..6_u8,
                0..SLOTS + 1,
                0..SLOTS + 1,
                1..120_u16,
                proptest::bool::weighted(0.1),
                proptest::collection::vec(0..SLOTS + 1, 0..5),
            ),
            1..60,
        ),
    ) {
        let mut mine = inventory(&[
            (0, BLOCK, 99), (1, BLOCK, 7), (2, OTHER, 40), (3, PICK, 1), (4, PICK, 1),
        ]);
        let totals = |inventory: &Inventory| {
            let mut totals = BTreeMap::new();
            for (_, stack) in inventory.iter() {
                *totals.entry(stack.name.clone()).or_insert(0_u32) +=
                    u32::from(stack.quantity.get());
            }
            totals
        };
        let before = totals(&mine);
        let mut rows: BTreeMap<u16, (ItemId, String, u16)> = mine
            .iter()
            .map(|(slot, s)| (slot, (s.item, s.name.clone(), s.quantity.get())))
            .collect();
        for asked in asked {
            let Some(action) = action(&mine, asked) else {
                continue;
            };
            let old = mine.clone();
            match act(&mut mine, &action) {
                Ok(ops) => {
                    for op in &ops {
                        replay(&mut rows, op);
                    }
                }
                Err(_) => prop_assert_eq!(&mine, &old),
            }
            prop_assert_eq!(totals(&mine), before.clone());
            let ids: BTreeSet<ItemId> = mine.iter().map(|(_, s)| s.item).collect();
            prop_assert_eq!(ids.len(), mine.iter().count(), "ids unique");
            for (slot, stack) in mine.iter() {
                let kind = ITEMS.id_of(&stack.name).unwrap();
                prop_assert!(slot < SLOTS);
                prop_assert!(stack.quantity.get() <= ITEMS.get(kind).unwrap().max_stack);
            }
            let now: BTreeMap<u16, (ItemId, String, u16)> = mine
                .iter()
                .map(|(slot, s)| (slot, (s.item, s.name.clone(), s.quantity.get())))
                .collect();
            prop_assert_eq!(&now, &rows);
        }
    }
}

/// An open container of six slots, on a screen with it above the player's held slots and storage.
const WITH_CONTAINER: [(SlotHolder, u16); 3] = [
    (SlotHolder::Block, 6),
    (SlotHolder::Player, 3),
    (SlotHolder::Player, 6),
];
const SHOWN: u16 = 4;

fn cell() -> ItemOwner {
    ItemOwner::Block(RealmId::MAIN, game_voxel::BlockPos::new(1, 2, 3))
}

/// [`inventory`], with ids of its own.
fn stored(stacks: &[(u16, &str, u16)]) -> Inventory {
    let mut held = inventory(stacks);
    for stack in held.stacks.values_mut() {
        stack.item = ItemId::new(stack.item.get() + 100).unwrap();
    }
    held
}

fn there(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Screen { session: SHOWN },
        slot,
    }
}

fn seen_there(inventory: &Inventory, slot: u16) -> Seen {
    Seen {
        at: there(slot),
        ..seen(inventory, slot)
    }
}

/// Plans `action` with the container open and applies it to both.
fn act_both(
    mine: &mut Inventory,
    theirs: &mut Inventory,
    action: &SlotAction,
) -> Result<Vec<ItemOp>, Rejected> {
    act_with((mine, theirs), (cell(), None), action)
}

/// The same with what is open being `open`'s, whose slots hold so many each where that is said.
fn act_with(
    (mine, theirs): (&mut Inventory, &mut Inventory),
    (open, per_slot): (ItemOwner, Option<u16>),
    action: &SlotAction,
) -> Result<Vec<ItemOp>, Rejected> {
    let takes = Takes::default();
    let rules = Rules {
        items: &ITEMS,
        slots: SLOTS,
        groups: &WITH_CONTAINER,
        shown: &[],
        worn: None,
        grid: None,
        recipes: None,
        catalogue: false,
        drawn: Drawn::ALL,
        owner: owner(),
        other: Some(Other {
            takes: &takes,
            session: SHOWN,
            inventory: theirs,
            owner: open,
            slots: 6,
            per_slot,
        }),
        ground: None,
    };
    let used = mine.iter().chain(theirs.iter()).map(|(_, s)| s.item.get());
    let mut next = 1000 + used.max().unwrap_or(0);
    let planned = plan(mine, &rules, action, || {
        next += 1;
        ItemId::new(next)
    })?;
    let Planned::Ops(ops) = planned else {
        return Ok(Vec::new());
    };
    let mut sides = Sides {
        own: (owner(), mine),
        other: Some((open, theirs)),
        ground: None,
    };
    for op in &ops {
        apply_across(&mut sides, op);
    }
    Ok(ops)
}

#[test]
fn a_stack_goes_into_a_container_and_back() {
    let mut mine = inventory(&[(0, BLOCK, 50), (1, OTHER, 3)]);
    let mut theirs = stored(&[(2, BLOCK, 90)]);
    let action = SlotAction::QuickMove {
        from: seen(&mine, 0),
    };
    act_both(&mut mine, &mut theirs, &action).unwrap();
    assert_eq!(held(&mine), [(1, OTHER, 3)]);
    assert_eq!(held(&theirs), [(0, BLOCK, 41), (2, BLOCK, 99)]);

    let action = SlotAction::Swap {
        from: seen_there(&theirs, 0),
        to: here(1),
    };
    act_both(&mut mine, &mut theirs, &action).unwrap();
    assert_eq!(held(&mine), [(1, BLOCK, 41)]);
    assert_eq!(held(&theirs), [(0, OTHER, 3), (2, BLOCK, 99)]);

    let action = SlotAction::QuickMove {
        from: seen_there(&theirs, 2),
    };
    act_both(&mut mine, &mut theirs, &action).unwrap();
    assert_eq!(held(&mine), [(0, BLOCK, 41), (1, BLOCK, 99)]);
    assert_eq!(held(&theirs), [(0, OTHER, 3)]);
}

#[test]
fn a_slot_a_container_does_not_count_and_another_session_are_refused() {
    let mut mine = inventory(&[(0, BLOCK, 50)]);
    let mut theirs = stored(&[(7, BLOCK, 5)]);
    let past = SlotAction::Move {
        from: seen(&mine, 0),
        to: there(6),
        count: count(50),
    };
    let hidden = SlotAction::QuickMove {
        from: seen_there(&theirs, 7),
    };
    let elsewhere = SlotAction::Move {
        from: seen(&mine, 0),
        to: SlotRef {
            container: Container::Screen { session: SHOWN + 1 },
            slot: 0,
        },
        count: count(50),
    };
    for action in [past, hidden, elsewhere] {
        assert_eq!(
            act_both(&mut mine, &mut theirs, &action),
            Err(Rejected::Invalid),
            "{action:?}"
        );
    }
}

/// How many of each type the two hold together.
fn together(mine: &Inventory, theirs: &Inventory) -> BTreeMap<String, u32> {
    let mut all = BTreeMap::new();
    for (_, stack) in mine.iter().chain(theirs.iter()) {
        *all.entry(stack.name.clone()).or_default() += u32::from(stack.quantity.get());
    }
    all
}

proptest! {
    /// Whatever is asked of the two, nothing appears, nothing goes and no slot is overfilled.
    #[test]
    fn actions_across_two_holders_keep_every_item(
        asked in proptest::collection::vec((0..6_u8, 0..9_u16, 0..9_u16, 1..99_u16, any::<bool>()), 1..40),
        // A container, or what is inside the stack in the slot 6, whose slots hold fewer or more.
        per_slot in proptest::option::of(prop_oneof![Just(40_u16), Just(300)]),
    ) {
        let mut mine = inventory(&[(0, BLOCK, 50), (1, OTHER, 70), (5, BLOCK, 99), (6, PICK, 1)]);
        let mut theirs = stored(&[(0, BLOCK, 20), (3, OTHER, 40), (4, PICK, 1)]);
        let holder = mine.get(6).unwrap().item;
        let open = per_slot.map_or(cell(), |_| ItemOwner::Item(holder));
        let before = together(&mine, &theirs);
        for (kind, a, b, n, from_theirs) in asked {
            let (source, make): (&Inventory, fn(u16) -> SlotRef) = if from_theirs {
                (&theirs, there)
            } else {
                (&mine, here)
            };
            let Some(stack) = source.get(a) else {
                continue;
            };
            let from = Seen {
                at: make(a),
                item: stack.item,
                count: stack.quantity,
                revision: source.revision(),
            };
            let to = if b % 2 == 0 { there(b % 6) } else { here(b) };
            let action = match kind {
                0 => SlotAction::Move { from, to, count: count(n.min(from.count.get())) },
                1 => SlotAction::Swap { from, to },
                2 => SlotAction::QuickMove { from },
                3 => SlotAction::Merge { into: from },
                4 => SlotAction::Split {
                    from,
                    over: BoundedList::new(vec![to, here((b + 1) % 9)]).unwrap(),
                },
                _ => SlotAction::Sort { container: make(0).container },
            };
            let _ = act_with((&mut mine, &mut theirs), (open, per_slot), &action);
            prop_assert_eq!(together(&mine, &theirs), before.clone());
            prop_assert!(per_slot.is_none() || mine.iter().any(|(_, stack)| stack.item == holder));
            let sides = [(&mine, None), (&theirs, per_slot)];
            for (side, per_slot) in sides {
                for (_, stack) in side.iter() {
                    let kind = ITEMS.id_of(&stack.name).unwrap();
                    let usual = ITEMS.get(kind).unwrap().max_stack;
                    let most = per_slot.filter(|_| usual > 1).unwrap_or(usual);
                    prop_assert!(stack.quantity.get() <= most);
                }
            }
        }
    }
}
