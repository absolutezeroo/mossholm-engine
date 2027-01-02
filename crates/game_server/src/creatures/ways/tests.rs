//! The searches on their threads: what they read, how many there are, and who hears of them.

use crate::creatures::TickShare;
use crate::realm::{MainState as _, RealmBlocks};
use bevy::ecs::system::RunSystemOnce as _;
use game_voxel::{BlockId, BlockPos};

use super::super::Land;
use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;
use game_persistence::RealmId;

/// A creature that wants what is behind a wall.
const SEEKER: &str = r#"(body: "cow", does: [(name: "seek",
    do: go_to(blocks: ["mossholm_survival:dirt"], within: 6))])"#;

/// `count` of them, each with its wall, that all asked for a way.
fn asking(count: i32, limits: CreatureLimits) -> (World, Vec<CreatureId>) {
    let (shipped, land, creatures, ids) = that_asked(count);
    let mut world = World::new();
    world.insert_main(RealmBlocks(land));
    world.insert_resource(Blocks(shipped.blocks));
    world.insert_resource(shipped.bodies);
    world.insert_resource(shipped.kinds);
    world.insert_resource(limits);
    world.insert_main(creatures);
    world.init_resource::<WorkPlaces>();
    world.init_resource::<Ways>();
    (world, ids)
}

/// `count` of them on their land, each with its wall, that all asked for a way.
fn that_asked(count: i32) -> (Shipped, VoxelWorld, Creatures, Vec<CreatureId>) {
    let shipped = shipped_and(&[("one.ron", SEEKER)]);
    let mut land = field();
    let dirt = shipped.blocks.id_of("mossholm_survival:dirt").unwrap();
    let mut creatures = Creatures::default();
    let mut ids = Vec::new();
    for place in 0..count {
        let z = 14 * place - 50;
        for (x, along) in (4..7).flat_map(|x| (-3..=3).map(move |along| (x, along))) {
            land.set_block(BlockPos::new(x, -1, z + along), dirt);
        }
        for (y, along) in (0..3).flat_map(|y| (-5..=5).map(move |along| (y, along))) {
            land.set_block(BlockPos::new(2, y, z + along), shipped.stone());
        }
        ids.push(shipped.put(&mut creatures, &land, "one", 0, z));
    }
    // One that finds none of its blocks tries again two seconds later.
    for _ in 0..300 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&land),
            MORNING,
            &mut TickShare::of(100),
        );
        if creatures.asks.len() == ids.len() {
            break;
        }
    }
    assert_eq!(creatures.asks.len(), ids.len());
    (shipped, land, creatures, ids)
}

/// Runs the system until no search is under way.
fn wait(world: &mut World) {
    while !world.resource::<Ways>().looked_for.is_empty() {
        std::thread::yield_now();
        world.run_system_once(look_for_ways).unwrap();
    }
}

#[test]
fn a_way_is_looked_for_aside_and_told_to_who_asked() {
    let (mut world, ids) = asking(1, CreatureLimits::default());
    let asked = *(world
        .main_state::<Creatures>()
        .unwrap()
        .asks
        .values()
        .next())
    .unwrap();
    let waits = |world: &World| {
        let creatures = world.main_state::<Creatures>().unwrap();
        let creature = creatures.get(ids[0]).unwrap();
        creature.mind.waits_for(asked.number)
    };
    world.run_system_once(look_for_ways).unwrap();
    assert!(waits(&world), "nobody waited for it in the tick");
    wait(&mut world);
    assert!(!waits(&world));
    let land = Land {
        world: world.main_state::<RealmBlocks>().unwrap(),
        blocks: world.resource::<Blocks>(),
        bodies: world.resource::<Bodies>(),
    };
    let kinds = world.resource::<Kinds>();
    let creatures = world.main_state::<Creatures>().unwrap();
    let told = creatures.why(ids[0], kinds, land, MORNING).unwrap();
    assert!(told[0].contains("goes round by"), "{told:?}");
}

