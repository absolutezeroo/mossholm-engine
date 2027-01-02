//! What creatures that live give, and what becomes of them for what is used on them, in a headless app.

use crate::creatures::TickShare;
use crate::realm::{MainState as _, RealmBlocks};
use game_persistence::CreatureIndex;
use game_sim::{SimPos, VoxelWorld};
use game_voxel::ChunkPos;

use super::super::tests::{MORNING, Shipped, feet, field, gauge, shipped_and};
use super::super::touched::tests::Game;
use super::super::{Mark, Passing};
use super::*;
use crate::creatures::Kinds;
use crate::inventory::{Inventory, InventoryLimits, improve, improving};
use crate::loot::tests::rules_with_table;
use crate::world::WorldClock;

const TABLE: &str = "mossholm_survival:clip";
const STICK: &str = "mossholm_survival:stick";
const SHEARS: &str = "mossholm_survival:shears";
const BOWL: &str = "mossholm_survival:bowl";
const STEW: &str = "mossholm_survival:mushroom_stew";
const COAT: &str = "mossholm_survival:coat";

/// One whose coat is cut, that gives in a bowl, that becomes another, and that is young; and one that lays.
fn kinds() -> Shipped {
    shipped_and(&[
        (
            "ewe.ron",
            r#"(body: "cow", gauges: {"coat": (max: 100, start: 100, changes: [])},
                does: [(name: "wait", do: stand(s: 1000))],
                shows: [(name: "bare", when: gauge(name: "coat", under: 50))],
                takes: [
                    (name: "clipped", of: ["shears"], when: gauge(name: "coat", at_least: 100),
                        gauges: [(gauge: "coat", by: -100)], gives: "clip"),
                    (name: "filled", of: ["bowl"], takes: 1, leaves: "mushroom_stew"),
                    (name: "turned", of: ["stick"], takes: 1, becomes: "big"),
                ])"#,
        ),
        (
            "big.ron",
            r#"(based_on: "ewe", body: "moose", without: ["takes"])"#,
        ),
        (
            "lamb.ron",
            r#"(based_on: "ewe", without: ["takes", "shows"], grows: (into: "ewe", after_s: 10),
                takes: [(name: "fed", of: ["stick"], takes: 1, ages_s: 4)])"#,
        ),
        (
            "layer.ron",
            r#"(body: "hen", gauges: {"egg": (max: 100, start: 100, changes: [])},
                does: [
                    (name: "lay", rank: 1, when: gauge(name: "egg", at_least: 100),
                        do: adds(gauge: "egg", amount: -100), then: [gives("clip")]),
                    (name: "wait", do: stand(s: 1000)),
                ])"#,
        ),
    ])
}

/// [`Game`] with one of `kind`, and what creatures give drawn after what is used on them.
fn game(kind: &str, stacks: &[(&str, u16)], tool: &str) -> Game {
    let mut game = Game::of(kinds(), kind, stacks);
    (game.app)
        .insert_resource(rules_with_table(TABLE, STICK, tool))
        .init_main::<OwedGives>()
        .add_systems(Update, leave_yields.after(crate::creatures::answer_touches));
    game
}

/// How many of `item` lie where the creature stood, or are to.
fn lies(game: &Game, item: &str) -> u32 {
    let owed = game.app.world().main_state::<OwedGives>().unwrap();
    let owed = owed.owed_in(ChunkPos::new(0, 0, 0));
    owed.get(&game.item(item).unwrap()).copied().unwrap_or(0)
}

/// What is in each slot of the player's inventory.
fn carries(game: &Game) -> Vec<(String, u16)> {
    let inventory = game.app.world().get::<Inventory>(game.player).unwrap();
    let held = inventory.iter();
    held.map(|(_, held)| (held.name.clone(), held.quantity.get()))
        .collect()
}

fn mode_of_free_items(game: &mut Game) {
    let free = game_content::modes::ModeRules {
        free_items: true,
        ..Default::default()
    };
    let player = game.player;
    crate::test_support::live_by(&mut game.app, player, free);
}

/// What the table gives for the tool in hand lies where it stands, once: its coat is to grow again. The tool is worn.
#[test]
fn what_a_rule_gives_lies_where_the_creature_stands() {
    let mut game = game("ewe", &[(SHEARS, 1)], SHEARS);
    for _ in 0..3 {
        game.press(game.item(SHEARS), game.sheep);
    }
    assert_eq!((lies(&game, STICK), game.refused()), (1, 0));
    let coat = gauge((game.creatures(), &game.shipped.kinds), game.sheep, COAT);
    assert_eq!(coat, Some(0));
    let inventory = game.app.world().get::<Inventory>(game.player).unwrap();
    assert_eq!(inventory.get(0).unwrap().wear, 1, "worn by one use");
    // Seen so once it thought.
    for _ in 0..12 {
        game.lives();
    }
    assert_eq!(game.creatures().all[&game.sheep].mark, Mark::Is(Some(0)));
}

