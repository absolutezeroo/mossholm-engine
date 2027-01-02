//! Blocks that work alone: what they make and burn and when, and that one whose chunk was away ends as one
//! that stayed.

use crate::realm::{MainState as _, RealmBlocks, open_realm};
use std::num::NonZeroU16;
use std::sync::{Arc, LazyLock};

use game_content::blocks::{LoadedPacks, PackSource, load_packs};
use game_content::improvements::{ImprovementSource, read_improvements};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{load_item_tags, settle_improvements};
use game_content::recipes::{RecipeSource, load_recipes};
use game_content::screens::{SlotHolder, SlotRules};
use game_content::slot_rules::load_slot_rules;
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_persistence::{ItemOwner, RealmId, StoredWork};
use game_protocol::{Container, PlayerId, Seen, SlotAction, SlotRef};
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::inventory::actions::{Other, Planned, Rules, plan};
use crate::inventory::{HeldStack, InventoryLimits, ItemIds, Takes};
use crate::world::LoadedWork;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

/// Two seconds to make a bar of an ore, while a coal burns for four.
const RECIPES: [(&str, &str); 5] = [
    (
        "bar.ron",
        r#"(at: ["m:oven"], takes: [(item: "m:ore")], takes_s: 2, gives: [(item: "m:bar")])"#,
    ),
    (
        "glass.ron",
        r#"(at: ["m:oven"], takes: [(item: "m:sand", count: 2)], takes_s: 2,
            gives: [(item: "m:glass")])"#,
    ),
    (
        "plate.ron",
        r#"(at: ["m:press"], takes: [(item: "m:bar")], gives: [(item: "m:plate")])"#,
    ),
    // Both of the same blade: the first by name is made of one that may be keener.
    (
        "keener.ron",
        r#"(at: ["m:press"], takes: [(item: "m:blade", keeps_data: true, improves: (with: "m:keen"))],
            gives: [(item: "m:blade")])"#,
    ),
    (
        "melted.ron",
        r#"(at: ["m:press"], takes: [(item: "m:blade")], gives: [(item: "m:plate")])"#,
    ),
];
const MAKES: u64 = 60;
const BURNS: u64 = 120;

const ITEMS: [(&str, &str); 10] = [
    ("blade.ron", "(stack: (max: 1))"),
    ("ore.ron", "()"),
    ("sand.ron", "()"),
    ("bar.ron", "(stack: (max: 4))"),
    ("glass.ron", "()"),
    ("plate.ron", "()"),
    ("cup.ron", "()"),
    ("coal.ron", "(fuel: (burns_s: 4))"),
    (
        "oil.ron",
        r#"(stack: (max: 1), fuel: (burns_s: 4, leaves: "m:cup"))"#,
    ),
    ("wax.ron", r#"(fuel: (burns_s: 4, leaves: "m:cup"))"#),
];

/// The slots of an oven: one it takes from, one it burns from, two it gives to.
const IN: u16 = 0;
const FIRE: u16 = 1;
const OUT: u16 = 2;

struct Content {
    loaded: LoadedPacks,
    recipes: RecipeTable,
    slots: SlotRules,
}

static CONTENT: LazyLock<Content> = LazyLock::new(|| {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES[..],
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
    let block = |works: &str| {
        format!(
            r#"(color: (1, 1, 1), properties: {{ "lit": bool }}, default: {{ "lit": "false" }},
            components: [interact(action: use), push(reaction: stays), {works}])"#
        )
    };
    let oven = block(
        r#"container(screen: "m:oven"), works(input: "in", output: "out", fuel: "fire",
            state: { "lit": true }, done: "done", burning: "burning")"#,
    );
    let press = block(
        r#"container(screen: "m:press"), works(input: "in", output: "out", speed: 200, takes_s: 4,
            state: { "lit": true })"#,
    );
    let screen = |makes: &str| {
        format!(
            r#"(slots: [
                (name: "in", count: 1, from: Block, makes: ["{makes}"]),
                (name: "fire", count: 1, from: Block, accepts: Fuel),
                (name: "out", count: 2, from: Block, accepts: Nothing),
            ], values: [
                (name: "done", kind: Number(min: 0, max: 100)),
                (name: "burning", kind: Number(min: 0, max: 100)),
            ])"#
        )
    };
    let screens = [screen("m:oven"), screen("m:press")];
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[("oven.ron", oven.as_str()), ("press.ron", press.as_str())],
        item_files: &ITEMS,
        item_change_files: &[],
        screen_files: &[
            ("oven.ron", screens[0].as_str()),
            ("press.ron", screens[1].as_str()),
        ],
        ..engine
    };
    let mut loaded = load_packs(&[engine, pack]).unwrap();
    let manifest = parse_manifest(MANIFEST).unwrap();
    let tags = load_item_tags::<&str>(&[], &loaded).unwrap();
    let improvements = ImprovementSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[("keen.ron", r#"(on: ["m:blade"], levels: 2)"#)],
    };
    loaded.rules.improvements = read_improvements(&[improvements]).unwrap();
    settle_improvements(&mut loaded, &tags).unwrap();
    let source = RecipeSource {
        dir: "content/m",
        manifest: &manifest,
        recipes: &RECIPES,
        kinds: &[("oven.ron", "()"), ("press.ron", "()")],
    };
    let recipes = load_recipes(&[source], &loaded, &tags).unwrap();
    let slots = load_slot_rules(&loaded, &tags, &recipes).unwrap();
    Content {
        loaded,
        recipes,
        slots,
    }
});

