//! What blocks move by themselves, over whole ticks: what goes where, that no item appears or goes, and that
//! nothing moves faster than it says.

use crate::realm::{MainMut, MainState as _, RealmBlocks, open_realm};
use std::sync::LazyLock;

use bevy::ecs::system::RunSystemOnce as _;
use game_content::blocks::{LoadedPacks, PackSource, load_moved, load_packs};
use game_content::pack_rules::load_item_tags;
use game_content::recipes::RecipeTable;
use game_content::screens::SlotRules;
use game_content::slot_rules::load_slot_rules;
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_sim::{Items, LyingBody};
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};
use proptest::prelude::*;

use super::*;
use crate::edit::EditHolds;
use crate::inventory::lying::{LyingStacks, lie};
use crate::inventory::system::Changes;
use crate::inventory::{InventoryLimits, ItemIds};
use crate::lying::{Lying, LyingLimits, LyingRules};
use crate::mechanisms::{BlockContainers, PackWorks};
use crate::protected::{Area, AreaRules};
use crate::screens::PackScreens;
use crate::streaming::ChunkHolders;
use crate::world::ChunkSaves;
use game_persistence::RealmId;

/// Slots 0 and 1 in, 2 fuel, 3 and 4 out.
const SCREEN: &str = r#"(slots: [
    (name: "in", count: 2, from: Block),
    (name: "fire", count: 1, from: Block, accepts: Fuel),
    (name: "out", count: 2, from: Block, accepts: Nothing),
])"#;
/// Slots 0 to 2.
const PLAIN: &str = r#"(slots: [(name: "all", count: 3, from: Block)])"#;
const EVERY: u64 = 12;

const ITEMS: [(&str, &str); 4] = [
    ("bag.ron", "(stack: (max: 1))"),
    ("coal.ron", "(fuel: (burns_s: 4))"),
    ("gem.ron", "(stack: (max: 4))"),
    ("ore.ron", "()"),
];

struct Content {
    loaded: LoadedPacks,
    slots: SlotRules,
}

static CONTENT: LazyLock<Content> = LazyLock::new(|| {
    let block = |properties: &str, components: &str, permutations: &str| {
        format!(
            r#"(color: (1, 1, 1), properties: {{ {properties} }}, components: [
                interact(action: use), push(reaction: stays), {components}],
                permutations: [{permutations}])"#
        )
    };
    let plain = |sides: &str| format!(r#"container(screen: "mossholm:plain", sides: [{sides}])"#);
    let every = r#"(from: [up, down, front, back, left, right], group: "all", may: [put, take])"#;
    let chest = block("", &plain(every), "");
    let shut = block("", &plain(""), "");
    let oven = block(
        "",
        r#"container(screen: "mossholm:oven", sides: [
            (from: [up], group: "fire", may: [put]),
            (from: [up], group: "in", may: [put]),
            (from: [down], group: "out", may: [take])])"#,
        "",
    );
    let mover = |others: &str| block("", &format!("{}, {others}", plain(every)), "");
    // As one that hangs under a container and empties itself below.
    let belt = mover(
        r#"gathers(into: "all", from: [up], box: (0, 1, 0, 0, 1, 0)), throws(out_of: "all", to: [down])"#,
    );
    let loader = mover(r#"throws(out_of: "all", to: [down], count: 64)"#);
    let picky = mover(r#"gathers(into: "all", from: [up], only: ["mossholm:gem"], count: 3)"#);
    let spill = mover(r#"throws(out_of: "all", to: [down, up], on_ground: true, count: 2)"#);
    load(&[
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        ("belt.ron", &belt),
        ("chest.ron", &chest),
        ("loader.ron", &loader),
        ("oven.ron", &oven),
        ("picky.ron", &picky),
        ("shut.ron", &shut),
        ("spill.ron", &spill),
        ("stone.ron", "(color: (1, 1, 1))"),
    ])
});

fn load(blocks: &[(&str, &str)]) -> Content {
    let mut loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: blocks,
        tag_files: &[],
        item_files: &ITEMS,
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[("oven.ron", SCREEN), ("plain.ron", PLAIN)],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }])
    .unwrap();
    let tags = load_item_tags::<&str>(&[], &loaded).unwrap();
    loaded.rules.movers = load_moved(&loaded, &tags).unwrap();
    let slots = load_slot_rules(&loaded, &tags, &RecipeTable::default()).unwrap();
    Content { loaded, slots }
}

