//! Creatures that eat what lies on the ground, in a headless app: who has it, what it costs the stack, and that nothing
//! is eaten twice.

use crate::realm::{MainState as _, RealmBlocks};
use bevy::ecs::system::RunSystemOnce as _;
use game_persistence::ItemOp;
use game_sim::{Blocks, Items, TICK_HZ};
use game_voxel::BlockPos;

use super::super::tests::{MORNING, Shipped, field, gauge, shipped_and};
use super::*;
use crate::creatures::Over;
use crate::inventory::{Changes, InventoryLimits, ItemIds, LyingStacks};
use crate::lying::{Lying, LyingLimits};
use crate::world::{ChunkSaves, WorldClock};

const HAY: &str = "mossholm_survival:hay";
const HUNGER: &str = "mossholm_survival:hunger";

/// One that is hungry and eats hay until it is half full, and one like it that knows no hay.
fn eaters() -> Shipped {
    shipped_and(&[
        (
            "ewe.ron",
            r#"(body: "cow", gauges: {"hunger": (max: 100, start: 10, changes: [])},
                does: [
                    (name: "eat", rank: 1, when: gauge(name: "hunger", under: 50), do: eat_item(items: ["hay"], within: 8),
                        then: [adds(gauge: "hunger", amount: 30)]),
                    (name: "wait", do: stand(s: 1)),
                ])"#,
        ),
        (
            "picky.ron",
            r#"(based_on: "ewe", does: [
                (name: "eat", rank: 1, do: eat_item(items: ["bread"], within: 8), then: [adds(gauge: "hunger", amount: 30)]),
            ])"#,
        ),
    ])
}

/// It goes to what it breaks, asks for it once, and does what comes after once it is done; refused, it does not.
#[test]
fn one_that_breaks_a_block_waits_for_it() {
    let shipped = shipped_and(&[(
        "digger.ron",
        r#"(body: "cow", gauges: {"hunger": (max: 100, start: 10, changes: [])},
            does: [
                (name: "dig", rank: 1, when: gauge(name: "hunger", under: 30), again_s: 3600,
                    do: go_to(blocks: ["oak_planks"], within: 6, beside: true),
                    then: [breaks(blocks: ["oak_planks"], most: 2), adds(gauge: "hunger", amount: 30)]),
                (name: "wait", do: stand(s: 1)),
            ])"#,
    )]);
    let hunger = |done: bool| {
        let mut world = field();
        let planks = shipped
            .blocks
            .id_of("mossholm_survival:oak_planks")
            .unwrap();
        // All around it: it looks at places drawn, and one that finds none rests as long as one that is done.
        let is_wall = |x: i32, z: i32| x.abs().max(z.abs()) == 4;
        for (x, z) in (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z))) {
            for y in (0..3).filter(|_| is_wall(x, z)) {
                world.set_block(BlockPos::new(x, y, z), planks);
            }
        }
        let mut creatures = Creatures::default();
        let id = shipped.put(&mut creatures, &world, "digger", 0, 0);
        let mut asked = Vec::new();
        for _ in 0..20 * TICK_HZ {
            let land = shipped.land(&world);
            creatures.tick(&shipped.kinds, land, MORNING, 100);
            creatures.look_now(&shipped.kinds, land, 4000);
            let mut works = Vec::new();
            creatures.take_works(&mut works);
            for work in works {
                // What came of another it asked for before is not for this one.
                let before = Work {
                    number: work.number.wrapping_sub(1),
                    ..work.clone()
                };
                creatures.has_worked(&before, !done);
                creatures.has_worked(&work, done);
                asked.push(work);
            }
        }
        let [work] = &asked[..] else {
            panic!("{asked:?}");
        };
        assert_eq!((work.by, work.does), (id, crate::edit::WorksOn::Breaks));
        // As high as it is, in the column it came to.
        let (at, _) = work.cells[0];
        assert!(is_wall(at.x, at.z), "{at:?}");
        let cells = [0, 1].map(|y| (BlockPos::new(at.x, y, at.z), planks));
        assert_eq!(work.cells, cells);
        gauge((&creatures, &shipped.kinds), id, HUNGER).unwrap()
    };
    assert_eq!(hunger(true), 40_000);
    assert_eq!(hunger(false), 10_000);
}

