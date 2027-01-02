//! The item system headless: what a give does to an inventory, what it records, and that no
//! item appears or goes without its operation.

use crate::realm::MainState as _;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use bevy::ecs::system::RunSystemOnce as _;
use bevy::prelude::*;
use game_content::blocks::{PackSource, load_packs};
use game_content::items::ItemRegistry;
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_persistence::{ItemOp, PlayerSession, StoredStack};
use game_protocol::{ItemId, PlayerId};
use game_sim::{Blocks, Items};
use proptest::prelude::*;

use super::broken::ItemsBroken;
use super::{
    Better, Changes, Inventory, InventoryLimits, ItemIds, ItemSystem, ItemsBettered, Refused,
    SelectedSlot, StackData,
};
use crate::edit::{
    AskingHand, BlockStock, FrameEdits, Gives, InUse, ToolStock, UseStock, WorkCost, Worked,
};
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

const PICK: &str = "mossholm_survival:wooden_pickaxe";
const AXE: &str = "mossholm_survival:wooden_axe";
const BLOCK: &str = "mossholm_survival:amethyst_block";
const OTHER: &str = "mossholm_survival:amber_lamp";

/// The shipped items, read once: every case of the proptest needs them.
static ITEMS: LazyLock<ItemRegistry> =
    LazyLock::new(|| game_content::test_support::shipped().items);

/// A player with an empty inventory of `slots` slots.
fn app(slots: u16) -> (App, Entity) {
    let mut app = App::new();
    app.insert_resource(Items(ITEMS.clone()))
        .insert_resource(ItemIds::default())
        .insert_resource(InventoryLimits {
            slots,
            ..InventoryLimits::default()
        })
        .init_resource::<ChunkSaves>();
    let session = SessionPlayer {
        player: PlayerId::new(1).unwrap(),
        session: PlayerSession::FIRST,
    };
    let player = app.world_mut().spawn((session, Inventory::default())).id();
    (app, player)
}

fn give(app: &mut App, player: Entity, name: &str, count: u32) -> Result<u32, Refused> {
    let kind = app.world().resource::<Items>().id_of(name).unwrap();
    app.world_mut()
        .run_system_once(move |mut system: ItemSystem<'_, '_>| system.give_now(player, kind, count))
        .unwrap()
}

/// `(slot, type, quantity)` in slot order.
fn held(app: &App, player: Entity) -> Vec<(u16, String, u16)> {
    app.world()
        .get::<Inventory>(player)
        .unwrap()
        .iter()
        .map(|(slot, stack)| (slot, stack.name.clone(), stack.quantity.get()))
        .collect()
}

fn recorded(app: &App) -> Vec<ItemOp> {
    app.world().resource::<ChunkSaves>().pending_item_ops()
}

#[test]
fn a_give_tops_the_stacks_up_then_fills_free_slots() {
    let (mut app, player) = app(3);
    assert_eq!(give(&mut app, player, BLOCK, 150), Ok(150));
    assert_eq!(give(&mut app, player, BLOCK, 10), Ok(10));
    assert_eq!(
        held(&app, player),
        [(0, BLOCK.to_owned(), 99), (1, BLOCK.to_owned(), 61)]
    );
    let ops = recorded(&app);
    assert!(
        matches!(
            ops.as_slice(),
            [ItemOp::Create { .. }, ItemOp::Create { .. }, ItemOp::Add { count, .. }]
                if count.get() == 10
        ),
        "{ops:?}"
    );

    // A tool takes a slot each: one fits, the rest of the command does not.
    assert_eq!(give(&mut app, player, PICK, 2), Ok(1));
    assert_eq!(give(&mut app, player, PICK, 1), Err(Refused::Full));
    assert_eq!(recorded(&app).len(), 4, "nothing recorded for nothing");
    // With every slot taken, only the stacks with room grow.
    assert_eq!(give(&mut app, player, BLOCK, 200), Ok(38));
    assert_eq!(
        held(&app, player),
        [
            (0, BLOCK.to_owned(), 99),
            (1, BLOCK.to_owned(), 99),
            (2, PICK.to_owned(), 1)
        ]
    );
}