/// A cell of a column, by its height.
fn cell(y: i32) -> BlockPos {
    BlockPos::new(5, y, 5)
}

struct Shop {
    app: App,
    now: u64,
    ids: u64,
}

impl Shop {
    /// These blocks one under the other from the height 10, holding nothing yet.
    fn new(column: &[&str]) -> Self {
        let content = &*CONTENT;
        let registry = &content.loaded.registry;
        let mut world = VoxelWorld::default();
        let chunk = cell(0).chunk();
        world.insert_chunk(chunk, ChunkStorage::Uniform(BlockId::AIR));
        world.insert_chunk(ChunkPos::new(0, -1, 0), ChunkStorage::Uniform(BlockId::AIR));
        let mut containers = Containers::default();
        let mut updates = BlockUpdates::default();
        updates.movers.rules = Arc::new(MoverRules::new(&content.loaded.rules.movers, registry));
        for (y, name) in (0..=10).rev().zip(column) {
            let id = registry.id_of(&format!("mossholm:{name}")).unwrap();
            world.set_block(cell(y), id).unwrap();
            updates.movers.settled(cell(y), Some(id));
            containers.hold(cell(y), Inventory::default());
        }
        let mut app = App::new();
        app.insert_resource(BlockWorks(Arc::new(PackWorks {
            slots: content.slots.clone(),
            ..PackWorks::default()
        })))
        .insert_resource(BlockContainers(Arc::new(
            content.loaded.rules.containers.clone(),
        )))
        .insert_resource(PackScreens {
            inventory: None,
            defs: content.loaded.screens.clone(),
        })
        .insert_resource(Blocks(registry.clone()))
        .insert_resource(Items(content.loaded.items.clone()))
        .insert_main(ChunkHolders::of([chunk]))
        .insert_resource(ItemIds::of(10_000..u64::MAX))
        .insert_main(RealmBlocks(world))
        .insert_main(containers)
        .insert_main(updates)
        .init_resource::<game_sim::Bodies>()
        .init_resource::<InventoryLimits>()
        .init_resource::<ChunkSaves>()
        .init_main::<EditHolds>()
        .init_resource::<ContainerBlocks>()
        .init_resource::<MoversLimits>()
        .init_main::<Lying>()
        .init_resource::<LyingLimits>()
        .init_main::<LyingStacks>()
        .init_resource::<WorldClock>()
        .add_systems(
            Update,
            (super::super::containers::follow_content, lie, run_movers).chain(),
        );
        let mut shop = Self {
            app,
            now: 0,
            ids: 0,
        };
        shop.goes(1);
        shop
    }

