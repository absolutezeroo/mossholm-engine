//! What a grid makes and how it is filled: what each one comes to, what is refused, and that nothing is
//! taken when what is made has nowhere to go.

use std::sync::LazyLock;

use game_content::items::{Durability, ItemRegistry};
use game_content::recipes::{RecipeKind, RecipeShape, RecipeTable};
use game_content::screens::SlotHolder;
use game_content::test_support::shipped;
use game_persistence::StoredStack;
use game_protocol::{Container, PlayerId, SlotAction};

use super::super::{Planned, Rules, plan};
use super::*;

const BLOCK: &str = "mossholm_survival:amethyst_block";
const LAMP: &str = "mossholm_survival:amber_lamp";
const PICK: &str = "mossholm_survival:wooden_pickaxe";
const BOTTLE: &str = "mossholm_survival:glass_bottle";
const KEEN: &str = "mossholm_survival:keen";
const SLOTS: u16 = 4;
const GROUPS: [(SlotHolder, u16); 2] = [(SlotHolder::Player, SLOTS), (SlotHolder::Grid, 4)];
const G: u16 = FIRST_GRID_SLOT;

/// A lamp of a block above a block.
const SHAPED: u16 = 0;
/// Two lamps of a block, one use of a pick, and a bottle left for the lamp taken.
const WORKED: u16 = 1;
/// A pick of a pick and a block, that keeps what the first was.
const RENEWED: u16 = 2;
/// Made in a place that is not this one.
const ELSEWHERE: u16 = 3;
/// A pick mended with a lamp, that gives back the half of its uses.
const MENDED: u16 = 4;

static ITEMS: LazyLock<ItemRegistry> =
    LazyLock::new(|| game_content::test_support::shipped().items);

fn id(name: &str) -> ItemTypeId {
    ITEMS.id_of(name).unwrap()
}

static RECIPES: LazyLock<RecipeTable> = LazyLock::new(|| {
    let one = |name| Ingredient {
        items: vec![id(name)],
        count: 1,
        wears: 0,
        leaves: None,
        keeps_data: false,
        mends: 0,
        improves: None,
    };
    let recipe = |name: &str, ingredients, gives| Recipe {
        name: name.to_owned(),
        at: vec![1],
        ingredients,
        shape: None,
        gives: vec![gives],
        group: None,
        takes_ms: None,
        chances: Vec::new(),
    };
    let kind = |name: &str| RecipeKind {
        name: name.to_owned(),
        icon: None,
    };
    let shaped = Recipe {
        shape: Some(RecipeShape {
            columns: 1,
            places: vec![1, 1],
            mirrored: true,
        }),
        ..recipe("t:a", vec![one(BLOCK)], (id(LAMP), 1))
    };
    let worked = vec![
        Ingredient {
            leaves: Some(id(BOTTLE)),
            ..one(LAMP)
        },
        Ingredient {
            wears: 1,
            ..one(PICK)
        },
    ];
    let renewed = vec![
        Ingredient {
            keeps_data: true,
            ..one(PICK)
        },
        one(BLOCK),
    ];
    let mended = vec![
        Ingredient {
            keeps_data: true,
            mends: 50,
            ..one(PICK)
        },
        one(LAMP),
    ];
    let recipes = vec![
        shaped,
        recipe("t:b", worked, (id(BLOCK), 2)),
        recipe("t:c", renewed, (id(PICK), 1)),
        Recipe {
            at: vec![0],
            ..recipe("t:d", vec![one(BLOCK)], (id(LAMP), 1))
        },
        recipe("t:e", mended, (id(PICK), 1)),
    ];
    RecipeTable::new(vec![kind("t:away"), kind("t:here")], recipes, &ITEMS).unwrap()
});

fn stored(slot: u16, name: &str, quantity: u16, wear: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear,
        data: None,
        inside: Vec::new(),
    }
}