/// A stack with data pays only for a placement counted from the hand.
#[test]
fn a_stack_with_data_pays_only_from_the_hand() {
    let (mut app, player) = app(9);
    app.insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .init_main::<FrameEdits>();
    give(&mut app, player, BLOCK, 2).unwrap();
    let mut inventory = app.world_mut().get_mut::<Inventory>(player).unwrap();
    inventory.stacks.get_mut(&0).unwrap().data = Some(StackData::new(vec![1]));
    assert_eq!(stock(&mut app, player), Vec::<u32>::new());
    place(&mut app, player, BLOCK, 0);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 2)]);
    let blocks = app.world().resource::<Blocks>();
    let block = blocks
        .default_state(blocks.type_of(BLOCK).unwrap())
        .unwrap();
    app.world_mut()
        .main_state_mut::<FrameEdits>()
        .unwrap()
        .placed_block(player, block, true);
    app.world_mut()
        .run_system_once(super::system::take_placed)
        .unwrap();
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 1)]);
}

/// An item that asks for two pays with the stack in the hand alone, both at once, and never counts as a stock of its
/// block.
#[test]
fn an_item_that_asks_for_two_pays_with_the_hand_alone() {
    let (mut app, player) = app(9);
    let blocks = game_content::test_support::shipped_registry();
    let items = ITEMS.iter().map(|(_, item)| {
        let mut item = item.clone();
        if item.name == BLOCK {
            item.placing.consumes = 2;
        }
        item
    });
    let items = ItemRegistry::new(items.collect(), &blocks).unwrap();
    app.insert_resource(Items(items))
        .insert_resource(Blocks(blocks))
        .init_main::<FrameEdits>();
    give(&mut app, player, BLOCK, 102).unwrap();
    let counted = |app: &mut App, slot: u16| {
        app.world_mut()
            .entity_mut(player)
            .insert(SelectedSlot(slot));
        assert_eq!(stock(app, player), Vec::<u32>::new());
        let asking = app.world().get::<AskingHand>(player).unwrap();
        asking.0.as_ref().map(|asks| (asks.left, asks.each))
    };
    assert_eq!(counted(&mut app, 0), Some((99, 2)));
    assert_eq!(counted(&mut app, 1), Some((3, 2)));
    assert_eq!(counted(&mut app, 2), None);
    let block = {
        let blocks = app.world().resource::<Blocks>();
        blocks
            .default_state(blocks.type_of(BLOCK).unwrap())
            .unwrap()
    };
    let mut pay_from = |slot: u16| {
        app.world_mut()
            .entity_mut(player)
            .insert(SelectedSlot(slot));
        let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
        frame.placed_block(player, block, true);
        app.world_mut()
            .run_system_once(super::system::take_placed)
            .unwrap();
        held(&app, player)
    };
    let named = |slot: u16, count: u16| (slot, BLOCK.to_owned(), count);
    assert_eq!(pay_from(1), [named(0, 99), named(1, 1)]);
    assert_eq!(pay_from(0), [named(0, 97), named(1, 1)]);
}

/// Counts the stock of `player`, then takes the item of one `block` it placed.
fn place(app: &mut App, player: Entity, name: &str, selected: u16) {
    let blocks = app.world().resource::<Blocks>();
    let block = blocks.default_state(blocks.type_of(name).unwrap()).unwrap();
    app.world_mut()
        .main_state_mut::<FrameEdits>()
        .unwrap()
        .placed_block(player, block, false);
    app.world_mut()
        .entity_mut(player)
        .insert(SelectedSlot(selected));
    app.world_mut()
        .run_system_once(super::system::take_placed)
        .unwrap();
}