struct Meadow {
    app: App,
    shipped: Shipped,
}

impl Meadow {
    fn new() -> Self {
        let shipped = eaters();
        let mut app = App::new();
        app.insert_resource(Items(shipped.items.clone()))
            .insert_resource(Blocks(shipped.blocks.clone()))
            .insert_main(RealmBlocks(field()))
            .insert_resource(ItemIds::of(1000..2000))
            .insert_resource(WorldClock::at(1000))
            .init_resource::<Creatures>()
            .init_resource::<InventoryLimits>()
            .init_resource::<ChunkSaves>()
            .init_main::<Lying>()
            .init_resource::<LyingLimits>()
            .init_main::<LyingStacks>()
            .add_systems(Update, eat_lying);
        Self { app, shipped }
    }

    fn put(&mut self, name: &str, x: i32) -> CreatureId {
        let Self { app, shipped } = self;
        app.world_mut()
            .resource_scope(|world, mut creatures: Mut<'_, Creatures>| {
                shipped.put(
                    &mut creatures,
                    world.main_state::<RealmBlocks>().unwrap(),
                    name,
                    x,
                    0,
                )
            })
    }

    /// So much hay lies at `x`.
    fn lay(&mut self, x: i32, count: u32) {
        let hay = self.shipped.items.id_of(HAY).unwrap();
        let laid = move |mut items: ItemSystem<'_, '_>| {
            let mut changes = Changes::default();
            let cell = BlockPos::new(x, 0, 0);
            items.drop_down(&mut changes, cell, (hay, count), None)?;
            items.commit(&mut changes)
        };
        let laid = self.app.world_mut().run_system_once(laid).unwrap();
        assert_eq!(laid, Ok(()));
    }

    fn lives(&mut self, ticks: u32) {
        let Self { app, shipped } = self;
        for _ in 0..ticks {
            app.world_mut()
                .resource_scope(|world, mut creatures: Mut<'_, Creatures>| {
                    let over = Over {
                        lying: Some(world.main_state::<Lying>().unwrap()),
                        ..MORNING
                    };
                    let land = shipped.land(world.main_state::<RealmBlocks>().unwrap());
                    creatures.tick(&shipped.kinds, land, over, 100);
                    creatures.look_now(&shipped.kinds, land, 4000);
                });
            app.update();
        }
    }

    /// How many lie at `x`.
    fn lies(&self, x: i32) -> u32 {
        let lying = self.app.world().main_state::<Lying>().unwrap();
        let cell = BlockPos::new(x, 0, 0);
        let there = lying.within(cell, cell).into_iter();
        there
            .map(|id| u32::from(lying.get(id).unwrap().count.get()))
            .sum()
    }

    fn hunger(&self, id: CreatureId) -> i32 {
        let creatures = self.app.world().resource::<Creatures>();
        gauge((creatures, &self.shipped.kinds), id, HUNGER).unwrap()
    }

    /// How many were journaled as gone.
    fn journaled(&self) -> usize {
        let ops = (self.app.world().resource::<ChunkSaves>()).pending_item_ops();
        let gone = |op: &&ItemOp| matches!(op, ItemOp::Destroy { .. });
        ops.iter().filter(gone).count()
    }
}

/// It goes there and eats one at a time, each journaled, until it has enough: the rest stays.
#[test]
fn a_hungry_one_goes_to_what_lies_and_eats() {
    let mut meadow = Meadow::new();
    let ewe = meadow.put("ewe", 0);
    meadow.lay(5, 3);
    meadow.lives(20 * TICK_HZ);
    assert_eq!((meadow.lies(5), meadow.hunger(ewe)), (1, 70_000));
    assert_eq!(meadow.journaled(), 2);
}

