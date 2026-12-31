//! What a region lacks since some died there, how time makes it up, and who comes in their place.

use game_persistence::CreatureIndex;

use super::super::spawns::tests::{Game, NOON, places};
use super::*;
use crate::world::WorldClock;

/// Around the player at every second, on the whole field, whose four quarters are four regions.
const COMES: &str =
    "over_time: (every_s: 1, most_near: 9, near: 128, away: (16, 40), group: (3, 3))";
const HERE: BlockPos = BlockPos::new(10, 0, 10);

fn game(population: &str) -> Game {
    Game::new(&format!("{COMES}, population: ({population})"))
}

fn statue(game: &Game) -> KindId {
    game.shipped.kinds.named("statue").unwrap()
}

/// `count` of them die at `at`.
fn die(game: &Game, creatures: &mut Creatures, at: BlockPos, count: u32) {
    for _ in 0..count {
        creatures.is_missed((statue(game), at), &game.spawns, BlockBiomes::default());
    }
}

fn stock(game: &Game, creatures: &mut Creatures, at: BlockPos) -> RegionStock {
    let kind = statue(game);
    (creatures.region_stock((kind, at), &game.spawns, BlockBiomes::default(), None)).unwrap()
}

fn live(game: &Game, creatures: &mut Creatures, at: BlockPos) -> f32 {
    stock(game, creatures, at).live
}

fn seconds(s: u64) -> u64 {
    s * u64::from(TICK_HZ)
}

/// Those that stay come in the place of one that died, once time made up for it, in its region and no more of them.
#[test]
fn one_comes_in_the_place_of_one_that_died() {
    let game = game("most: 5, back_s: 100");
    let mut creatures = Creatures::default();
    game.time(&mut creatures, (0, NOON), 60);
    assert_eq!(places(&creatures), [], "none died");

    die(&game, &mut creatures, HERE, 2);
    let there = RegionStock {
        live: 3.0,
        most: 5,
        to_come: 0,
    };
    assert_eq!(stock(&game, &mut creatures, HERE), there);
    game.time(&mut creatures, (0, NOON), 60);
    assert_eq!(places(&creatures), [], "not made up for yet");

    for count in [1, 2] {
        creatures.clock += seconds(100);
        assert_eq!(stock(&game, &mut creatures, HERE).to_come, 1);
        game.time(&mut creatures, (0, NOON), 120);
        let there = places(&creatures);
        assert_eq!(there.len(), count, "a group of three has no room");
        assert!(there.iter().all(|at| at.x >= 0 && at.z >= 0), "{there:?}");
    }
    creatures.clock += seconds(10_000);
    game.time(&mut creatures, (0, NOON), 60);
    assert_eq!(places(&creatures).len(), 2);
    assert_eq!(creatures.kept.lacks.of.values().flatten().count(), 0);
}

/// Those that come with others take a place too.
#[test]
fn those_that_come_with_one_are_of_the_count() {
    let game = Game::new(&format!(
        r#"{COMES}, population: (most: 5, back_s: 1), with: [(creature: "statue", count: (4, 4))]"#
    ));
    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 2);
    creatures.clock += seconds(10);
    game.time(&mut creatures, (0, NOON), 120);
    assert_eq!(places(&creatures).len(), 2);
}