fn stock(app: &mut App, player: Entity) -> Vec<u32> {
    app.world_mut()
        .run_system_once(super::system::count_stocks)
        .unwrap();
    let stock = app.world().get::<BlockStock>(player).unwrap();
    stock.0.values().copied().collect()
}

#[test]
fn a_placement_takes_from_the_selected_stack_else_the_first() {
    let (mut app, player) = app(9);
    app.insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .init_main::<FrameEdits>();
    // Two stacks of the block, a tool between nothing: 99 then 2.
    give(&mut app, player, BLOCK, 101).unwrap();
    give(&mut app, player, PICK, 1).unwrap();
    assert_eq!(stock(&mut app, player), [101]);
    place(&mut app, player, BLOCK, 1);
    place(&mut app, player, BLOCK, 2);
    assert_eq!(
        held(&app, player),
        [
            (0, BLOCK.to_owned(), 98),
            (1, BLOCK.to_owned(), 1),
            (2, PICK.to_owned(), 1)
        ]
    );
    assert_eq!(stock(&mut app, player), [99]);
    let taken = recorded(&app)
        .iter()
        .filter(|op| matches!(op, ItemOp::Destroy { count, .. } if count.get() == 1))
        .count();
    assert_eq!(taken, 2);
    // The last of a stack empties its slot; a block no stack places takes nothing.
    place(&mut app, player, BLOCK, 1);
    place(&mut app, player, OTHER, 0);
    assert_eq!(
        held(&app, player),
        [(0, BLOCK.to_owned(), 98), (2, PICK.to_owned(), 1)]
    );
}

/// The stack in the slot 0, as the edits count it.
fn in_use(app: &mut App, player: Entity) -> Option<InUse> {
    stock(app, player);
    app.world().get::<UseStock>(player).unwrap().0
}

/// Takes what a block worked with the stack in the slot 0 costs; the items left lying.
fn pay(app: &mut App, player: Entity, cost: WorkCost) -> Vec<Gives> {
    let stack = in_use(app, player).unwrap();
    let blocks = app.world().resource::<Blocks>();
    let block = blocks
        .default_state(blocks.type_of(BLOCK).unwrap())
        .unwrap();
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame.worked_block(Worked {
        player,
        stack: (stack.slot, stack.item),
        cost,
        block: (game_voxel::BlockPos::new(1, 2, 3), block),
        gives: Some("ns:chips".into()),
    });
    app.world_mut()
        .run_system_once(super::system::take_placed)
        .unwrap();
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame
        .take_gone()
        .into_iter()
        .map(|gone| gone.gives)
        .collect()
}