fn state(key: &str) -> BlockId {
    let registry = &CONTENT.loaded.registry;
    let mut ids = registry.ids();
    ids.find(|&id| registry.state_key(id).as_deref() == Some(key))
        .unwrap()
}

/// The block `name` as it is placed.
fn block(name: &str) -> BlockId {
    state(&format!("{name}[lit=false]"))
}

/// One cell of a chunk of its own.
fn cell(number: i32) -> BlockPos {
    ChunkPos::new(number, 0, 0).block(BlockPos::new(1, 1, 1).split().1)
}

fn storage(kind: BlockId) -> ChunkStorage {
    let mut storage = ChunkStorage::Uniform(BlockId::AIR);
    storage.set(cell(0).split().1, kind);
    storage
}

struct Shop {
    app: App,
    now: u64,
}

type Holds<'a> = &'a [(u16, &'a str, u16)];

impl Shop {
    /// As many cells of the block `kind`, each holding nothing yet.
    fn new(kind: &str, cells: i32) -> Self {
        let content = &CONTENT.loaded;
        let mut world = VoxelWorld::default();
        let mut containers = Containers::default();
        for number in 0..cells {
            world.insert_chunk(cell(number).chunk(), storage(block(kind)));
            containers.hold(cell(number), Inventory::default());
        }
        let mut app = App::new();
        app.insert_resource(BlockWorks(Arc::new(PackWorks {
            blocks: content.rules.works.clone(),
            fuels: content.rules.fuels.clone(),
            slots: CONTENT.slots.clone(),
        })))
        .insert_resource(Blocks(content.registry.clone()))
        .insert_resource(Items(content.items.clone()))
        .insert_resource(Recipes(CONTENT.recipes.clone()))
        .insert_main(RealmBlocks(world))
        .insert_main(containers)
        .init_resource::<ItemIds>()
        .init_resource::<InventoryLimits>()
        .init_resource::<ChunkSaves>()
        .init_main::<BlockWork>()
        .init_main::<EditHolds>()
        .init_resource::<WorksLimits>()
        .init_resource::<WorkingBlocks>()
        .init_main::<Works>()
        .init_resource::<WorldClock>()
        .add_systems(Update, (follow_content, run_works).chain());
        let mut shop = Self { app, now: 0 };
        shop.goes(1);
        shop
    }

    /// So many ticks, one after the other.
    fn goes(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.now += 1;
            self.app.insert_resource(WorldClock::at(self.now));
            self.app.update();
        }
    }

    /// Somebody puts `stacks` in the slots of `cell` they name, 0 taking what is there away.
    fn puts(&mut self, cell: BlockPos, stacks: Holds<'_>) {
        for &(slot, name, count) in stacks {
            let id = self.app.world_mut().resource_mut::<ItemIds>().allocate();
            let held = NonZeroU16::new(count).map(|quantity| HeldStack {
                item: id.unwrap(),
                name: format!("m:{name}"),
                quantity,
                wear: 0,
                data: None,
                inside: None,
            });
            let mut containers = self.app.world_mut().main_state_mut::<Containers>().unwrap();
            let inventory = containers.get_mut(cell).unwrap();
            match held {
                Some(held) => inventory.stacks.insert(slot, held),
                None => inventory.stacks.remove(&slot),
            };
            inventory.revision += 1;
        }
    }

    fn holds(&self, cell: BlockPos) -> Vec<(u16, String, u16)> {
        let containers = self.app.world().main_state::<Containers>().unwrap();
        let stacks = containers.get(cell).unwrap().iter();
        stacks
            .map(|(slot, held)| {
                let name = held.name.trim_start_matches("m:").to_owned();
                (slot, name, held.quantity.get())
            })
            .collect()
    }

    fn check(&self, cell: BlockPos, stacks: Holds<'_>) {
        let expected: Vec<(u16, String, u16)> = stacks
            .iter()
            .map(|&(slot, name, count)| (slot, name.to_owned(), count))
            .collect();
        assert_eq!(self.holds(cell), expected, "at {}", self.now);
    }

    fn work(&self, cell: BlockPos) -> Option<WorkRecord> {
        self.app
            .world()
            .main_state::<BlockWork>()
            .unwrap()
            .get(cell)
            .cloned()
    }

    /// The chunk of `cell` leaves with what its block is at.
    fn leaves(&mut self, cell: BlockPos) -> Option<WorkRecord> {
        let work = self.work(cell);
        let world = self.app.world_mut();
        world
            .main_state_mut::<BlockWork>()
            .unwrap()
            .unloaded(cell.chunk());
        work
    }

    /// It is back as it was saved.
    fn is_back(&mut self, cell: BlockPos, kind: &str, work: Option<WorkRecord>) {
        let stored = StoredWork {
            cells: work
                .map(|work| (cell.split().1, work))
                .into_iter()
                .collect(),
            unreadable: 0,
        };
        let stored = LoadedWork::read(stored, &storage(block(kind)));
        let world = self.app.world_mut();
        let mut realm = world.query::<(&mut BlockWork, &RealmBlocks)>();
        world.resource_scope(|world, mut saves: Mut<'_, ChunkSaves>| {
            let (mut kept, voxels) = realm.single_mut(world).unwrap();
            let registry = &CONTENT.loaded.registry;
            kept.arrived(
                cell.chunk(),
                stored,
                voxels,
                registry,
                &mut saves.of_mut(RealmId::MAIN),
            );
        });
    }

    /// What the blocks are asked to turn into, since the last call.
    fn turned(&mut self) -> Vec<(BlockPos, BlockId, BlockId)> {
        std::mem::take(
            &mut self
                .app
                .world_mut()
                .main_state_mut::<EditHolds>()
                .unwrap()
                .turned,
        )
    }
}