    fn goes(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.now += 1;
            self.app.insert_resource(WorldClock::at(self.now));
            self.app.update();
        }
    }

    fn stack(&mut self, name: &str, count: u16) -> HeldStack {
        self.ids += 1;
        HeldStack {
            item: ItemId::new(self.ids).unwrap(),
            name: format!("mossholm:{name}"),
            quantity: NonZeroU16::new(count).unwrap(),
            wear: 0,
            data: None,
            inside: None,
        }
    }

    fn puts(&mut self, cell: BlockPos, slot: u16, held: HeldStack) {
        let mut containers = self.app.world_mut().main_state_mut::<Containers>().unwrap();
        let inventory = containers.get_mut(cell).unwrap();
        inventory.stacks.insert(slot, held);
        inventory.revision += 1;
    }

    fn put(&mut self, y: i32, slot: u16, name: &str, count: u16) {
        let held = self.stack(name, count);
        self.puts(cell(y), slot, held);
    }

    fn holds(&self, y: i32) -> Vec<(u16, &str, u16)> {
        let containers = self.app.world().main_state::<Containers>().unwrap();
        let stacks = containers.get(cell(y)).unwrap().iter();
        stacks
            .map(|(slot, held)| {
                let name = held.name.trim_start_matches("mossholm:");
                (slot, name, held.quantity.get())
            })
            .collect()
    }

    /// How many items there are in the column and in the world.
    fn total(&self) -> u32 {
        let containers = self.app.world().main_state::<Containers>().unwrap();
        let held = (0..=10).filter_map(|y| containers.get(cell(y)));
        let held = held.flat_map(|inventory| inventory.iter().map(|(_, held)| held.quantity));
        let all: u32 = held.map(|count| u32::from(count.get())).sum();
        all + self.lies().iter().map(|&(_, _, count)| count).sum::<u32>()
    }

    /// What lies in the world: its cell, whether it moves, how many.
    fn lies(&self) -> Vec<(BlockPos, bool, u32)> {
        let lying = self.app.world().main_state::<Lying>().unwrap();
        [cell(0).chunk(), ChunkPos::new(0, -1, 0)]
            .into_iter()
            .flat_map(|chunk| lying.in_chunk(chunk))
            .map(|(_, id)| {
                let lies = lying.get(id).unwrap();
                (
                    lies.body.cell(),
                    !lying.is_still(id),
                    u32::from(lies.count.get()),
                )
            })
            .collect()
    }

    fn waiting(&self) -> usize {
        self.app
            .world()
            .main_state::<BlockUpdates>()
            .unwrap()
            .movers
            .len()
    }

    /// `count` items of `name`, from the block at the height `y`, lie still on it.
    fn lay(&mut self, y: i32, name: &str, count: u16) {
        self.put(y, 0, name, count);
        let (at, count) = (cell(y), NonZeroU16::new(count).unwrap());
        let half = SUB_BLOCK_UNITS / 2;
        let corner = SubBlockPos::from_block(cell(y + 1));
        let body = LyingBody::still(SubBlockPos::new(corner.x + half, corner.y, corner.z + half));
        let cast = move |mut system: ItemSystem<'_, '_>,
                         mut containers: MainMut<'_, '_, Containers>| {
            let inventory = containers.get_mut(at).unwrap();
            let cast = system.cast((RealmId::MAIN, at), (0, count), inventory, body);
            cast.is_ok()
        };
        assert!(self.app.world_mut().run_system_once(cast).unwrap());
    }
}

#[test]
fn a_thing_goes_down_a_row_one_block_at_a_time() {
    let mut shop = Shop::new(&["chest", "belt", "belt", "chest"]);
    shop.goes(EVERY * 3);
    assert_eq!(shop.waiting(), 0, "nothing to move: nothing to do");
    shop.put(10, 1, "ore", 3);
    // Where each of its things is, tick after tick: never two blocks further than the tick before.
    let mut before = [3, 0, 0, 0];
    for _ in 0..EVERY * 12 {
        shop.goes(1);
        let now = [10, 9, 8, 7].map(|y| {
            shop.holds(y)
                .iter()
                .map(|&(_, _, count)| count)
                .sum::<u16>()
        });
        assert_eq!(now.iter().sum::<u16>(), 3);
        // Past the border at `at`, only what was in the block just before it.
        let past = |of: [u16; 4], at: usize| of.iter().skip(at).sum::<u16>();
        assert!(past(now, 3) <= past(before, 2), "never through two");
        assert!(past(now, 2) <= past(before, 1), "never through two");
        before = now;
    }
    assert_eq!(before, [0, 0, 0, 3]);
    assert_eq!(shop.holds(7), [(0, "ore", 3)], "onto one stack");
    assert_eq!(shop.waiting(), 0);
}

#[test]
fn a_thing_goes_by_the_first_group_that_takes_it() {
    let mut shop = Shop::new(&["loader", "oven", "belt"]);
    shop.put(10, 0, "ore", 5);
    shop.put(10, 1, "coal", 3);
    shop.put(9, 3, "gem", 2);
    shop.goes(EVERY * 8);
    assert_eq!(shop.holds(10), []);
    // Coal to the fire, though it could lie with what is worked on; what is made comes out below.
    assert_eq!(shop.holds(9), [(0, "ore", 5), (2, "coal", 3)]);
    assert_eq!(shop.holds(8), [(0, "gem", 2)]);

    // More coal than the fire takes, a stack of 99, stays above, rather than beside what is worked on.
    shop.put(10, 0, "coal", 99);
    shop.goes(EVERY * 8);
    assert_eq!(shop.holds(9), [(0, "ore", 5), (2, "coal", 99)]);
    assert_eq!(shop.holds(10), [(0, "coal", 3)]);
    assert_eq!(shop.waiting(), 0, "full: it sleeps");
    assert_eq!(shop.total(), 5 + 102 + 2);
}