/// What worked a block wears, or goes and leaves what its rule says: in the bag, else where the block is.
#[test]
fn what_worked_a_block_is_paid_once() {
    let app_of = |slots| {
        let (mut app, player) = app(slots);
        app.insert_resource(Blocks(game_content::test_support::shipped_registry()))
            .init_main::<FrameEdits>()
            .init_resource::<ItemsBroken>();
        (app, player)
    };
    let (mut app, player) = app_of(1);
    give(&mut app, player, AXE, 1).unwrap();
    let uses = in_use(&mut app, player).unwrap().uses.unwrap();
    let table = Gives::Table("ns:chips".into());
    let only_table = [table.clone()];
    assert_eq!(pay(&mut app, player, WorkCost::Uses(1)), only_table);
    // A rule that costs no use gives all the same.
    assert_eq!(pay(&mut app, player, WorkCost::Uses(0)), only_table);
    assert_eq!(worn(&app, player), [(0, 1)]);
    assert_eq!(in_use(&mut app, player).unwrap().uses, Some(uses - 1));
    // Worn out, it works nothing more.
    pay(&mut app, player, WorkCost::Uses(uses));
    assert_eq!(in_use(&mut app, player), None);
    // Those near hear it, once.
    let kind = ITEMS.id_of(AXE).unwrap();
    let broken = app.world_mut().resource_mut::<ItemsBroken>().take();
    assert_eq!(broken, [(player, kind)]);

    let left = ITEMS.id_of(OTHER);
    let taken = |count| WorkCost::Taken(std::num::NonZeroU16::new(count).unwrap(), left);
    let (mut app, player) = app_of(1);
    give(&mut app, player, BLOCK, 5).unwrap();
    // The slot is not free yet: what is left lies in the world.
    let lies = [table, Gives::One(left.unwrap())];
    assert_eq!(pay(&mut app, player, taken(2)), lies);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 3)]);
    // More than there are: nothing is taken, and nothing given for it.
    assert_eq!(pay(&mut app, player, taken(4)), []);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 3)]);
    // The last ones leave their slot to it.
    assert_eq!(pay(&mut app, player, taken(3)), only_table);
    assert_eq!(held(&app, player), [(0, OTHER.to_owned(), 1)]);

    let (mut app, player) = app_of(2);
    give(&mut app, player, BLOCK, 5).unwrap();
    assert_eq!(pay(&mut app, player, taken(2)), only_table);
    let expected = [(0, BLOCK.to_owned(), 3), (1, OTHER.to_owned(), 1)];
    assert_eq!(held(&app, player), expected);

    // The last of the hand works a block, and one of another stack is placed in the same frame: each pays its
    // own, though the hand's would pay for either.
    let (mut app, player) = app_of(2);
    give(&mut app, player, BLOCK, 100).unwrap();
    let mut inventory = app.world_mut().get_mut::<Inventory>(player).unwrap();
    inventory.stacks.get_mut(&0).unwrap().quantity = std::num::NonZeroU16::MIN;
    let blocks = app.world().resource::<Blocks>();
    let block = blocks
        .default_state(blocks.type_of(BLOCK).unwrap())
        .unwrap();
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame.placed_block(player, block, false);
    let cost = WorkCost::Taken(std::num::NonZeroU16::MIN, None);
    assert_eq!(pay(&mut app, player, cost), only_table);
    assert_eq!(held(&app, player), []);
}

/// The block is already changed when it is paid for: without an id for what is left, that one is owed to the world,
/// which waits for ids, and the stack is taken all the same.
#[test]
fn what_is_left_without_an_id_lies_in_the_world() {
    let (mut app, player) = app(4);
    app.insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .init_main::<FrameEdits>()
        .insert_resource(ItemIds::of(1..2));
    give(&mut app, player, BLOCK, 5).unwrap();
    let left = ITEMS.id_of(OTHER);
    let cost = WorkCost::Taken(std::num::NonZeroU16::MIN, left);
    let owed = [Gives::Table("ns:chips".into()), Gives::One(left.unwrap())];
    assert_eq!(pay(&mut app, player, cost), owed);
    assert_eq!(held(&app, player), [(0, BLOCK.to_owned(), 4)]);
}