#[test]
fn an_oven_makes_one_after_the_other_while_it_burns() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 5), (FIRE, "coal", 2)]);
    shop.goes(1);
    // Lit at once.
    shop.check(oven, &[(IN, "ore", 5), (FIRE, "coal", 1)]);
    shop.goes(MAKES - 1);
    shop.check(oven, &[(IN, "ore", 5), (FIRE, "coal", 1)]);
    shop.goes(1);
    shop.check(oven, &[(IN, "ore", 4), (FIRE, "coal", 1), (OUT, "bar", 1)]);
    // The second coal once the first is out, and not before.
    shop.goes(BURNS - MAKES - 1);
    shop.check(oven, &[(IN, "ore", 4), (FIRE, "coal", 1), (OUT, "bar", 1)]);
    shop.goes(1);
    shop.check(oven, &[(IN, "ore", 3), (OUT, "bar", 2)]);
    shop.goes(BURNS);
    shop.check(oven, &[(IN, "ore", 1), (OUT, "bar", 4)]);
    assert_eq!(shop.work(oven), None, "at nothing");
    // A coal more: onto the next slot, the first being full.
    shop.puts(oven, &[(FIRE, "coal", 1)]);
    shop.goes(1 + MAKES);
    shop.check(oven, &[(OUT, "bar", 4), (OUT + 1, "bar", 1)]);
}