#[test]
fn a_container_without_sides_lets_nothing_by() {
    for column in [["shut", "belt", "shut"], ["chest", "picky", "chest"]] {
        let mut shop = Shop::new(&column);
        shop.put(10, 0, "ore", 5);
        shop.put(8, 0, "ore", 5);
        shop.goes(EVERY * 4);
        assert_eq!(shop.holds(10), [(0, "ore", 5)], "{column:?}");
        assert_eq!(shop.holds(9), []);
        assert_eq!(shop.waiting(), 0);
    }
}

#[test]
fn only_what_it_names_and_so_many_at_once() {
    let mut shop = Shop::new(&["chest", "picky"]);
    shop.put(10, 0, "ore", 5);
    shop.put(10, 1, "gem", 4);
    shop.goes(EVERY + 1);
    assert_eq!(shop.holds(9), [(0, "gem", 3)]);
    shop.goes(EVERY);
    assert_eq!(shop.holds(9), [(0, "gem", 4)]);
    assert_eq!(shop.holds(10), [(0, "ore", 5)]);
}

#[test]
fn what_lies_in_its_box_is_picked_up_once_it_may_be() {
    let mut shop = Shop::new(&["belt"]);
    shop.lay(10, "ore", 3);
    assert_eq!(shop.lies().len(), 1);
    shop.goes(14);
    assert_eq!(shop.holds(10), [], "it is first seen to fly");
    shop.goes(EVERY * 6);
    assert_eq!(shop.holds(10), [(0, "ore", 3)]);
    assert_eq!(shop.lies(), []);
    // Nothing is under it to throw into.
    assert_eq!(shop.waiting(), 0);
}

/// What a script says of one stack: no block takes it until the script says otherwise, and what is beside it goes all the same.
#[test]
fn what_a_script_keeps_from_blocks_is_left_there() {
    let mut shop = Shop::new(&["belt"]);
    shop.lay(10, "ore", 3);
    let says = |shop: &mut Shop, gathered: bool| {
        let lying = shop.app.world().main_state::<Lying>().unwrap();
        let (_, id) = lying.in_chunk(cell(0).chunk()).next().unwrap();
        let says = move |mut system: ItemSystem<'_, '_>| {
            let mut changes = Changes::default();
            system.say_gathered(&mut changes, id.0, gathered).unwrap();
            system.commit(&mut changes).unwrap();
        };
        shop.app.world_mut().run_system_once(says).unwrap();
    };
    says(&mut shop, false);
    shop.lay(10, "gem", 2);
    shop.goes(EVERY * 10);
    assert_eq!(shop.holds(10), [(0, "gem", 2)]);
    assert_eq!(shop.lies().len(), 1);
    assert_eq!(shop.waiting(), 0, "it asks for no turn");
    says(&mut shop, true);
    shop.goes(EVERY * 4);
    assert_eq!(shop.holds(10), [(0, "gem", 2), (1, "ore", 3)]);
    assert_eq!(shop.lies(), []);
}

/// What the file of an item says of all its stacks.
#[test]
fn an_item_may_say_that_no_block_gathers_it() {
    let mut shop = Shop::new(&["belt"]);
    let says = game_content::items::LyingItems::of([(
        "mossholm:ore".to_owned(),
        ron::from_str("(gathered: Some(false))").unwrap(),
    )]);
    shop.app
        .insert_resource(LyingRules::new(Arc::default(), &says));
    shop.lay(10, "ore", 3);
    shop.lay(10, "gem", 2);
    shop.goes(EVERY * 10);
    assert_eq!(shop.holds(10), [(0, "gem", 2)]);
    assert_eq!(shop.lies().len(), 1);
    assert_eq!(shop.total(), 5);
}