fn inventory(stacks: &[(u16, &str, u16)]) -> Inventory {
    let stacks = stacks.iter();
    Inventory::from_stored(
        stacks
            .map(|&(slot, name, quantity)| stored(slot, name, quantity, 0))
            .collect(),
    )
}

fn held(inventory: &Inventory) -> Vec<(u16, &str, u16)> {
    let stacks = inventory.iter();
    stacks
        .map(|(slot, stack)| (slot, stack.name.as_str(), stack.quantity.get()))
        .collect()
}

fn held_as(inventory: &Inventory) -> Vec<(u16, String, u16)> {
    let held = held(inventory).into_iter();
    held.map(|(slot, name, count)| (slot, name.to_owned(), count))
        .collect()
}

fn max_stack(name: &str) -> u16 {
    ITEMS.get(id(name)).unwrap().max_stack
}

fn uses(name: &str) -> u16 {
    ITEMS.get(id(name)).unwrap().uses().unwrap()
}

/// Plans `action` with a grid of two by two open, then applies it.
fn act(inventory: &mut Inventory, action: &SlotAction) -> Result<Vec<ItemOp>, Rejected> {
    let grid = OpenGrid {
        columns: 2,
        count: 4,
        kinds: vec![1],
    };
    act_in(inventory, action, Some(&grid))
}

fn act_in(
    inventory: &mut Inventory,
    action: &SlotAction,
    grid: Option<&OpenGrid>,
) -> Result<Vec<ItemOp>, Rejected> {
    act_and_tell(inventory, action, grid).map(|(ops, _)| ops)
}

fn act_and_tell(
    inventory: &mut Inventory,
    action: &SlotAction,
    grid: Option<&OpenGrid>,
) -> Result<(Vec<ItemOp>, Option<Made>), Rejected> {
    act_with(inventory, action, grid, (&ITEMS, &RECIPES))
}

fn act_with(
    inventory: &mut Inventory,
    action: &SlotAction,
    grid: Option<&OpenGrid>,
    (items, recipes): (&ItemRegistry, &RecipeTable),
) -> Result<(Vec<ItemOp>, Option<Made>), Rejected> {
    let rules = Rules {
        items,
        slots: SLOTS,
        groups: &GROUPS,
        shown: &[],
        worn: None,
        grid,
        recipes: Some(recipes),
        catalogue: false,
        drawn: Drawn::ALL,
        owner: ItemOwner::Player(PlayerId::new(1).unwrap()),
        other: None,
        ground: None,
    };
    let mut next = 100_000;
    let planned = plan(inventory, &rules, action, || {
        next += 1;
        ItemId::new(next)
    })?;
    let (ops, made) = match planned {
        Planned::Ops(ops) => (ops, None),
        Planned::Made(ops, made) => (ops, Some(made)),
        Planned::Select(_) => panic!("{planned:?}"),
    };
    for op in &ops {
        apply(inventory, op);
    }
    Ok((ops, made))
}

/// How often `action` made its recipe, and why not more.
fn made(inventory: &mut Inventory, action: &SlotAction) -> (u16, Option<RecipeStop>) {
    let grid = OpenGrid {
        columns: 2,
        count: 4,
        kinds: vec![1],
    };
    let (_, made) = act_and_tell(inventory, action, Some(&grid)).unwrap();
    let made = made.unwrap();
    (made.times, made.stop)
}

fn craft(recipe: u16, times: u16) -> SlotAction {
    let to = None;
    SlotAction::Craft { recipe, times, to }
}

fn into(recipe: u16, slot: u16) -> SlotAction {
    let container = Container::Player;
    SlotAction::Craft {
        recipe,
        times: 1,
        to: Some(SlotRef { container, slot }),
    }
}