#[test]
fn so_many_begin_in_a_tick_the_others_wait() {
    let limits = CreatureLimits {
        ways_per_tick: 2,
        ..CreatureLimits::default()
    };
    let (mut world, _) = asking(5, limits);
    world.run_system_once(look_for_ways).unwrap();
    assert_eq!(world.main_state::<Creatures>().unwrap().asks.len(), 3);
    assert_eq!(world.resource::<Ways>().looked_for.len(), 2);
    wait(&mut world);
    assert!(world.main_state::<Creatures>().unwrap().asks.is_empty());
}

/// The chunk of `id` leaves the memory.
fn leave(world: &mut World, id: CreatureId) {
    let mut creatures = world.take_main::<Creatures>();
    let chunk = creatures.get(id).unwrap().chunk;
    creatures.unload(chunk, world.resource::<Kinds>());
    world.insert_main(creatures);
}

/// One that went with its chunk is not looked for, nor told.
#[test]
fn one_that_is_gone_asks_nothing_more() {
    let (mut world, ids) = asking(3, CreatureLimits::default());
    leave(&mut world, ids[0]);
    let (left, _) = world.main_state::<Creatures>().unwrap().counts();
    assert!(left > 0);
    world.run_system_once(look_for_ways).unwrap();
    assert_eq!(world.resource::<Ways>().looked_for.len(), left);
    leave(&mut world, ids[2]);
    wait(&mut world);
    assert_eq!(world.main_state::<Creatures>().unwrap().counts(), (0, 0));
}

/// A search sees the world as it was when it began.
#[test]
fn a_snapshot_has_the_chunks_asked_for_and_does_not_change() {
    let mut world = field();
    let cell = BlockPos::new(3, -1, 3);
    let was = world.block(cell);
    let (low, high) = (ChunkPos::new(-1, -1, 0), ChunkPos::new(0, 5, 0));
    let part = snapshot(&world, (low, high));
    world.set_block(cell, BlockId::AIR);
    assert_eq!(part.block(cell), was);
    assert_eq!(part.len(), 4);
    assert_eq!(part.block(feet(0, 0, 40).block()), None);
}

/// As many creatures of the same numbers in two realms: each realm has its turn, and each creature its own answer.
#[test]
fn the_creatures_of_two_realms_ask_in_turn_and_each_hears_of_its_own() {
    let limits = CreatureLimits {
        ways_per_tick: 2,
        ..CreatureLimits::default()
    };
    let (mut world, ids) = asking(3, limits);
    let (_, land, creatures, others) = that_asked(3);
    assert_eq!(ids, others, "the same numbers");
    let number_of = |id| {
        (creatures.asks.iter()).find_map(|(&(_, of), asked)| (of == id).then_some(asked.number))
    };
    let numbers: Vec<u32> = ids.iter().map(|&id| number_of(id).unwrap()).collect();
    let number = RealmId::new(3).unwrap();
    let other = crate::realm::open_realm(&mut world, number);
    world
        .entity_mut(other)
        .insert((RealmBlocks(land), creatures));

    world.run_system_once(look_for_ways).unwrap();
    let begun: Vec<RealmId> = (world.resource::<Ways>().looked_for.keys())
        .map(|&(realm, _)| realm)
        .collect();
    assert_eq!(
        begun,
        [RealmId::MAIN, number],
        "two a tick, one of each realm"
    );
    assert_eq!(world.get::<Creatures>(other).unwrap().asks.len(), 2);

    wait(&mut world);
    for creatures in [
        world.main_state::<Creatures>().unwrap(),
        world.get::<Creatures>(other).unwrap(),
    ] {
        assert!(creatures.asks.is_empty());
        for (&id, &number) in ids.iter().zip(&numbers) {
            let creature = creatures.get(id).unwrap();
            assert!(!creature.mind.waits_for(number), "{id:?} heard nothing");
        }
    }
}