/// The room for what a fluid makes of the item in hand is counted for such an item alone, and one filled goes where
/// that count says: beside the stack, or in its slot when it was the last.
#[test]
fn the_room_is_counted_for_what_becomes_another_item() {
    use crate::edit::RoomStock;
    const EMPTY: &str = "mossholm_survival:bucket";
    const FULL: &str = "mossholm_survival:water_bucket";
    let app_of = |slots| {
        let (mut app, player) = app(slots);
        app.insert_resource(Blocks(game_content::test_support::shipped_registry()))
            .insert_resource(game_sim::Recipes(
                game_content::test_support::shipped_recipes(),
            ))
            .init_main::<FrameEdits>();
        (app, player)
    };
    let room = |app: &mut App, player| {
        stock(app, player);
        let room = app.world().get::<RoomStock>(player).unwrap();
        (room.free, room.grows.clone())
    };
    let one = std::num::NonZeroU16::MIN;
    let filled = WorkCost::Taken(one, ITEMS.id_of(FULL));
    let id = |name: &str| ITEMS.id_of(name).unwrap();

    let (mut app, player) = app_of(4);
    give(&mut app, player, EMPTY, 3).unwrap();
    give(&mut app, player, BLOCK, 90).unwrap();
    let grows = BTreeMap::from([(id(EMPTY), 13), (id(BLOCK), 9)]);
    assert_eq!(room(&mut app, player), (2, grows));
    pay(&mut app, player, filled);
    pay(&mut app, player, filled);
    let expected = [
        (0, EMPTY.to_owned(), 1),
        (1, BLOCK.to_owned(), 90),
        (2, FULL.to_owned(), 1),
        (3, FULL.to_owned(), 1),
    ];
    assert_eq!(held(&app, player), expected);
    assert_eq!(room(&mut app, player).0, 0);
    // The last leaves its slot, in a full bag too.
    pay(&mut app, player, filled);
    assert_eq!(held(&app, player)[0], (0, FULL.to_owned(), 1));

    // A hand that has nothing to do with fluids asks for no count.
    let (mut app, player) = app_of(4);
    give(&mut app, player, BLOCK, 5).unwrap();
    assert_eq!(room(&mut app, player), (0, BTreeMap::new()));
}

fn wear(app: &mut App, player: Entity, name: &str, selected: u16) {
    let kind = app.world().resource::<Items>().id_of(name).unwrap();
    app.world_mut()
        .run_system_once(move |mut system: ItemSystem<'_, '_>| system.wear(player, kind, selected))
        .unwrap();
}

/// `(slot, uses taken)` in slot order.
fn worn(app: &App, player: Entity) -> Vec<(u16, u16)> {
    app.world()
        .get::<Inventory>(player)
        .unwrap()
        .iter()
        .map(|(slot, stack)| (slot, stack.wear))
        .collect()
}

#[test]
fn a_tool_loses_a_use_at_a_time_and_waits_worn_out_to_be_mended() {
    let (mut app, player) = app(3);
    let uses = ITEMS.id_of(AXE).and_then(|kind| ITEMS.get(kind)?.uses());
    let uses = uses.expect("a tool that wears");
    assert_eq!(give(&mut app, player, AXE, 2), Ok(2));
    // The stack in the selected slot, else the first of the type.
    wear(&mut app, player, AXE, 1);
    wear(&mut app, player, AXE, 2);
    assert_eq!(worn(&app, player), [(0, 1), (1, 1)]);
    for _ in 1..uses - 1 {
        wear(&mut app, player, AXE, 0);
    }
    assert_eq!(worn(&app, player), [(0, uses - 1), (1, 1)]);
    wear(&mut app, player, AXE, 0);
    assert_eq!(worn(&app, player), [(0, uses), (1, 1)]);
    assert!(matches!(recorded(&app).last(), Some(ItemOp::Wear { .. })));
    // A tool the player has none of, and an item that does not wear: nothing.
    let before = recorded(&app).len();
    wear(&mut app, player, PICK, 0);
    assert_eq!(give(&mut app, player, BLOCK, 1), Ok(1));
    wear(&mut app, player, BLOCK, 0);
    assert_eq!(recorded(&app).len(), before + 1, "the give alone");
}