#[test]
fn what_lies_in_the_grid_is_made_as_often_as_asked_and_as_it_allows() {
    let mut mine = inventory(&[(G, BLOCK, 5), (G + 2, BLOCK, 3)]);
    act(&mut mine, &craft(SHAPED, 1)).unwrap();
    assert_eq!(
        held(&mine),
        [(0, LAMP, 1), (G, BLOCK, 4), (G + 2, BLOCK, 2)]
    );
    act(&mut mine, &craft(SHAPED, u16::MAX)).unwrap();
    assert_eq!(held(&mine), [(0, LAMP, 3), (G, BLOCK, 2)]);
    // Nothing of it lies there any more.
    assert_eq!(act(&mut mine, &craft(SHAPED, 1)), Err(Rejected::Stale));
    assert_eq!(held(&mine), [(0, LAMP, 3), (G, BLOCK, 2)]);
}

/// Eight asked with room for three: three are told, and that room is what lacks.
#[test]
fn how_many_are_made_is_told_with_what_stopped_them() {
    let (full, lamps) = (max_stack(BLOCK), max_stack(LAMP));
    let grid = [(G, BLOCK, 9), (G + 2, BLOCK, 9)];
    let of = |left| {
        let held = [(0, BLOCK, full), (1, BLOCK, full), (2, BLOCK, full)];
        let lamps = [(3, LAMP, lamps - left)];
        inventory(&[&held[..], &lamps, &grid].concat())
    };
    let mut mine = of(3);
    assert_eq!(
        made(&mut mine, &craft(SHAPED, 8)),
        (3, Some(RecipeStop::NoRoom))
    );
    // Nothing is taken for the five that are not.
    assert_eq!(mine.get(G).unwrap().quantity.get(), 6);
    assert_eq!(made(&mut of(8), &craft(SHAPED, 8)), (8, None));
    let mut mine = inventory(&grid);
    assert_eq!(
        made(&mut mine, &craft(SHAPED, 10)),
        (9, Some(RecipeStop::Lacking))
    );
    // One that hands on what it is made of is made once, and that is all there is to say.
    let mut mine = inventory(&[(G, PICK, 1), (G + 1, BLOCK, 5)]);
    assert_eq!(made(&mut mine, &craft(RENEWED, 5)), (1, None));
}

#[test]
fn what_is_made_goes_to_the_slot_asked_when_it_has_room_there() {
    let grid = [(G, BLOCK, 3), (G + 2, BLOCK, 3)];
    let mut mine = inventory(&[(1, LAMP, 1), (2, BLOCK, 1), grid[0], grid[1]]);
    act(&mut mine, &into(SHAPED, 3)).unwrap();
    act(&mut mine, &into(SHAPED, 1)).unwrap();
    let after = [
        (1, LAMP, 2),
        (2, BLOCK, 1),
        (3, LAMP, 1),
        (G, BLOCK, 1),
        (G + 2, BLOCK, 1),
    ];
    assert_eq!(held(&mine), after);
    for (slot, why) in [
        (2, Rejected::NoRoom),
        (SLOTS, Rejected::Invalid),
        (G + 1, Rejected::Invalid),
        (G + 4, Rejected::Invalid),
    ] {
        assert_eq!(act(&mut mine, &into(SHAPED, slot)), Err(why), "{slot}");
    }
    assert_eq!(held(&mine), after);
}

#[test]
fn as_many_are_made_as_there_is_room_for_and_none_takes_nothing() {
    let full = max_stack(BLOCK);
    let lamps = max_stack(LAMP);
    let mut mine = inventory(&[
        (0, BLOCK, full),
        (1, BLOCK, full),
        (2, BLOCK, full),
        (3, LAMP, lamps - 2),
        (G, BLOCK, 9),
        (G + 2, BLOCK, 9),
    ]);
    act(&mut mine, &craft(SHAPED, u16::MAX)).unwrap();
    let after = [(3, LAMP, lamps), (G, BLOCK, 7), (G + 2, BLOCK, 7)];
    assert_eq!(held(&mine)[3..], after);
    assert_eq!(act(&mut mine, &craft(SHAPED, 1)), Err(Rejected::NoRoom));
    assert_eq!(held(&mine)[3..], after);
}