/// Two ovens alike, one whose chunk is away while it works: once it is back both hold the same and are at the
/// same, whatever the moment it left at and for how long.
#[test]
fn one_that_was_away_ends_as_one_that_stayed() {
    for (left_at, away) in [(1, 1), (30, 400), (59, 2), (60, 60), (61, 119), (200, 1000)] {
        let mut shop = Shop::new("m:oven", 2);
        let (home, gone) = (cell(0), cell(1));
        for oven in [home, gone] {
            shop.puts(oven, &[(IN, "ore", 7), (FIRE, "coal", 3)]);
        }
        shop.goes(left_at);
        let work = shop.leaves(gone);
        assert!(work.is_some());
        shop.goes(away);
        let there = shop.holds(gone);
        shop.is_back(gone, "m:oven", work);
        shop.goes(1);
        if away > MAKES {
            assert_ne!(shop.holds(gone), there, "it caught up");
        }
        for _ in 0..200 {
            assert_eq!(
                shop.holds(gone),
                shop.holds(home),
                "{left_at} {away} {}",
                shop.now
            );
            assert_eq!(
                shop.work(gone),
                shop.work(home),
                "{left_at} {away} {}",
                shop.now
            );
            shop.goes(1);
        }
    }
}

/// What is put in one that was away is worked from then on: not since it left.
#[test]
fn what_comes_after_does_no_work_of_before() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "coal", 3)]);
    shop.goes(2);
    let work = shop.leaves(oven);
    shop.goes(10_000);
    shop.is_back(oven, "m:oven", work);
    // In the very tick it comes back.
    shop.puts(oven, &[(IN, "ore", 64)]);
    shop.goes(1);
    shop.check(oven, &[(IN, "ore", 64), (FIRE, "coal", 1)]);
}

#[test]
fn one_with_no_place_for_what_it_makes_waits_and_burns_on() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    let full = [(OUT, "bar", 4), (OUT + 1, "plate", 1)];
    shop.puts(oven, &[(IN, "ore", 2), (FIRE, "coal", 2)]);
    shop.puts(oven, &full);
    shop.goes(10);
    // Nothing is burnt for nothing.
    assert_eq!(shop.work(oven), None);
    shop.puts(oven, &[(OUT + 1, "plate", 0)]);
    shop.goes(1 + MAKES / 2);
    shop.puts(oven, &[(OUT + 1, "plate", 1)]);
    shop.goes(1);
    let work = shop.work(oven).unwrap();
    assert_eq!(work.done, (MAKES / 2 + 1) * PER_TICK);
    // Its work is kept while it burns.
    shop.goes(20);
    shop.puts(oven, &[(OUT + 1, "plate", 0)]);
    shop.goes(MAKES / 2);
    shop.check(
        oven,
        &[
            (IN, "ore", 1),
            (FIRE, "coal", 1),
            (OUT, "bar", 4),
            (OUT + 1, "bar", 1),
        ],
    );
}

#[test]
fn without_fire_the_work_comes_undone_twice_as_fast() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    let full = [(OUT, "plate", 1), (OUT + 1, "plate", 1)];
    // Two sands make one glass: the third is left.
    shop.puts(oven, &[(IN, "sand", 5), (FIRE, "coal", 1)]);
    shop.goes(1 + MAKES + 10);
    // A part of the fire is lost for want of room.
    shop.puts(oven, &full);
    shop.goes(39);
    shop.puts(oven, &[(OUT, "plate", 0)]);
    shop.goes(BURNS - MAKES - 49);
    // Eleven ticks of work before, ten after, now without fire.
    let done = shop.work(oven).unwrap().done;
    assert_eq!(done, 21 * PER_TICK);
    shop.goes(10);
    assert!(shop.work(oven).is_some());
    shop.goes(1);
    assert_eq!(shop.work(oven), None);
    shop.check(oven, &[(IN, "sand", 3), (OUT + 1, "plate", 1)]);
}

/// What it holds back for want of room is kept whole, the fire out or not.
#[test]
fn a_full_output_keeps_the_work_without_fire() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 2), (FIRE, "coal", 1)]);
    shop.goes(1 + MAKES + 10);
    shop.puts(oven, &[(OUT, "plate", 1), (OUT + 1, "plate", 1)]);
    shop.goes(10 * BURNS);
    let work = shop.work(oven).unwrap();
    assert_eq!((work.done, work.burning), (11 * PER_TICK, 0));
    shop.puts(oven, &[(OUT, "plate", 0), (FIRE, "coal", 1)]);
    shop.goes(1 + MAKES - 11);
    shop.check(oven, &[(OUT, "bar", 1), (OUT + 1, "plate", 1)]);
}