/// With what is taken for it, or not at all; never more uses than it lost.
#[test]
fn a_script_mends_what_wears_and_has_lost_uses() {
    let (mut app, player) = app(3);
    assert_eq!(give(&mut app, player, AXE, 2), Ok(2));
    assert_eq!(give(&mut app, player, BLOCK, 5), Ok(5));
    for _ in 0..4 {
        wear(&mut app, player, AXE, 0);
    }
    // One block of the third slot, then the uses.
    let mut mend = |slot: u16, uses: u32| {
        app.world_mut()
            .run_system_once(move |mut system: ItemSystem<'_, '_>| {
                let mut changes = Changes::default();
                system.take_slot(&mut changes, player, 2, 1)?;
                system.mend(&mut changes, player, slot, uses)?;
                system.commit(&mut changes)
            })
            .unwrap()
    };
    assert_eq!(mend(0, 3), Ok(()));
    assert_eq!(mend(0, 65_535), Ok(()));
    assert_eq!(mend(0, 1), Err("it has all its uses"));
    assert_eq!(mend(1, 1), Err("it has all its uses"));
    assert_eq!(mend(2, 1), Err("it never wears"));
    assert_eq!(mend(9, 1), Err("the slot is empty"));
    assert_eq!(worn(&app, player), [(0, 0), (1, 0), (2, 0)]);
    assert_eq!(held(&app, player)[2].2, 3, "two were paid, no more");
    let mended: Vec<_> = (recorded(&app).iter())
        .filter_map(|op| match *op {
            ItemOp::Mend { wear, to, .. } => Some((wear, to)),
            _ => None,
        })
        .collect();
    assert_eq!(mended, [(4, 1), (1, 0)]);
}

/// What the scripts hear once `uses` are given back to what is in the first slot: `made`, or only worked out.
fn mend_heard(
    app: &mut App,
    player: Entity,
    uses: u32,
    (quiet, made): (bool, bool),
) -> Vec<(u16, Better)> {
    app.world_mut()
        .run_system_once(move |mut system: ItemSystem<'_, '_>| {
            let mut changes = Changes::default();
            changes.quietly(quiet);
            system.mend(&mut changes, player, 0, uses).unwrap();
            if made {
                system.commit(&mut changes).unwrap();
            }
            let noted = system.take_bettered().into_iter();
            noted.map(|one| (one.at.slot, one.how)).collect::<Vec<_>>()
        })
        .unwrap()
}

/// Noted once it is done, where scripts run alone; not what follows from one that was told.
#[test]
fn what_is_mended_is_noted_for_the_scripts() {
    let (mut app, player) = app(3);
    assert_eq!(give(&mut app, player, AXE, 1), Ok(1));
    for _ in 0..4 {
        wear(&mut app, player, AXE, 0);
    }
    assert_eq!(mend_heard(&mut app, player, 1, (false, true)), []);
    app.init_resource::<ItemsBettered>();
    // Worked out and not made, then made quietly.
    assert_eq!(mend_heard(&mut app, player, 1, (false, false)), []);
    assert_eq!(mend_heard(&mut app, player, 1, (true, true)), []);
    // Two were given back, two are left.
    let heard = mend_heard(&mut app, player, 9, (false, true));
    assert_eq!(heard, [(0, Better::Mended { uses: 2 })]);
}

/// The engine pack and a pack `m` of these item files.
fn with_items(item_files: &[(&str, &str)]) -> Items {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: "content/m",
        manifest: r#"(id: "m", version: "0.1.0", api_version: 1,
            depends: [(id: "mossholm", version: "*")])"#,
        block_files: &[],
        item_files,
        item_change_files: &[],
        ..engine
    };
    Items(load_packs(&[engine, pack]).unwrap().items)
}

/// One that nothing mends is destroyed by its last use.
#[test]
fn a_tool_that_nothing_mends_goes_at_its_last_use() {
    let (mut app, player) = app(1);
    let pick = r#"(durability: (max: 2), tool: (class: "m:pick", speed: 200))"#;
    app.insert_resource(with_items(&[("pick.ron", pick)]));
    assert_eq!(give(&mut app, player, "m:pick", 1), Ok(1));
    wear(&mut app, player, "m:pick", 0);
    assert_eq!(worn(&app, player), [(0, 1)]);
    wear(&mut app, player, "m:pick", 0);
    assert_eq!(worn(&app, player), []);
    assert!(matches!(
        recorded(&app).last(),
        Some(ItemOp::Destroy { .. })
    ));
}