#[test]
fn a_tool_wears_and_what_is_left_takes_the_place_of_what_was_taken() {
    let mut mine = inventory(&[(G, LAMP, 3), (G + 1, PICK, 1)]);
    let ops = act(&mut mine, &craft(WORKED, 2)).unwrap();
    assert!(
        ops.iter()
            .any(|op| matches!(op, ItemOp::Wear { wear: 0, by, .. } if by.get() == 2)),
        "{ops:?}"
    );
    assert_eq!(mine.get(G + 1).unwrap().wear, 2);
    // The place is not empty yet: the bottles go to the inventory, before what is made.
    assert_eq!(
        held(&mine),
        [
            (0, BOTTLE, 2),
            (1, BLOCK, 4),
            (G, LAMP, 1),
            (G + 1, PICK, 1)
        ]
    );
    act(&mut mine, &craft(WORKED, 1)).unwrap();
    assert_eq!(mine.get(G).unwrap().name, BOTTLE);
}

#[test]
fn a_tool_that_something_mends_stays_worn_out_after_its_last_use() {
    let wear = uses(PICK) - 1;
    let mut mine =
        Inventory::from_stored(vec![stored(G, LAMP, 5, 0), stored(G + 1, PICK, 1, wear)]);
    act(&mut mine, &craft(WORKED, u16::MAX)).unwrap();
    assert_eq!(
        held(&mine),
        [
            (0, BOTTLE, 1),
            (1, BLOCK, 2),
            (G, LAMP, 4),
            (G + 1, PICK, 1)
        ]
    );
    assert_eq!(mine.get(G + 1).unwrap().wear, uses(PICK));
}

/// One that nothing mends is gone with its last use.
#[test]
fn the_last_use_of_what_nothing_mends_takes_it() {
    let from = Stack {
        item: ItemId::new(1).unwrap(),
        at: ItemSlot {
            owner: ItemOwner::Player(PlayerId::new(1).unwrap()),
            slot: 0,
        },
        quantity: NonZeroU16::MIN,
    };
    let plain = Durability::of(5);
    let by = NonZeroU16::new(2).unwrap();
    assert_eq!(
        used(from, (2, &plain), by),
        Some(ItemOp::Wear { from, wear: 2, by })
    );
    let gone = ItemOp::Destroy {
        from,
        count: from.quantity,
    };
    assert_eq!(used(from, (3, &plain), by), Some(gone));
    assert_eq!(used(from, (5, &plain), by), None);
}

/// Tools stacked before their type had uses: neither worn nor destroyed together.
#[test]
fn several_tools_in_one_place_are_not_worn() {
    let mut mine = inventory(&[(G, LAMP, 2), (G + 1, PICK, 2)]);
    let before = held_as(&mine);
    assert_eq!(act(&mut mine, &craft(WORKED, 1)), Err(Rejected::Invalid));
    assert_eq!(held_as(&mine), before);
}

#[test]
fn what_keeps_what_it_was_made_of_is_made_once() {
    let mut worn = stored(G, PICK, 1, 7);
    worn.data = Some(Box::from(&b"kept"[..]));
    let mut mine = Inventory::from_stored(vec![worn, stored(G + 1, BLOCK, 5, 0)]);
    act(&mut mine, &craft(RENEWED, u16::MAX)).unwrap();
    let made = mine.get(0).unwrap();
    assert_eq!((made.name.as_str(), made.wear), (PICK, 7));
    assert_eq!(made.data.as_ref().unwrap().bytes(), b"kept");
    assert_eq!(held(&mine), [(0, PICK, 1), (G + 1, BLOCK, 4)]);
}

/// The client shows the same: `ItemType::made_with` is the rule of both.
#[test]
fn what_is_made_of_a_worn_out_thing_has_a_use_left() {
    let worn = stored(G, PICK, 1, uses(PICK));
    let mut mine = Inventory::from_stored(vec![worn, stored(G + 1, BLOCK, 1, 0)]);
    act(&mut mine, &craft(RENEWED, 1)).unwrap();
    assert_eq!(mine.get(0).unwrap().wear, uses(PICK) - 1);
}