/// Lit only if what it makes still has room beside what held the fuel.
#[test]
fn a_fuel_whose_rest_takes_the_last_place_is_not_lit() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    let held = [(IN, "ore", 1), (FIRE, "wax", 2), (OUT, "plate", 1)];
    shop.puts(oven, &held);
    shop.goes(BURNS);
    shop.check(oven, &held);
    shop.puts(oven, &[(OUT, "plate", 0)]);
    shop.goes(1);
    shop.check(oven, &[(IN, "ore", 1), (FIRE, "wax", 1), (OUT, "cup", 1)]);
}

#[test]
fn another_recipe_begins_anew_and_more_of_the_same_does_not() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "coal", 1)]);
    shop.goes(1 + 40);
    shop.puts(oven, &[(IN, "ore", 9)]);
    shop.goes(1);
    assert_eq!(
        shop.work(oven).unwrap().done,
        0,
        "not written again: the course goes on"
    );
    shop.goes(MAKES - 41);
    shop.check(oven, &[(IN, "ore", 8), (OUT, "bar", 1)]);
    shop.goes(40);
    shop.puts(oven, &[(IN, "sand", 2)]);
    shop.goes(1);
    let work = shop.work(oven).unwrap();
    assert_eq!((work.recipe.as_str(), work.done), ("m:glass", 0));
    // Taken away: the fire burns out alone.
    shop.puts(oven, &[(IN, "sand", 0)]);
    shop.goes(1);
    let work = shop.work(oven).unwrap();
    assert_eq!((work.recipe.as_str(), work.done), ("", 0));
    shop.goes(BURNS);
    assert_eq!(shop.work(oven), None);
}

#[test]
fn what_held_the_fuel_is_left() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "oil", 1)]);
    shop.goes(1);
    shop.check(oven, &[(IN, "ore", 1), (FIRE, "cup", 1)]);
    shop.goes(BURNS);
    shop.check(oven, &[(FIRE, "cup", 1), (OUT, "bar", 1)]);
}

/// Past the bound of a tick the others wait for the next: they do all the same, as if in time.
#[test]
fn many_due_at_once_lose_nothing() {
    let mut shop = Shop::new("m:oven", 12);
    shop.app.insert_resource(WorksLimits {
        changes_per_tick: 3,
    });
    let ovens: Vec<BlockPos> = (0..12).map(cell).collect();
    for &oven in &ovens {
        shop.puts(oven, &[(IN, "ore", 4), (FIRE, "coal", 2)]);
    }
    shop.goes(1 + 2 * BURNS);
    // Each has eight events or so: a few ticks more go through them all.
    shop.goes(60);
    for &oven in &ovens {
        shop.check(oven, &[(OUT, "bar", 4)]);
    }
}

#[test]
fn without_ids_it_waits_with_its_work_done() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "coal", 1)]);
    shop.app.insert_resource(ItemIds::of(1..1));
    shop.goes(1 + MAKES);
    shop.check(oven, &[(IN, "ore", 1)]);
    shop.app.insert_resource(ItemIds::of(500..600));
    shop.goes(TRIED_AGAIN);
    shop.check(oven, &[(OUT, "bar", 1)]);
}

/// With no fire to end, nothing else would look at it again.
#[test]
fn a_press_without_ids_tries_again() {
    let mut shop = Shop::new("m:press", 1);
    let press = cell(0);
    shop.puts(press, &[(IN, "bar", 1)]);
    shop.app.insert_resource(ItemIds::of(1..1));
    shop.goes(1 + 2 * MAKES);
    shop.check(press, &[(IN, "bar", 1)]);
    shop.app.insert_resource(ItemIds::of(500..600));
    shop.goes(TRIED_AGAIN);
    shop.check(press, &[(OUT, "plate", 1)]);
}

/// An action refused, or a look, changes nothing: one with much to catch up goes on from where it is.
#[test]
fn what_changes_nothing_costs_no_time() {
    let mut shop = Shop::new("m:oven", 1);
    shop.app.insert_resource(WorksLimits {
        changes_per_tick: 1,
    });
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 7), (FIRE, "coal", 3)]);
    shop.goes(2);
    let work = shop.leaves(oven);
    shop.goes(10 * BURNS);
    shop.is_back(oven, "m:oven", work);
    for _ in 0..40 {
        let mut containers = shop.app.world_mut().main_state_mut::<Containers>().unwrap();
        assert!(containers.get_mut(oven).is_some());
        shop.goes(1);
    }
    shop.check(
        oven,
        &[(IN, "ore", 1), (OUT, "bar", 4), (OUT + 1, "bar", 2)],
    );
}