#[test]
fn it_throws_into_the_world_where_nothing_is_in_the_way() {
    let mut shop = Shop::new(&["air", "spill", "stone"]);
    shop.put(9, 0, "ore", 5);
    shop.goes(EVERY + 1);
    assert_eq!(shop.holds(9), [(0, "ore", 3)]);
    let lies = shop.lies();
    assert_eq!(lies.len(), 1);
    assert_eq!(
        (lies[0].0.y >= 10, lies[0].2),
        (true, 2),
        "by the free side"
    );
    let lying = shop.app.world().main_state::<Lying>().unwrap();
    let (_, id) = lying.in_chunk(cell(0).chunk()).next().unwrap();
    assert_eq!(lying.get(id).unwrap().source, None, "nobody threw it");
    shop.goes(EVERY * 3);
    assert_eq!(shop.holds(9), []);
    assert_eq!(shop.total(), 5);

    // Shut in on both sides.
    let mut shop = Shop::new(&["stone", "spill", "stone"]);
    shop.put(9, 0, "ore", 5);
    shop.goes(EVERY * 3);
    assert_eq!(shop.holds(9), [(0, "ore", 5)]);
    assert_eq!(shop.waiting(), 0);

    // Nor beside a container that takes nothing.
    let mut shop = Shop::new(&["stone", "spill", "shut"]);
    shop.put(9, 0, "ore", 5);
    shop.goes(EVERY * 3);
    assert_eq!(shop.lies(), []);
}

#[test]
fn one_that_holds_stacks_goes_whole() {
    let mut shop = Shop::new(&["chest", "belt", "chest"]);
    let gem = shop.stack("gem", 2);
    let mut bag = shop.stack("bag", 1);
    bag.inside = Some(Arc::new(BTreeMap::from([(0, gem)])));
    shop.puts(cell(10), 0, bag.clone());
    shop.goes(EVERY * 4);
    let containers = shop.app.world().main_state::<Containers>().unwrap();
    assert_eq!(containers.get(cell(8)).unwrap().get(0), Some(&bag));

    // Not where the stacks inside it have no room.
    let mut shop = Shop::new(&["chest", "belt"]);
    shop.app
        .world_mut()
        .resource_mut::<InventoryLimits>()
        .inner_stacks = 0;
    shop.puts(cell(10), 0, bag);
    shop.goes(EVERY * 4);
    assert_eq!(shop.holds(9), []);
}

#[test]
fn a_block_outside_a_closed_area_takes_nothing_from_it() {
    for (usable, left) in [(false, 5), (true, 0)] {
        let mut shop = Shop::new(&["chest", "belt"]);
        let rules = AreaRules {
            usable,
            harmless: false,
        };
        let mut areas = Areas::default();
        assert!(areas.protect(1, "ns", "home", Area::new(cell(10), cell(12), &[], rules)));
        shop.app.insert_main(areas);
        shop.put(10, 0, "ore", 5);
        shop.goes(EVERY * 8);
        let there = shop
            .holds(10)
            .iter()
            .map(|&(_, _, count)| count)
            .sum::<u16>();
        assert_eq!(there, left);
    }
}

#[test]
fn a_tick_makes_so_many_moves_and_the_rest_later() {
    let mut shop = Shop::new(&["chest", "belt", "chest"]);
    shop.app.insert_resource(MoversLimits { moves_per_tick: 1 });
    shop.put(10, 0, "ore", 2);
    shop.put(9, 2, "gem", 2);
    shop.goes(EVERY);
    let moved = |shop: &Shop| {
        shop.app
            .world()
            .main_state::<BlockUpdates>()
            .unwrap()
            .movers
            .made
    };
    assert_eq!(moved(&shop), 1);
    shop.goes(1);
    assert_eq!(moved(&shop), 2);
    shop.goes(EVERY * 12);
    assert_eq!(shop.total(), 4);
    assert_eq!(shop.holds(10), []);
}

#[test]
fn nothing_moves_without_an_id_to_split_with() {
    let mut shop = Shop::new(&["chest", "belt"]);
    shop.app.insert_resource(ItemIds::of(0..0));
    shop.put(10, 0, "ore", 5);
    shop.goes(EVERY * 4);
    assert_eq!(shop.holds(10), [(0, "ore", 5)]);
    shop.app.insert_resource(ItemIds::of(500..1000));
    shop.goes(TRIED_AGAIN + 1);
    assert_eq!(shop.holds(9), [(0, "ore", 1)], "tried again by itself");
}