/// An empty region has its first from one beside, if they live there; a region alone in having none waits for them, and
/// one whose file says no such time is empty for good.
#[test]
fn an_empty_region_is_filled_from_beside() {
    let game = game("most: 2, back_s: 10, from_beside_s: 50");
    let mut creatures = Creatures::default();
    // More than there are.
    die(&game, &mut creatures, HERE, 9);
    for (s, there) in [(0, 0.0), (49, 0.0), (1, 1.0), (5, 1.5), (5, 2.0)] {
        creatures.clock += seconds(s);
        assert_eq!(live(&game, &mut creatures, HERE), there);
    }
    assert_eq!(stock(&game, &mut creatures, HERE).to_come, 2);

    // As far as is looked, and one more: each is filled after the one beside it, from the edge.
    let regions = |far: i32| {
        (-far..=far)
            .flat_map(move |x| (-far..=far).map(move |z| (x, z)))
            .filter(move |(x, z)| x.abs() + z.abs() <= far)
    };
    for (far, there) in [(3, 2.0), (4, 0.0)] {
        let mut creatures = Creatures::default();
        for (x, z) in regions(far) {
            let at = BlockPos::new(HERE.x + 256 * x, 0, HERE.z + 256 * z);
            die(&game, &mut creatures, at, 2);
        }
        creatures.clock += seconds(49);
        assert_eq!(live(&game, &mut creatures, HERE), 0.0);
        creatures.clock += seconds(1000);
        assert_eq!(live(&game, &mut creatures, HERE), there, "{far}");
    }

    let game = self::game("most: 2, back_s: 10");
    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 2);
    creatures.clock += seconds(100_000);
    assert_eq!(live(&game, &mut creatures, HERE), 0.0);
    assert_eq!(live(&game, &mut creatures, BlockPos::new(-10, 0, 10)), 2.0);
}

/// Of those that leave, fewer come where some died, and the same as ever where none did.
#[test]
fn those_that_leave_come_as_they_are_left() {
    let leaves = "leaves: (beyond: 100)";
    let game = Game::new(&format!(
        "{COMES}, {leaves}, population: (most: 4, back_s: 100)"
    ));
    let come = |creatures: &mut Creatures| {
        game.time(creatures, (0, NOON), 60);
        places(creatures)
    };
    let free = Game::new(&format!("{COMES}, {leaves}"));
    let mut uncounted = Creatures::default();
    free.time(&mut uncounted, (0, NOON), 60);
    assert_eq!(come(&mut Creatures::default()), places(&uncounted));

    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 4);
    let there = come(&mut creatures);
    // Those of a group are within four blocks of its first, which is counted.
    assert!(!there.is_empty() && there.iter().all(|at| at.x < 4 || at.z < 4));
    let stock = stock(&game, &mut creatures, HERE);
    assert_eq!((stock.live, stock.to_come), (0.0, 0));
    // The half of them: about half as often.
    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 2);
    let rule = &game.spawns.rules[0];
    let region = creatures.region_of(rule, HERE).unwrap();
    let mut draws = Draws::new(7);
    let come = (0..1000)
        .filter(|_| creatures.may_come(rule, region, &mut draws) > 0)
        .count();
    assert!((400..600).contains(&come), "{come}");
}

/// Another server goes on from what was saved; what is whole again is saved as nothing.
#[test]
fn what_is_missing_is_kept_with_the_world() {
    let game = game("most: 5, back_s: 100");
    let mut creatures = Creatures::default();
    creatures.clock = 1000;
    die(&game, &mut creatures, HERE, 2);
    let rows = creatures.kept.lacks.take_changed();
    let row = LandLack {
        spawn: "mossholm_survival:some".to_owned(),
        region: ColumnKey::of(0, 0).unwrap(),
        lack: 2000,
        gone: 2,
        since: 1000,
    };
    assert_eq!(rows, std::slice::from_ref(&row));
    assert_eq!(creatures.kept.lacks.take_changed(), []);

    let index = CreatureIndex {
        lacks: rows,
        ..CreatureIndex::default()
    };
    let mut again = Creatures::stored_as(index, WorldClock::at(1000 + seconds(50)));
    assert_eq!(live(&game, &mut again, HERE), 3.5);
    // Asked with a count: so many are missing from now on.
    let asked = (statue(&game), HERE);
    let set = |creatures: &mut Creatures, missing| {
        let biomes = BlockBiomes::default();
        (creatures.region_stock(asked, &game.spawns, biomes, Some(missing))).unwrap()
    };
    assert_eq!(set(&mut again, 900).live, 0.0, "all of them at most");
    assert_eq!(set(&mut again, 0).live, 5.0);
    let none = LandLack {
        lack: 0,
        gone: 0,
        since: 0,
        ..row
    };
    assert_eq!(again.kept.lacks.take_changed(), [none]);
}