/// The record of one that stops is kept until its block shows it: the server stopped between the two, the
/// block is turned back when it returns.
#[test]
fn one_that_stops_is_forgotten_once_its_block_shows_it() {
    let mut shop = Shop::new("m:press", 1);
    let press = cell(0);
    let (idle, lit) = (block("m:press"), state("m:press[lit=true]"));
    shop.puts(press, &[(IN, "bar", 1)]);
    shop.goes(1);
    let shows = |shop: &mut Shop, block| {
        let mut world = shop
            .app
            .world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap();
        world.set_block(press, block);
    };
    shows(&mut shop, lit);
    shop.goes(MAKES);
    shop.check(press, &[(OUT, "plate", 1)]);
    let work = shop.leaves(press);
    assert!(work.as_ref().is_some_and(is_nothing), "{work:?}");
    shop.goes(1);
    shop.turned();
    shop.is_back(press, "m:press", work);
    shop.goes(1);
    assert_eq!(shop.turned(), [(press, lit, idle)]);
    shows(&mut shop, idle);
    shop.goes(1);
    assert_eq!((shop.work(press), shop.turned()), (None, Vec::new()));
}

#[test]
fn nothing_is_made_that_is_not_saved() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "coal", 1)]);
    shop.goes(2);
    shop.app
        .world_mut()
        .resource_mut::<ChunkSaves>()
        .halt("a test");
    shop.goes(BURNS);
    shop.check(oven, &[(IN, "ore", 1)]);
}

/// Without fuel, at its own speed; and its block shows that it works until it is seen to.
#[test]
fn a_press_works_without_fire_and_shows_it() {
    let mut shop = Shop::new("m:press", 1);
    let press = cell(0);
    let (idle, lit) = (block("m:press"), state("m:press[lit=true]"));
    assert_eq!(shop.turned(), []);
    shop.puts(press, &[(IN, "bar", 1)]);
    shop.goes(1);
    assert_eq!(shop.turned(), [(press, idle, lit)]);
    shop.goes(1);
    assert_eq!(
        shop.turned(),
        [(press, idle, lit)],
        "asked until it is done"
    );
    let mut world = shop
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_block(press, lit);
    shop.goes(1);
    assert_eq!(shop.turned(), []);
    // Four seconds at twice the speed.
    shop.goes(57);
    shop.check(press, &[(IN, "bar", 1)]);
    shop.goes(1);
    shop.check(press, &[(OUT, "plate", 1)]);
    assert_eq!(shop.turned(), [(press, lit, idle)]);
}

/// A thing that its recipe can improve no more goes to another recipe that takes it, rather than stay there for ever.
#[test]
fn what_is_improved_no_more_is_made_into_something_else() {
    let mut shop = Shop::new("m:press", 1);
    let press = cell(0);
    shop.puts(press, &[(IN, "blade", 1)]);
    for level in [1, 2] {
        shop.goes(1 + MAKES);
        shop.check(press, &[(OUT, "blade", 1)]);
        // Back where it came from.
        let mut containers = shop.app.world_mut().main_state_mut::<Containers>().unwrap();
        let inventory = containers.get_mut(press).unwrap();
        let blade = inventory.stacks.remove(&OUT).unwrap();
        let carried = crate::inventory::kept(blade.data.as_ref());
        assert_eq!(carried, [("m:keen", level)]);
        inventory.stacks.insert(IN, blade);
        inventory.revision += 1;
    }
    shop.goes(1 + MAKES);
    shop.check(press, &[(OUT, "plate", 1)]);
}

/// Its block gone, nothing is left of its work.
#[test]
fn a_block_that_goes_stops() {
    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    shop.puts(oven, &[(IN, "ore", 2), (FIRE, "coal", 1)]);
    shop.goes(2);
    let mut world = shop
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_block(oven, BlockId::AIR);
    shop.goes(BURNS);
    shop.check(oven, &[(IN, "ore", 2)]);
    let works = shop.app.world().main_state::<Works>().unwrap();
    assert!(works.courses.is_empty() && works.dates.is_empty() && works.turning.is_empty());
}