#[test]
fn a_tool_kept_at_its_end_works_and_wears_no_more() {
    let (mut app, player) = app(2);
    let pick = r#"(durability: (max: 5, costs: (mine: 2), at_end: broken),
        tool: (class: "m:pick", speed: 200))"#;
    app.insert_resource(with_items(&[("pick.ron", pick)]))
        .insert_resource(Blocks(game_content::test_support::shipped().registry))
        .add_systems(Update, super::count_stocks);
    let kind = app.world().resource::<Items>().id_of("m:pick").unwrap();
    assert_eq!(give(&mut app, player, "m:pick", 1), Ok(1));
    let serves = |app: &mut App| {
        app.update();
        app.world()
            .get::<ToolStock>(player)
            .unwrap()
            .0
            .contains_key(&kind)
    };
    for expected in [2, 4] {
        wear(&mut app, player, "m:pick", 0);
        assert_eq!(worn(&app, player), [(0, expected)]);
        assert!(serves(&mut app));
    }
    // It costs two and has one left: its last, and no more than there are.
    wear(&mut app, player, "m:pick", 0);
    assert_eq!(worn(&app, player), [(0, 5)]);
    assert!(!serves(&mut app), "it mines as a hand");
    let before = recorded(&app).len();
    wear(&mut app, player, "m:pick", 0);
    assert_eq!(recorded(&app).len(), before, "nothing is left to take");
    // Another one serves in its place, though the worn out one is in the hand.
    assert_eq!(give(&mut app, player, "m:pick", 1), Ok(1));
    assert!(serves(&mut app));
    wear(&mut app, player, "m:pick", 0);
    assert_eq!(worn(&app, player), [(0, 5), (1, 2)]);
}

#[test]
fn a_tool_becomes_another_item_with_its_id_and_its_data() {
    let (mut app, player) = app(2);
    let saw = r#"(durability: (max: 2, at_end: becomes("m:shard")),
        tool: (class: "m:saw", speed: 200))"#;
    let shard = ("shard.ron", "(stack: (max: 1))");
    app.insert_resource(with_items(&[("saw.ron", saw), shard]));
    let item = ItemId::new(1).unwrap();
    *app.world_mut().get_mut::<Inventory>(player).unwrap() =
        Inventory::from_stored(vec![StoredStack {
            item,
            name: "m:saw".to_owned(),
            quantity: std::num::NonZeroU16::MIN,
            slot: 1,
            wear: 1,
            data: Some(vec![7].into()),
            inside: Vec::new(),
        }]);
    wear(&mut app, player, "m:saw", 1);
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let held = inventory.get(1).unwrap();
    assert_eq!(
        (held.item, held.name.as_str(), held.wear),
        (item, "m:shard", 0)
    );
    assert_eq!(held.data.as_ref().unwrap().bytes(), [7]);
    assert!(matches!(recorded(&app)[..], [ItemOp::Turn { wear: 1, .. }]));
}

#[test]
fn a_tool_whose_work_costs_nothing_does_not_wear() {
    let (mut app, player) = app(1);
    let pick = r#"(durability: (max: 5, costs: (mine: 0)), tool: (class: "m:pick", speed: 200))"#;
    app.insert_resource(with_items(&[("pick.ron", pick)]));
    assert_eq!(give(&mut app, player, "m:pick", 1), Ok(1));
    wear(&mut app, player, "m:pick", 0);
    assert_eq!(worn(&app, player), [(0, 0)]);
}