#[test]
fn a_worn_thing_is_mended_and_keeps_what_it_carries() {
    let uses = ITEMS.get(id(PICK)).unwrap().uses().unwrap();
    let mended = |wear| {
        let mut worn = stored(G, PICK, 1, wear);
        worn.data = Some(Box::from(&b"kept"[..]));
        let mut mine = Inventory::from_stored(vec![worn, stored(G + 1, LAMP, 5, 0)]);
        act(&mut mine, &craft(MENDED, u16::MAX))?;
        let made = mine.get(0).unwrap();
        assert_eq!(made.data.as_ref().unwrap().bytes(), b"kept");
        // One at a time, whatever is asked.
        assert_eq!(held(&mine), [(0, PICK, 1), (G + 1, LAMP, 4)]);
        Ok(made.wear)
    };
    assert_eq!(mended(uses), Ok(uses - uses.div_ceil(2)), "worn out");
    assert_eq!(mended(1), Ok(0));
    assert_eq!(mended(0), Err(Rejected::Stale), "nothing to mend");
}

/// The items of which the pick may be `keen` up to 2 and never with `blunt`, and the recipe that makes one keener with a
/// lamp.
fn improving() -> (ItemRegistry, RecipeTable) {
    let files = [
        (
            "blunt.ron",
            r#"(on: ["mossholm_survival:wooden_pickaxe"], excludes: ["mossholm_survival:keen"])"#,
        ),
        (
            "keen.ron",
            r#"(on: ["mossholm_survival:wooden_pickaxe"], levels: 2)"#,
        ),
    ];
    let loaded = game_content::test_support::improving(shipped(), &files);
    let items = loaded.items;
    let number = items.improvements().number(KEEN).unwrap();
    let one = |name| Ingredient {
        items: vec![id(name)],
        count: 1,
        wears: 0,
        leaves: None,
        keeps_data: false,
        mends: 0,
        improves: None,
    };
    let keener = Ingredient {
        keeps_data: true,
        improves: Some((number, None)),
        ..one(PICK)
    };
    let recipe = Recipe {
        name: "t:keener".to_owned(),
        at: vec![1],
        ingredients: vec![keener, one(LAMP)],
        shape: None,
        gives: vec![(id(PICK), 1)],
        group: None,
        takes_ms: None,
        chances: Vec::new(),
    };
    let kinds = ["t:away", "t:here"].map(|name| RecipeKind {
        name: name.to_owned(),
        icon: None,
    });
    let recipes = RecipeTable::new(kinds.to_vec(), vec![recipe], &items).unwrap();
    (items, recipes)
}

/// A worn pick that carries `all`, over what a mod keeps on it.
fn carrying(slot: u16, all: &[(&str, u8)], items: &ItemRegistry) -> StoredStack {
    let mut data = StackData::with(None, "m", Some(&b"kept"[..]));
    for &(name, level) in all {
        let number = items.improvements().number(name).unwrap();
        let on = (items.improvements(), id(PICK));
        (data, _) = improved(data.as_ref(), on, (number, Some(level))).unwrap();
    }
    StoredStack {
        data: data.map(|data| data.bytes().into()),
        ..stored(slot, PICK, 1, 3)
    }
}

fn keenness(inventory: &Inventory, slot: u16) -> Option<u8> {
    let stack = inventory.get(slot)?;
    let data = stack.data.as_ref();
    assert_eq!(data?.compartment("m"), Some(&b"kept"[..]));
    let all = crate::inventory::kept(data);
    all.into_iter()
        .find_map(|(name, level)| (name == KEEN).then_some(level))
}