#[test]
fn what_is_told_is_a_line_between_two_dates() {
    let line = Line {
        from: 0,
        to: 100,
        since: 10,
        until: 70,
    };
    assert_eq!(line.at(10), (0, 60));
    assert_eq!(line.at(40), (50, 30));
    assert_eq!(line.at(70), (100, 0));
    assert_eq!(line.at(700), (100, 0));
    assert_eq!(Line::flat(3).at(9), (3, 0));
    assert_eq!(between((i32::MIN, i32::MAX), 1, 1), i32::MAX);
    assert_eq!(between((5, 9), 1, 0), 5);

    let mut shop = Shop::new("m:oven", 1);
    let oven = cell(0);
    let told = |shop: &Shop| {
        let world = shop.app.world();
        let kinds = world.resource::<WorkingBlocks>();
        let (_, working) = kinds.of(block("m:oven"), &CONTENT.loaded.registry).unwrap();
        let course = world
            .main_state::<Works>()
            .unwrap()
            .courses
            .get(&oven)
            .copied();
        let work = shop.work(oven);
        lines(working, work.as_ref().zip(course))
            .map(|line| line.map(|(_, line)| line.at(shop.now)))
    };
    assert_eq!(told(&shop), [Some((0, 0)), Some((0, 0))]);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "coal", 1)]);
    shop.goes(1);
    assert_eq!(told(&shop), [Some((0, 60)), Some((100, 120))]);
    shop.goes(30);
    assert_eq!(told(&shop), [Some((50, 30)), Some((75, 90))]);
    shop.goes(30);
    assert_eq!(told(&shop), [Some((0, 0)), Some((50, 60))]);
}

fn stacks(first: u64, stacks: Holds<'_>) -> Inventory {
    let mut inventory = Inventory::default();
    for (&(slot, name, count), item) in stacks.iter().zip(first..) {
        let held = HeldStack {
            item: ItemId::new(item).unwrap(),
            name: format!("m:{name}"),
            quantity: NonZeroU16::new(count).unwrap(),
            wear: 0,
            data: None,
            inside: None,
        };
        inventory.stacks.insert(slot, held);
    }
    inventory
}

