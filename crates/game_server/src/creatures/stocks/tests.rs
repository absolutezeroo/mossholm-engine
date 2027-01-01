//! What a region lacks since some died there, how time makes it up, and who comes in their place.

use game_persistence::CreatureIndex;

use super::super::spawns::tests::{Game, NOON, places};
use super::super::tests::shipped_with;
use super::*;
use crate::world::WorldClock;

/// Around the player at every second, on the whole field, whose four quarters are four regions.
const COMES: &str =
    "over_time: (every_s: 1, most_near: 9, near: 128, away: (16, 40), group: (3, 3))";
const HERE: BlockPos = BlockPos::new(10, 0, 10);

fn game(population: &str) -> Game {
    Game::new(&format!(
        "with_land: (one_in: 1), {COMES}, population: ({population})"
    ))
}

fn statue(game: &Game) -> KindId {
    game.shipped.kinds.named("statue").unwrap()
}

/// `count` of them die at `at`, those that stay or those that leave.
fn die(game: &Game, creatures: &mut Creatures, at: BlockPos, count: u32) {
    let stays = game.spawns.rules[0].population.unwrap().stay;
    for _ in 0..count {
        let who = ((statue(game), stays), at);
        creatures.is_missed(who, &game.spawns, BlockBiomes::default());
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

/// Whoever its file has with the kind comes in the place of the dead too, but for the young.
#[test]
fn those_with_the_kind_come_in_the_place_of_the_dead_too() {
    let files = [
        ("statue.ron", r#"(body: "hen")"#),
        ("mate.ron", r#"(based_on: "statue")"#),
        (
            "chick.ron",
            r#"(based_on: "statue", grows: (into: "statue", after_s: 9))"#,
        ),
    ];
    let says = format!(
        r#"(creature: "statue", with_land: (one_in: 1), {COMES}, population: (most: 9, back_s: 1),
            with: [(creature: "mate", count: (1, 1)), (creature: "chick", count: (9, 9))])"#
    );
    let game = Game::of(shipped_with(&files, &[("some.ron", &says)]));
    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 9);
    // The first must come from beside: no time is said for it.
    assert_eq!(live(&game, &mut creatures, HERE), 0.0);
    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 8);
    creatures.clock += seconds(10);
    game.time(&mut creatures, (0, NOON), 240);
    let count = |name: &str| {
        let kind = game.shipped.kinds.named(name);
        let all = creatures.all.values();
        all.filter(|it| Some(it.kind) == kind).count()
    };
    let (own, mates) = (count("statue"), count("mate"));
    assert_eq!((own + mates, count("chick")), (8, 0));
    assert!(own > 0 && mates > 0, "{own} and {mates}");
}

/// One that dies where none of its files holds is missed all the same, and one of a file that leaves by no file of those
/// that stay.
#[test]
fn one_is_missed_wherever_it_dies() {
    let says = |file: &str| format!(r#"(creature: "statue", {COMES}, {file})"#);
    let (plains, night) = (
        says(
            r#"with_land: (one_in: 1), where: (biomes: ["core:plains"]), population: (most: 5, back_s: 9)"#,
        ),
        says("leaves: (beyond: 100), population: (most: 7, back_s: 9)"),
    );
    let files = [("statue.ron", r#"(body: "hen")"#)];
    let spawns = [("a.ron", plains.as_str()), ("b.ron", night.as_str())];
    let game = Game::of(shipped_with(&files, &spawns));
    let mut creatures = Creatures::default();
    let kind = statue(&game);
    // No biome is that of the plains here.
    for (stays, times) in [(true, 1), (false, 2)] {
        for _ in 0..times {
            creatures.is_missed(((kind, stays), HERE), &game.spawns, BlockBiomes::default());
        }
    }
    let rows = creatures.kept.lacks.take_changed();
    let rows: Vec<_> = (rows.iter())
        .map(|row| (row.spawn.as_str(), row.lack, row.gone))
        .collect();
    assert_eq!(
        rows,
        [
            ("mossholm_survival:a", 1000, 1),
            ("mossholm_survival:b", 2000, 0)
        ]
    );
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

    // One more than there should be dies in the empty region: the first comes no later for it.
    let mut creatures = Creatures::default();
    die(&game, &mut creatures, HERE, 2);
    creatures.clock += seconds(40);
    die(&game, &mut creatures, HERE, 1);
    creatures.clock += seconds(10);
    assert_eq!(live(&game, &mut creatures, HERE), 1.0);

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
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(1000));
    die(&game, &mut creatures, HERE, 2);
    let rows = creatures.kept.lacks.take_changed();
    let row = LandLack {
        spawn: "mossholm_survival:some".to_owned(),
        region: ColumnKey::main(0, 0).unwrap(),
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