/// What is made has what the thing it is made of carried, its wear, and one level more; past the last level, or beside what
/// excludes it, nothing is made nor taken.
#[test]
fn a_recipe_improves_what_it_hands_on() {
    let (items, recipes) = improving();
    let grid = OpenGrid {
        columns: 2,
        count: 4,
        kinds: vec![1],
    };
    let (keen, blunt) = ((KEEN, 1), ("mossholm_survival:blunt", 1));
    for (carried, comes_to) in [
        (&[][..], Some(1)),
        (&[keen], Some(2)),
        (&[(KEEN, 2)], None),
        (&[blunt], None),
    ] {
        let stacks = vec![carrying(G, carried, &items), stored(G + 1, LAMP, 1, 0)];
        let mut mine = Inventory::from_stored(stacks);
        let before = held_as(&mine);
        let done = act_with(&mut mine, &craft(0, 1), Some(&grid), (&items, &recipes));
        match comes_to {
            Some(level) => {
                done.unwrap();
                assert_eq!(keenness(&mine, 0), Some(level), "{carried:?}");
                assert_eq!(mine.get(0).unwrap().wear, 3);
                assert_eq!(held(&mine), [(0, PICK, 1)]);
            }
            None => {
                assert!(matches!(done, Err(Rejected::Refused)), "{carried:?}");
                assert_eq!(held_as(&mine), before);
            }
        }
    }
}

/// Made by a block or a script, from wherever it lies: the one that may be improved is taken, not the first.
#[test]
fn what_is_made_anywhere_improves_one_that_may_be() {
    let (items, recipes) = improving();
    let recipe = recipes.named("t:keener").unwrap();
    let anywhere = Anywhere {
        items: &items,
        owner: ItemOwner::Player(PlayerId::new(1).unwrap()),
        from: u16::MAX,
        merge_below: SLOTS,
        free_below: SLOTS,
        takes: &|_, _| true,
    };
    let mut next = 100_000;
    let mut new_id = || {
        next += 1;
        ItemId::new(next)
    };
    let stacks = vec![
        carrying(0, &[(KEEN, 2)], &items),
        carrying(1, &[(KEEN, 1)], &items),
        stored(2, LAMP, 2, 0),
    ];
    let mine = Inventory::from_stored(stacks);
    let (_, mine) = anywhere
        .make(&mine, (recipe, 1), Drawn::ALL, &mut new_id)
        .unwrap();
    let mut all: Vec<_> = (0..SLOTS)
        .filter_map(|slot| {
            let stack = mine.get(slot)?;
            (stack.name == PICK).then(|| keenness(&mine, slot))
        })
        .collect();
    all.sort();
    assert_eq!(all, [Some(2), Some(2)]);
    // None is left that may be.
    let again = anywhere.make(&mine, (recipe, 1), Drawn::ALL, &mut new_id);
    assert!(again.is_err());
}

#[test]
fn a_craft_that_cannot_be_is_refused_and_takes_nothing() {
    let stacks = [(0, BLOCK, 1), (G, BLOCK, 2)];
    let mut mine = inventory(&stacks);
    for (action, why) in [
        (craft(ELSEWHERE, 1), Rejected::Invalid),
        (craft(99, 1), Rejected::Invalid),
        (craft(SHAPED, 0), Rejected::Invalid),
        (craft(SHAPED, 1), Rejected::Stale),
        (craft(WORKED, 1), Rejected::Stale),
    ] {
        assert_eq!(act(&mut mine, &action), Err(why), "{action:?}");
    }
    assert_eq!(
        act_in(&mut mine, &craft(SHAPED, 1), None),
        Err(Rejected::Invalid)
    );
    assert_eq!(held(&mine), stacks);

    // One of a type the content lost is destroyed by nothing.
    let lost = [(G, "gone:block", 1), (G + 2, BLOCK, 1)];
    let mut mine = inventory(&lost);
    assert_eq!(act(&mut mine, &craft(SHAPED, 1)), Err(Rejected::Invalid));
    assert_eq!(held(&mine), lost);
}

fn lay(recipe: u16, times: u16) -> SlotAction {
    SlotAction::FillGrid { recipe, times }
}