/// What a client asks of an oven it has open goes in the slots that take it alone, whichever way it asks.
#[test]
fn a_slot_is_given_only_what_it_takes() {
    let works = BlockWorks(Arc::new(PackWorks {
        slots: CONTENT.slots.clone(),
        ..PackWorks::default()
    }));
    let screen = CONTENT.loaded.screens.number_of("m:oven");
    let takes = Takes::of(Some(&works), screen);
    let mine = stacks(
        1,
        &[(0, "ore", 4), (1, "coal", 4), (2, "bar", 1), (3, "cup", 1)],
    );
    let theirs = stacks(100, &[(OUT, "bar", 2), (FIRE, "coal", 2)]);
    let shown = 5;
    let there = |slot| SlotRef {
        container: Container::Screen { session: shown },
        slot,
    };
    let here = |slot| SlotRef {
        container: Container::Player,
        slot,
    };
    let seen = |at: SlotRef| {
        let of = if at.container == Container::Player {
            &mine
        } else {
            &theirs
        };
        let held = of.get(at.slot).unwrap();
        Seen {
            at,
            item: held.item,
            count: held.quantity,
            revision: 0,
        }
    };
    let asked = |action: &SlotAction| {
        let rules = Rules {
            items: &CONTENT.loaded.items,
            slots: 9,
            groups: &[
                (SlotHolder::Block, 1),
                (SlotHolder::Block, 1),
                (SlotHolder::Block, 2),
                (SlotHolder::Player, 9),
            ],
            shown: &[],
            worn: None,
            grid: None,
            recipes: None,
            catalogue: false,
            drawn: Drawn::ALL,
            owner: ItemOwner::Player(PlayerId::new(1).unwrap()),
            other: Some(Other {
                takes: &takes,
                session: shown,
                inventory: &theirs,
                owner: ItemOwner::Block(RealmId::MAIN, cell(0)),
                slots: 4,
                per_slot: None,
            }),
            ground: None,
        };
        let mut next = 1_000;
        plan(&mine, &rules, action, || {
            next += 1;
            ItemId::new(next)
        })
    };
    let moved = |from: SlotRef, to: SlotRef, count: u16| {
        let count = NonZeroU16::new(count).unwrap();
        asked(&SlotAction::Move {
            from: seen(from),
            to,
            count,
        })
    };
    // Whole, in part, onto a stack, and each way of a swap.
    assert!(moved(here(0), there(IN), 4).is_ok());
    assert!(moved(here(0), there(IN), 1).is_ok());
    assert!(moved(here(1), there(FIRE), 2).is_ok());
    assert_eq!(moved(here(1), there(IN), 4), Err(Rejected::Refused));
    assert_eq!(moved(here(1), there(IN), 1), Err(Rejected::Refused));
    assert_eq!(moved(here(2), there(OUT), 1), Err(Rejected::Refused));
    assert_eq!(moved(here(2), there(OUT + 1), 1), Err(Rejected::Refused));
    let swap = |from: SlotRef, to: SlotRef| {
        asked(&SlotAction::Swap {
            from: seen(from),
            to,
        })
    };
    assert_eq!(swap(here(0), there(FIRE)), Err(Rejected::Refused));
    assert_eq!(swap(there(FIRE), here(3)), Err(Rejected::Refused));
    assert_eq!(swap(there(OUT), here(0)), Err(Rejected::Refused));
    // Out of it anything goes, and from one of its slots to another of the same group.
    assert!(moved(there(OUT), here(5), 2).is_ok());
    assert!(moved(there(OUT), there(OUT + 1), 2).is_ok());
    assert_eq!(moved(there(OUT), there(IN), 2), Err(Rejected::Refused));
    // Sent without saying where, each finds its place, or none.
    let quick = |slot| {
        let planned = asked(&SlotAction::QuickMove {
            from: seen(here(slot)),
        });
        planned.map(|planned| match planned {
            Planned::Ops(ops) => ops
                .iter()
                .filter_map(|op| match op {
                    ItemOp::Move { to, .. } | ItemOp::Split { to, .. } => Some(to.slot),
                    ItemOp::Merge { into, .. } => Some(into.at.slot),
                    _ => None,
                })
                .collect::<Vec<u16>>(),
            Planned::Made(..) | Planned::Select(_) => Vec::new(),
        })
    };
    assert_eq!(quick(0), Ok(vec![IN]));
    assert_eq!(quick(1), Ok(vec![FIRE]));
    assert!(quick(3).is_err());
}

/// The same cell of two realms, an oven at work in each: what one makes is its own, as is what is recorded of it.
#[test]
fn the_ovens_of_two_realms_work_side_by_side() {
    let number = RealmId::new(3).unwrap();
    let oven = cell(0);
    let mut shop = Shop::new("m:oven", 1);
    let mut alike = Shop::new("m:oven", 1);
    shop.puts(oven, &[(IN, "ore", 1), (FIRE, "coal", 1)]);
    alike.puts(oven, &[(IN, "ore", 5), (FIRE, "coal", 1)]);
    let land = (
        alike.app.take_main::<RealmBlocks>(),
        alike.app.take_main::<Containers>(),
    );
    let realm = open_realm(shop.app.world_mut(), number);
    shop.app.world_mut().entity_mut(realm).insert(land);
    // One event a tick: that of each has its turn.
    shop.app.insert_resource(WorksLimits {
        changes_per_tick: 1,
    });
    shop.goes(BURNS + 8);
    shop.check(oven, &[(OUT, "bar", 1)]);
    let world = shop.app.world();
    let containers = world.get::<Containers>(realm).unwrap();
    let there: Vec<(u16, &str, u16)> = (containers.get(oven).unwrap().iter())
        .map(|(slot, held)| (slot, held.name.as_str(), held.quantity.get()))
        .collect();
    assert_eq!(there, [(IN, "m:ore", 3), (OUT, "m:bar", 2)]);
    let kept: Vec<RealmId> = (world.resource::<ChunkSaves>().pending_item_ops().iter())
        .filter_map(|op| match op {
            ItemOp::Create { stack, .. } => match stack.at.owner {
                ItemOwner::Block(realm, _) => Some(realm),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(kept.contains(&RealmId::MAIN) && kept.contains(&number));
}