/// What the tool carries has the entry that says so give as much again, with its last use too.
#[test]
fn an_improved_tool_has_the_creature_give_more() {
    let mut game = game("ewe", &[(SHEARS, 1)], SHEARS);
    let file = format!(r#"(on: ["{SHEARS}"], changes: [amount_given(first: 100, each: 100)])"#);
    improving(game.app.world_mut(), &[("more.ron", &file)]);
    let asked = ("mossholm_survival:more", None);
    improve(game.app.world_mut(), game.player, 0, asked).unwrap();
    game.press(game.item(SHEARS), game.sheep);
    assert_eq!((lies(&game, STICK), game.refused()), (2, 0));
}

/// A table that gives nothing for that tool is no refusal: the coat is gone all the same.
#[test]
fn a_table_may_give_nothing() {
    let mut game = game("ewe", &[(SHEARS, 1)], BOWL);
    game.press(game.item(SHEARS), game.sheep);
    assert_eq!((lies(&game, STICK), game.refused()), (0, 0));
    let coat = gauge((game.creatures(), &game.shipped.kinds), game.sheep, COAT);
    assert_eq!(coat, Some(0));
}

/// Free items cost nothing and leave nothing, and what is given is.
#[test]
fn in_a_mode_of_free_items_nothing_is_paid() {
    let mut cut = game("ewe", &[(SHEARS, 1)], SHEARS);
    mode_of_free_items(&mut cut);
    cut.press(cut.item(SHEARS), cut.sheep);
    assert_eq!(lies(&cut, STICK), 1);
    let inventory = cut.app.world().get::<Inventory>(cut.player).unwrap();
    assert_eq!(inventory.get(0).unwrap().wear, 0);

    let mut filled = game("ewe", &[(BOWL, 2)], SHEARS);
    mode_of_free_items(&mut filled);
    filled.press(filled.item(BOWL), filled.sheep);
    assert_eq!(carries(&filled), [(BOWL.to_owned(), 2)]);
    assert_eq!(lies(&filled, STEW), 0);
}

/// The full one comes in hand when the last empty one goes, beside the others of a stack, and lies on the ground where
/// there is no room, or no id left, for it: never lost, never two.
#[test]
fn what_is_left_in_place_of_what_goes_is_never_lost() {
    let one = |name: &str| (name.to_owned(), 1);
    let ids = || crate::inventory::ItemIds::of(1000..2000);
    let mut last = game("ewe", &[(BOWL, 1)], SHEARS);
    last.app.insert_resource(ids());
    last.press(last.item(BOWL), last.sheep);
    assert_eq!((carries(&last), lies(&last, STEW)), (vec![one(STEW)], 0));

    let mut several = game("ewe", &[(BOWL, 2)], SHEARS);
    several.app.insert_resource(ids());
    several.press(several.item(BOWL), several.sheep);
    assert_eq!(carries(&several), [one(BOWL), one(STEW)]);
    assert_eq!(lies(&several, STEW), 0);

    let mut full = game("ewe", &[(BOWL, 2)], SHEARS);
    full.app.insert_resource(ids());
    full.app.insert_resource(InventoryLimits {
        slots: 1,
        ..InventoryLimits::default()
    });
    full.press(full.item(BOWL), full.sheep);
    assert_eq!((carries(&full), lies(&full, STEW)), (vec![one(BOWL)], 1));

    // No id is left at all.
    let mut without = game("ewe", &[(BOWL, 2)], SHEARS);
    without
        .app
        .insert_resource(crate::inventory::ItemIds::of(1..1));
    without.press(without.item(BOWL), without.sheep);
    assert_eq!(
        (carries(&without), lies(&without, STEW)),
        (vec![one(BOWL)], 1)
    );
}

/// It is another from that press on, with what both have; without room for its new body, nothing is done nor spent.
#[test]
fn one_becomes_another_where_it_has_room() {
    let mut game = game("ewe", &[(STICK, 10)], SHEARS);
    let stone = game.shipped.stone();
    // Over the smaller of the two bodies, in the larger one.
    let bodies = &game.shipped.bodies;
    let height = |kind: &str| {
        let kind = game.shipped.kinds.named(kind).unwrap();
        let kind = game.shipped.kinds.get(kind).unwrap();
        bodies.of(Some(&kind.body_in(Default::default()))).height
    };
    let (small, large) = (height("ewe"), height("big"));
    let over = (small + game_voxel::SUB_BLOCK_UNITS - 1) / game_voxel::SUB_BLOCK_UNITS;
    assert!(large > over * game_voxel::SUB_BLOCK_UNITS, "a larger one");
    let ceiling = BlockPos::new(0, over, 0);
    let set = |game: &mut Game, block| {
        let mut world = game
            .app
            .world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap();
        world.set_block(ceiling, block);
    };
    set(&mut game, stone);
    game.press(game.item(STICK), game.sheep);
    assert_eq!(
        (carries(&game), game.refused()),
        (vec![(STICK.to_owned(), 10)], 1)
    );
    assert!(game.creatures().get(game.sheep).is_some());

    set(&mut game, BlockId::AIR);
    game.press(game.item(STICK), game.sheep);
    assert_eq!(
        (carries(&game), game.refused()),
        (vec![(STICK.to_owned(), 9)], 1)
    );
    assert!(game.creatures().get(game.sheep).is_none());
    let creatures = game.creatures();
    let (id, creature) = creatures.all.first_key_value().unwrap();
    assert_eq!(creatures.all.len(), 1);
    let kind = game.shipped.kinds.get(creature.kind).unwrap();
    assert_eq!(kind.name.as_str(), "mossholm_survival:big");
    assert_eq!(
        gauge((creatures, &game.shipped.kinds), *id, COAT),
        Some(100_000)
    );
    assert_eq!(creature.mark, Mark::Is(None), "known at once");
    // Its client was not told of the new one yet.
    let id = *id;
    game.press(game.item(STICK), id);
    assert_eq!(game.refused(), 2);
}

/// One that only passed is kept once it became another.
#[test]
fn one_that_passed_stays_as_another() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.kinds.named("ewe").unwrap();
    let comes = super::super::Comes {
        feet: feet(0, 0, 0),
        yaw: 0,
        passing: Some(Passing::new(8.0, 10)),
    };
    let kind = (id, shipped.kinds.get(id).unwrap());
    let land = shipped.land(&world);
    let ewe = creatures.make_as(kind, comes, land, 100).unwrap();
    let big = shipped.kinds.named("big").unwrap();
    creatures.turns(ewe, (big, 0), &shipped.kinds, (land, MORNING));
    assert!(creatures.passing.is_empty());
    let (&id, creature) = creatures.all.first_key_value().unwrap();
    assert!(creature.row.is_some());
    let chunk = creature.chunk;
    assert!(creatures.write(id, chunk, &shipped.kinds).is_some());
}