#[test]
fn a_grid_is_filled_with_what_the_recipe_takes_for_as_many_times_as_can_be() {
    let mut mine = inventory(&[(0, BLOCK, 7), (1, BLOCK, 2)]);
    act(&mut mine, &lay(SHAPED, 1)).unwrap();
    // The smallest stack first.
    assert_eq!(
        held(&mine),
        [(0, BLOCK, 7), (G, BLOCK, 1), (G + 2, BLOCK, 1)]
    );
    // What lay there counts too: nine blocks make four.
    act(&mut mine, &lay(SHAPED, u16::MAX)).unwrap();
    assert_eq!(
        held(&mine),
        [(0, BLOCK, 1), (G, BLOCK, 4), (G + 2, BLOCK, 4)]
    );
    act(&mut mine, &craft(SHAPED, 4)).unwrap();
    assert_eq!(held(&mine), [(0, BLOCK, 1), (1, LAMP, 4)]);
}

#[test]
fn a_tool_is_laid_once_whatever_the_times() {
    let mut mine = inventory(&[(0, PICK, 1), (1, LAMP, 6)]);
    act(&mut mine, &lay(WORKED, 5)).unwrap();
    assert_eq!(held(&mine), [(1, LAMP, 1), (G, LAMP, 5), (G + 1, PICK, 1)]);
}

#[test]
fn a_grid_that_cannot_be_filled_stays_as_it_is() {
    let stacks = [(0, LAMP, 3), (G + 3, BLOCK, 1)];
    let mut mine = inventory(&stacks);
    for (action, why) in [
        (lay(SHAPED, 1), Rejected::Lacking),
        (lay(WORKED, 1), Rejected::Lacking),
        (lay(SHAPED, 0), Rejected::Invalid),
        (lay(ELSEWHERE, 1), Rejected::Invalid),
        (lay(99, 1), Rejected::Invalid),
    ] {
        assert_eq!(act(&mut mine, &action), Err(why), "{action:?}");
    }
    assert_eq!(held(&mine), stacks);

    // What lies there has no room in the inventory.
    let full = max_stack(BLOCK);
    let stacks = [
        (0, BLOCK, full),
        (1, BLOCK, full),
        (2, BLOCK, full),
        (3, BLOCK, full),
        (G, LAMP, 1),
    ];
    let mut mine = inventory(&stacks);
    assert_eq!(act(&mut mine, &lay(SHAPED, 1)), Err(Rejected::NoRoom));
    assert_eq!(held(&mine), stacks);
}

#[test]
fn a_stack_is_laid_and_sent_back_and_the_grid_is_no_place_to_send_to() {
    let mut mine = inventory(&[(0, BLOCK, 5), (1, BLOCK, 2)]);
    let seen = |inventory: &Inventory, slot| {
        let stack = inventory.get(slot).unwrap();
        game_protocol::Seen {
            at: SlotRef {
                container: Container::Player,
                slot,
            },
            item: stack.item,
            count: stack.quantity,
            revision: inventory.revision(),
        }
    };
    let to = |slot| SlotRef {
        container: Container::Player,
        slot,
    };
    let move_to = |from, slot| SlotAction::Move {
        from,
        to: to(slot),
        count: NonZeroU16::new(5).unwrap(),
    };
    let from = seen(&mine, 0);
    let beyond = move_to(from, G + 4);
    assert_eq!(act(&mut mine, &beyond), Err(Rejected::Invalid));
    act(&mut mine, &move_to(from, G + 3)).unwrap();
    assert_eq!(held(&mine), [(1, BLOCK, 2), (G + 3, BLOCK, 5)]);

    // The player has no other group to send it to than the grid.
    let from = seen(&mine, 1);
    let _ = act(&mut mine, &SlotAction::QuickMove { from });
    assert_eq!(held(&mine), [(1, BLOCK, 2), (G + 3, BLOCK, 5)]);
    let from = seen(&mine, G + 3);
    act(&mut mine, &SlotAction::QuickMove { from }).unwrap();
    assert_eq!(held(&mine), [(1, BLOCK, 7)]);
}