/// Not taken for empty, nor looked at again and again.
#[test]
fn a_container_being_read_is_waited_for() {
    let mut shop = Shop::new(&["chest", "belt"]);
    let world = shop.app.world_mut();
    *world.main_state_mut::<Containers>().unwrap() = Containers::default();
    let mut updates = world.main_state_mut::<BlockUpdates>().unwrap();
    updates.movers.changed(cell(9));
    shop.goes(EVERY * 4);
    assert_eq!(shop.waiting(), 0);
    let containers = shop.app.world().main_state::<Containers>().unwrap();
    assert_eq!(containers.reading(cell(9)), Some(true), "asked for");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever stands in the column and whatever it holds, no item appears nor goes, and each move is an
    /// operation of the batch.
    #[test]
    fn nothing_appears_nor_goes(
        column in proptest::collection::vec(
            prop_oneof![
                Just("chest"), Just("belt"), Just("loader"), Just("picky"), Just("spill"),
                Just("oven"), Just("shut"), Just("stone"),
            ],
            2..7,
        ),
        stacks in proptest::collection::vec(
            (0usize..7, 0u16..3, prop_oneof![Just("ore"), Just("gem"), Just("coal")], 1u16..5),
            1..8,
        ),
    ) {
        let mut shop = Shop::new(&column);
        let mut there = BTreeMap::new();
        for (at, slot, name, count) in stacks {
            there.insert((10 - i32::try_from(at % column.len()).unwrap(), slot), (name, count));
        }
        for ((y, slot), (name, count)) in there {
            shop.put(y, slot, name, count);
        }
        let total = shop.total();
        for _ in 0..40 {
            shop.goes(EVERY);
            prop_assert_eq!(shop.total(), total);
        }
        let saves = shop.app.world().resource::<ChunkSaves>();
        let made = shop.app.world().main_state::<BlockUpdates>().unwrap().movers.made;
        let ops = saves.pending_item_ops().len();
        prop_assert!(ops >= usize::try_from(made).unwrap());
    }
}

/// The same blocks in the same cells of two realms, each with its own things, and a tick that makes one move.
#[test]
fn the_blocks_of_each_realm_move_what_is_theirs_and_share_the_moves() {
    const COLUMN: [&str; 3] = ["chest", "belt", "chest"];
    let number = RealmId::new(3).unwrap();
    let mut shop = Shop::new(&COLUMN);
    let mut alike = Shop::new(&COLUMN);
    shop.put(10, 0, "ore", 3);
    alike.put(10, 0, "gem", 2);
    let land = (
        alike.app.take_main::<RealmBlocks>(),
        alike.app.take_main::<Containers>(),
        alike.app.take_main::<BlockUpdates>(),
        alike.app.take_main::<ChunkHolders>(),
    );
    let realm = open_realm(shop.app.world_mut(), number);
    shop.app.world_mut().entity_mut(realm).insert(land);
    shop.app.insert_resource(MoversLimits { moves_per_tick: 1 });
    let moves = |shop: &Shop| {
        let saves = shop.app.world().resource::<ChunkSaves>();
        saves.pending_item_ops()
    };
    let mut before = 0;
    for _ in 0..EVERY * 12 {
        shop.goes(1);
        let now = moves(&shop).len();
        assert!(now <= before + 1);
        before = now;
    }
    assert_eq!(shop.holds(8), [(0, "ore", 3)]);
    let containers = shop.app.world().get::<Containers>(realm).unwrap();
    let there: Vec<(&str, u16)> = (containers.get(cell(8)).unwrap().iter())
        .map(|(_, held)| (held.name.as_str(), held.quantity.get()))
        .collect();
    assert_eq!(there, [("mossholm:gem", 2)]);
    // Two steps for each thing, each in the realm where it is.
    let of = |realm: RealmId| {
        let moves = moves(&shop);
        let brought = moves.iter().filter_map(brought);
        let owners = brought.map(|(at, _)| at.owner);
        owners
            .filter(|owner| matches!(owner, ItemOwner::Block(its, _) if *its == realm))
            .count()
    };
    assert_eq!([of(RealmId::MAIN), of(number)], [6, 4]);
}
