//! What differs from one creature to another: how it is drawn, what it multiplies, and that it lasts.

use std::collections::BTreeSet;

use game_persistence::CreatureIndex;
use game_protocol::CreatureId;
use game_sim::TICK_HZ;

use super::super::tests::{MORNING, Shipped, field, gauge, shipped_and};
use super::super::yields::Yields;
use super::*;
use crate::creatures::Creatures;
use crate::creatures::TickShare;
use crate::world::WorldClock;

const FILE: &str = r#"(body: "cow", senses: (smells: 30),
    gauges: {
        "fear": (max: 1000, start: 0),
        "coat": (max: 1000, start: 0, changes: [(each_s: 10)]),
    },
    feels: [(of: one_of(["wolf"]), gauge: "fear", within: 30, at_once: 100)],
    does: [(name: "wait", do: stand(s: 1000)), (name: "lay", asked: true, told: true, do: gives("clip"))],
    grows: (into: "old", after_s: 100),
    traits: {
        "fleecy": (from: 0.5, to: 2, moves: gives),
        "hardy": (from: 0.5, to: 2, moves: needs("coat")),
        "timid": (from: 0.5, to: 2, moves: feels("fear")),
    })"#;
const OLD: &str = r#"(based_on: "ewe", without: ["grows", "traits.fleecy"])"#;

fn kinds() -> Shipped {
    let wolf = r#"(body: "wolf")"#;
    shipped_and(&[("ewe.ron", FILE), ("old.ron", OLD), ("wolf.ron", wolf)])
}

fn born(values: [i32; 3]) -> Vec<StoredTrait> {
    let names = ["fleecy", "hardy", "timid"];
    (names.iter().zip(values))
        .map(|(name, value)| StoredTrait {
            name: (*name).to_owned(),
            value,
        })
        .collect()
}

/// One with these traits, and what it has of `name` after ten seconds.
fn after_ten_seconds(values: [i32; 3], name: &str) -> i32 {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "ewe", 0, 0);
    let now = creatures.now;
    let kind = shipped.kinds.get(shipped.kinds.named("ewe").unwrap());
    let one = creatures.all.get_mut(&id).unwrap();
    one.born_with(kind.unwrap(), born(values), (id, now));
    shipped.put(&mut creatures, &world, "wolf", 3, 0);
    for _ in 0..10 * TICK_HZ {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    let name = format!("mossholm_survival:{name}");
    gauge((&creatures, &shipped.kinds), id, &name).unwrap()
}

#[test]
fn a_trait_multiplies_what_it_moves() {
    for (times, share) in [(500, 0.5), (1000, 1.0), (2000, 2.0)] {
        let fear = after_ten_seconds([1000, 1000, times], "fear");
        assert_eq!(fear, (100_000.0 * share) as i32);
        let coat = after_ten_seconds([1000, times, 1000], "coat");
        let off = (coat - (100_000.0 * share) as i32).abs();
        assert!(off < 1500, "{coat} at {times}");
    }
}

/// What a rule or a deed gives is told with how much of it: the tables are drawn later.
#[test]
fn a_trait_says_how_much_is_given() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "ewe", 0, 0);
    let kind = shipped.kinds.get(shipped.kinds.named("ewe").unwrap());
    let kind = kind.unwrap();
    let one = creatures.all.get_mut(&id).unwrap();
    one.born_with(kind, born([1700, 1000, 1000]), (id, 0));
    let lay = kind.rules.does.iter().position(|deed| &*deed.name == "lay");
    one.mind.request(lay.unwrap(), (None, None), None, 0);
    for _ in 0..30 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    let [given] = &creatures.yields[..] else {
        panic!("{:?}", creatures.yields);
    };
    let table = "mossholm_survival:clip".into();
    assert_eq!(
        given.what,
        Yields::Table(table, crate::creatures::Tool::default(), 1700)
    );
}

/// Drawn from its number, the same each time, and all over what there may be.
#[test]
fn one_that_was_not_born_has_its_own() {
    let shipped = kinds();
    let kind = shipped.kinds.get(shipped.kinds.named("ewe").unwrap());
    let rules = &kind.unwrap().rules;
    let all: Vec<Vec<i32>> = (1..=400).map(|seed| worked(rules, &[], seed)).collect();
    assert_eq!(all[6], worked(rules, &[], 7));
    let firsts: BTreeSet<i32> = all.iter().map(|traits| traits[0]).collect();
    assert!(firsts.iter().all(|value| (500..=2000).contains(value)));
    assert!(firsts.first() < Some(&600) && firsts.last() > Some(&1900));
    assert!(all.iter().any(|traits| traits[0] != traits[1]));
    // One it was born with is as it was, within what its kind says now.
    let mut some = born([700, 1, 9000]);
    assert_eq!(worked(rules, &some, 7), [700, 500, 2000]);
    some.remove(0);
    assert_eq!(worked(rules, &some, 7)[0], all[6][0]);
}

/// They stay through its ages, those that one of them has no use for too, and through a save.
#[test]
fn what_one_was_born_with_lasts() {
    let (shipped, world) = (kinds(), field());
    let land = shipped.land(&world);
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(0));
    let id = shipped.put(&mut creatures, &world, "ewe", 0, 0);
    let kind = shipped.kinds.get(shipped.kinds.named("ewe").unwrap());
    let one = creatures.all.get_mut(&id).unwrap();
    one.born_with(kind.unwrap(), born([700, 800, 900]), (id, 0));
    one.row.as_mut().unwrap().coat = Some(77);
    creatures.clock = 100 * u64::from(TICK_HZ);
    creatures.grows(id, &shipped.kinds, (land, MORNING));
    let old: CreatureId = *creatures.all.keys().next().unwrap();
    assert_ne!(old, id);
    let one = &creatures.all[&old];
    assert_eq!(one.born, born([700, 800, 900]));
    assert_eq!(one.mind.traits(), [800, 900]);
    let chunk = one.chunk;
    let write = creatures.write(old, chunk, &shipped.kinds).unwrap();
    let (_, record) = write.now.unwrap();
    assert_eq!(record.traits, born([700, 800, 900]));
    assert_eq!(record.coat, Some(77));
}