/// Each time it is fed it is so much older: it grows before its time.
#[test]
fn one_that_is_fed_grows_sooner() {
    let mut game = game("lamb", &[(STICK, 10)], SHEARS);
    // At 1000 ticks of the world's clock, it is as old as it is there.
    let kinds = game.shipped.kinds.clone();
    let (shipped, world) = (&game.shipped, field());
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(1000));
    let lamb = shipped.put(&mut creatures, &world, "lamb", 0, 0);
    let is_young = |creatures: &mut Creatures, clock| {
        creatures.clock = clock;
        creatures.grows(lamb, &kinds, (shipped.land(&world), MORNING));
        creatures.get(lamb).is_some()
    };
    assert!(is_young(&mut creatures, 1000 + 299));
    game.sheep = lamb;
    let link = game.link;
    game.app.insert_main(creatures);
    let known = crate::creatures::KnownCreatures::of([lamb]);
    game.app.world_mut().entity_mut(link).insert(known);
    game.press(game.item(STICK), lamb);
    assert_eq!(game.refused(), 0);
    let mut creatures = game.app.world_mut().main_state_mut::<Creatures>().unwrap();
    let row = creatures.all[&lamb].row.unwrap();
    assert_eq!((row.became, row.sooner), (1000, 120));
    let (shipped, world) = (&game.shipped, field());
    let land = shipped.land(&world);
    creatures.clock = 1000 + 179;
    creatures.grows(lamb, &kinds, (land, MORNING));
    assert!(creatures.get(lamb).is_some());
    creatures.clock = 1000 + 180;
    creatures.grows(lamb, &kinds, (land, MORNING));
    assert!(creatures.get(lamb).is_none());
}