#[test]
fn a_type_the_content_no_longer_has_is_kept_and_never_added_to() {
    let (mut app, player) = app(3);
    let gone = StoredStack {
        item: ItemId::new(7).unwrap(),
        name: "ns:gone".to_owned(),
        quantity: std::num::NonZeroU16::new(4).unwrap(),
        slot: 0,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
    app.world_mut()
        .entity_mut(player)
        .insert(Inventory::from_stored(vec![gone]));
    assert_eq!(give(&mut app, player, BLOCK, 1), Ok(1));
    assert_eq!(
        held(&app, player),
        [(0, "ns:gone".to_owned(), 4), (1, BLOCK.to_owned(), 1)]
    );
}

#[test]
fn nothing_is_given_while_the_world_saves_nothing() {
    let (mut app, player) = app(3);
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    assert_eq!(give(&mut app, player, BLOCK, 1), Err(Refused::NotSaving));
    assert!(held(&app, player).is_empty());
}

#[test]
fn nothing_wears_while_the_world_saves_nothing() {
    let (mut app, player) = app(3);
    assert_eq!(give(&mut app, player, AXE, 1), Ok(1));
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    wear(&mut app, player, AXE, 0);
    assert_eq!(worn(&app, player), [(0, 0)]);
}

#[test]
fn a_run_out_of_ids_is_not_told_as_a_full_inventory() {
    let (mut app, player) = app(3);
    app.insert_resource(ItemIds::of(1..2));
    assert_eq!(give(&mut app, player, BLOCK, 200), Ok(99));
    assert_eq!(give(&mut app, player, PICK, 1), Err(Refused::NoIds));
}

/// INV-27: an entity that left takes no item.
#[test]
fn an_entity_without_an_inventory_takes_nothing() {
    let (mut app, player) = app(3);
    app.world_mut().despawn(player);
    assert_eq!(give(&mut app, player, BLOCK, 1), Err(Refused::NoInventory));
    assert!(recorded(&app).is_empty());
}

/// The stacks as the operations alone would leave them: `(type, quantity)` by id and slot.
fn replay(ops: &[ItemOp]) -> BTreeMap<u16, (ItemId, String, u16)> {
    let mut stacks: BTreeMap<ItemId, (u16, String, u16)> = BTreeMap::new();
    for op in ops {
        match op {
            ItemOp::Create { stack, name } => {
                let made = (stack.at.slot, name.clone(), stack.quantity.get());
                assert!(stacks.insert(stack.item, made).is_none(), "an id twice");
            }
            ItemOp::Add { into, count } => {
                let stack = stacks.get_mut(&into.item).unwrap();
                assert_eq!(stack.2, into.quantity.get(), "the stack as it was");
                stack.2 += count.get();
            }
            other => panic!("a give does not record {other:?}"),
        }
    }
    stacks
        .into_iter()
        .map(|(item, (slot, name, quantity))| (slot, (item, name, quantity)))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Every item given is in the inventory, once, and the recorded operations alone make it.
    #[test]
    fn gives_conserve_items_and_the_journal_says_the_same(
        gives in prop::collection::vec((0..3_usize, 1..400_u32), 1..24),
    ) {
        let (mut app, player) = app(5);
        let mut given: BTreeMap<&str, u32> = BTreeMap::new();
        for (kind, count) in gives {
            let name = [PICK, BLOCK, OTHER][kind];
            match give(&mut app, player, name, count) {
                Ok(many) => {
                    prop_assert!(many >= 1 && many <= count);
                    *given.entry(name).or_default() += many;
                }
                Err(refused) => prop_assert_eq!(refused, Refused::Full),
            }
        }
        let held = held(&app, player);
        let mut totals: BTreeMap<&str, u32> = BTreeMap::new();
        let mut slots = BTreeSet::new();
        for (slot, name, quantity) in &held {
            prop_assert!(*slot < 5);
            prop_assert!(slots.insert(*slot));
            let max = if name == PICK { 1 } else { 99 };
            prop_assert!(*quantity >= 1 && *quantity <= max);
            let name = [PICK, BLOCK, OTHER].into_iter().find(|known| known == name).unwrap();
            *totals.entry(name).or_default() += u32::from(*quantity);
        }
        prop_assert_eq!(totals, given);
        let replayed: Vec<(u16, String, u16)> = replay(&recorded(&app))
            .into_iter()
            .map(|(slot, (_, name, quantity))| (slot, name, quantity))
            .collect();
        prop_assert_eq!(replayed, held);
    }
}