/// Of two that want the last, one has it.
#[test]
fn the_last_one_is_eaten_once() {
    let mut meadow = Meadow::new();
    let both = [meadow.put("ewe", -3), meadow.put("ewe", 3)];
    meadow.lay(0, 1);
    meadow.lives(20 * TICK_HZ);
    let mut hunger = both.map(|id| meadow.hunger(id));
    hunger.sort_unstable();
    assert_eq!(
        (meadow.lies(0), hunger, meadow.journaled()),
        (0, [10_000, 40_000], 1)
    );
}

/// The two ask in the same frame: the second is told no, and does not go on as if it had eaten.
#[test]
fn two_that_ask_at_once_do_not_share_one() {
    let mut meadow = Meadow::new();
    let (one, other) = (meadow.put("ewe", 0), meadow.put("ewe", 0));
    meadow.lay(0, 1);
    meadow.lives(5 * TICK_HZ);
    let fed = [one, other].map(|id| meadow.hunger(id) == 40_000);
    assert_eq!(fed.into_iter().filter(|fed| *fed).count(), 1);
    assert_eq!(meadow.journaled(), 1);
}

#[test]
fn what_it_does_not_eat_or_is_too_far_stays() {
    let mut meadow = Meadow::new();
    let (picky, ewe) = (meadow.put("picky", 0), meadow.put("ewe", 20));
    meadow.lay(2, 1);
    meadow.lives(10 * TICK_HZ);
    assert_eq!(meadow.lies(2), 1);
    assert_eq!((meadow.hunger(picky), meadow.hunger(ewe)), (10_000, 10_000));
}

/// Nothing is eaten that could come back with the last save.
#[test]
fn nothing_is_eaten_once_the_saves_are_halted() {
    let mut meadow = Meadow::new();
    let ewe = meadow.put("ewe", 0);
    meadow.lay(3, 2);
    let mut saves = meadow.app.world_mut().resource_mut::<ChunkSaves>();
    saves.halt("a test");
    meadow.lives(10 * TICK_HZ);
    assert_eq!((meadow.lies(3), meadow.hunger(ewe)), (2, 10_000));
}

/// The nearest is walled in: after it tried, it goes to another.
#[test]
fn one_it_cannot_reach_does_not_keep_it_from_another() {
    let mut meadow = Meadow::new();
    let stone = meadow.shipped.stone();
    let mut world = meadow
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
        for y in (0..3).filter(|_| (x, z) != (0, 0)) {
            world.set_block(BlockPos::new(3 + x, y, z), stone);
        }
    }
    meadow.lay(3, 2);
    let ewe = meadow.put("ewe", 0);
    meadow.lay(-7, 1);
    meadow.lives(120 * TICK_HZ);
    assert_eq!((meadow.lies(3), meadow.lies(-7)), (2, 0));
    assert_eq!(meadow.hunger(ewe), 40_000);
}

/// One that went, or that does something else by now, has nothing: its share stays.
#[test]
fn who_is_gone_eats_nothing() {
    let mut meadow = Meadow::new();
    let ewe = meadow.put("ewe", 0);
    meadow.lay(3, 1);
    let lying = meadow.app.world().main_state::<Lying>().unwrap();
    let cell = BlockPos::new(3, 0, 0);
    let stack = lying.within(cell, cell)[0];
    let mut creatures = meadow.app.world_mut().resource_mut::<Creatures>();
    creatures.asks_to_eat(ewe, stack);
    creatures.asks_to_eat(CreatureId(900), stack);
    meadow.app.update();
    assert_eq!((meadow.lies(3), meadow.journaled()), (1, 0));
    // As many as can ask, and no more.
    let mut creatures = meadow.app.world_mut().resource_mut::<Creatures>();
    for _ in 0..=MOST_ASKING {
        creatures.asks_to_eat(ewe, stack);
    }
    assert_eq!(creatures.eats.len(), MOST_ASKING);
}