/// In a world younger than what it is fed for, it is so much older all the same; and what it becomes starts anew.
#[test]
fn one_that_is_fed_in_a_new_world_grows_sooner_too() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(0));
    let lamb = shipped.put(&mut creatures, &world, "lamb", 0, 0);
    let player = game_protocol::PlayerId::new(1).unwrap();
    let there = (shipped.land(&world), MORNING);
    creatures.touched((lamb, 0), (player, Tool::default()), &shipped.kinds, there);
    creatures.clock = 179;
    creatures.grows(lamb, &shipped.kinds, there);
    assert!(creatures.get(lamb).is_some());
    creatures.clock = 180;
    creatures.grows(lamb, &shipped.kinds, there);
    let grown = creatures.all.values().next().unwrap();
    assert_eq!(shipped.kinds.named("ewe"), Some(grown.kind));
    let row = grown.row.unwrap();
    assert_eq!((row.became, row.sooner), (180, 0));
}

fn lay(creatures: &mut Creatures, kinds: &Kinds, there: (&Shipped, &VoxelWorld), ticks: u32) {
    for _ in 0..ticks {
        creatures.tick(
            kinds,
            there.0.land(there.1),
            MORNING,
            &mut TickShare::of(100),
        );
    }
}

/// A deed leaves something once, for the gauge it was paid with, which is saved in the same frame; and nothing is lost
/// while the saves take nothing.
#[test]
fn a_deed_leaves_what_a_table_gives() {
    // Nobody has anything in hand: what asks for a tool gives nothing.
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "layer", 2, 2);
    lay(&mut creatures, &shipped.kinds, (&shipped, &world), 300);
    let given = Yield {
        cell: BlockPos::new(2, 0, 2),
        what: Yields::Table(TABLE.into(), Tool::default(), 1000),
    };
    assert_eq!(creatures.yields, [given]);
    let egg = "mossholm_survival:egg";
    assert_eq!(gauge((&creatures, &shipped.kinds), id, egg), Some(0));

    creatures.yields = vec![Yield {
        cell: BlockPos::new(2, 0, 2),
        what: Yields::One(shipped.items.id_of(STICK).unwrap()),
    }];
    let mut saves = ChunkSaves::default();
    saves.halt("a test");
    let mut app = App::new();
    app.insert_main(creatures)
        .insert_resource(saves)
        .init_main::<OwedGives>()
        .add_systems(Update, leave_yields);
    let owed = |app: &App| {
        let owed = app.world().main_state::<OwedGives>().unwrap();
        owed.owed_in(ChunkPos::new(0, 0, 0)).values().sum::<u32>()
    };
    app.update();
    assert_eq!(owed(&app), 0);
    app.insert_resource(ChunkSaves::default());
    app.update();
    app.update();
    assert_eq!(owed(&app), 1);
}

/// While the saves take nothing no deed that leaves something begins: its gauge would be saved, and not what it left.
#[test]
fn nothing_is_laid_while_the_saves_take_nothing() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "layer", 2, 2);
    let mut over = MORNING;
    over.keeps = false;
    for _ in 0..300 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            over,
            &mut TickShare::of(100),
        );
    }
    let egg = "mossholm_survival:egg";
    assert_eq!(gauge((&creatures, &shipped.kinds), id, egg), Some(100_000));
    assert!(creatures.yields.is_empty());
    // It lays as soon as they do.
    lay(&mut creatures, &shipped.kinds, (&shipped, &world), 300);
    assert_eq!(gauge((&creatures, &shipped.kinds), id, egg), Some(0));
    assert_eq!(creatures.yields.len(), 1);
}

/// What waits for the saves is bounded, but for what a player paid for.
#[test]
fn what_waits_is_bounded() {
    let mut creatures = Creatures::default();
    let cell = BlockPos::new(0, 0, 0);
    for _ in 0..2 * MOST_WAITING {
        creatures.leaves_there(cell, Yields::Table(TABLE.into(), Tool::default(), 1000));
    }
    assert_eq!(creatures.yields.len(), MOST_WAITING);
    creatures.leaves_there(cell, Yields::One(ItemTypeId(1)));
    assert_eq!(creatures.yields.len(), MOST_WAITING + 1);
}

/// Its player far from it, nothing is done: as any use.
#[test]
fn what_is_out_of_reach_gives_nothing() {
    let mut game = game("ewe", &[(SHEARS, 1)], SHEARS);
    let far = SimPos(feet(9, 0, 0));
    game.app.world_mut().entity_mut(game.player).insert(far);
    game.press(game.item(SHEARS), game.sheep);
    assert_eq!((lies(&game, STICK), game.refused()), (0, 1));
}
