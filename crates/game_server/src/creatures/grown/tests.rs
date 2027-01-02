//! One that grows: when, into what, and what stays its own.

use game_persistence::{CreatureIndex, StoredTrust};
use game_protocol::PlayerId;
use game_voxel::{BlockId, BlockPos};

use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;
use crate::creatures::CreatureNews;
use crate::creatures::TickShare;
use crate::world::WorldClock;

/// A young one, half grown after ten seconds and grown after ten more.
const AGES: [(&str, &str); 3] = [
    (
        "big.ron",
        r#"(body: "cow", gauges: { "hunger": (max: 100, start: 60), "milk": (max: 100, start: 5) }, does: [(name: "s", do: stand(s: 1))])"#,
    ),
    (
        "half.ron",
        r#"(based_on: "big", without: ["gauges.milk"], grows: (into: "big", after_s: 10))"#,
    ),
    (
        "young.ron",
        r#"(based_on: "half", body: "hen", grows: (into: "half", after_s: 10))"#,
    ),
];

fn kinds_of(creatures: &Creatures, shipped: &Shipped) -> Vec<String> {
    (creatures.all.values())
        .map(|creature| shipped.kinds.get(creature.kind).unwrap())
        .map(|kind| kind.name.as_str().replace("mossholm_survival:", ""))
        .collect()
}

#[test]
fn one_grows_in_its_time_and_stays_itself() {
    let (shipped, world) = (shipped_and(&AGES), field());
    let land = shipped.land(&world);
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(100));
    let young = shipped.put(&mut creatures, &world, "young", 3, 4);
    let trusts = vec![StoredTrust {
        player: PlayerId::new(1).unwrap(),
        value: 9000,
        seen: 0,
    }];
    let creature = creatures.all.get_mut(&young).unwrap();
    creature.mind.remembers(trusts.clone(), None);
    let key = creature.row.unwrap().key;
    creatures.set_data(young, ("ns", Some(b"one"))).unwrap();

    creatures.clock = 100 + 299;
    creatures.grows(young, &shipped.kinds, (land, MORNING));
    assert_eq!(kinds_of(&creatures, &shipped), ["young"]);
    creatures.clock = 100 + 300;
    creatures.grows(young, &shipped.kinds, (land, MORNING));
    assert_eq!(kinds_of(&creatures, &shipped), ["half"]);

    let (&half, creature) = creatures.all.first_key_value().unwrap();
    assert_ne!(half, young, "another, for the clients");
    assert!(creatures.gone.contains(&young) && creatures.changed.contains(&half));
    let grown = |news: &CreatureNews| matches!(news, CreatureNews::Came(came) if (came.id, came.how) == (half, Came::Grown(young)));
    assert!(
        creatures.news.iter().any(grown),
        "the scripts know which it was"
    );
    assert_eq!(creature.state.pos, feet(3, 0, 4));
    assert_eq!(creature.mind.trusts(), trusts);
    let kept = creature.data.as_ref().unwrap();
    assert_eq!(kept.compartment("ns"), Some(&b"one"[..]));
    let row = creature.row.unwrap();
    assert_eq!((row.key, row.became), (key, 400));
    assert!(creature.thinks.is_some());
    // One place in each list, and one row to be written, that of the grown one.
    assert_eq!(
        creatures
            .chunks
            .values()
            .flat_map(|kinds| kinds.values())
            .flatten()
            .count(),
        1
    );
    let chunk = creature.chunk;
    let write = creatures.write(half, chunk, &shipped.kinds).unwrap();
    let (_, record) = write.now.unwrap();
    assert_eq!((write.key, &*record.kind), (key, "mossholm_survival:half"));
    assert!(creatures.write(young, chunk, &shipped.kinds).is_none());
}

/// With no room for its new body it stays what it is, where it is, whatever room is above, and grows once there is some.
#[test]
fn one_without_room_waits() {
    let (shipped, mut world) = (shipped_and(&AGES), field());
    let stone = shipped.stone();
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(0));
    let half = shipped.put(&mut creatures, &world, "young", 3, 4);
    for (x, z) in (0..7).flat_map(|x| (0..8).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 1, z), stone);
    }
    creatures.clock = 100_000;
    creatures.grows(half, &shipped.kinds, (shipped.land(&world), MORNING));
    assert_eq!(kinds_of(&creatures, &shipped), ["young"]);
    assert_eq!(creatures.all[&half].state.pos, feet(3, 0, 4));
    for (x, z) in (0..7).flat_map(|x| (0..8).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 1, z), BlockId::AIR);
    }
    creatures.grows(half, &shipped.kinds, (shipped.land(&world), MORNING));
    assert_eq!(kinds_of(&creatures, &shipped), ["half"]);
}

/// Away for long, it goes through its ages one after the other; what only the last has begins as its file says.
#[test]
fn one_that_was_away_grows_through_its_ages() {
    let (shipped, world) = (shipped_and(&AGES), field());
    let mut creatures = Creatures::stored_as(CreatureIndex::default(), WorldClock::at(0));
    shipped.put(&mut creatures, &world, "young", 3, 4);
    creatures.clock = 100_000;
    for _ in 0..30 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    assert_eq!(kinds_of(&creatures, &shipped), ["big"]);
    let creature = creatures.all.values().next().unwrap();
    assert_eq!(creature.row.unwrap().became, 600);
    let rules = &shipped.kinds.get(creature.kind).unwrap().rules;
    let gauges: Vec<i32> = (0..rules.measures.len())
        .map(|number| creature.mind.gauge(rules, number, creatures.now))
        .collect();
    // By their names: hunger, then milk.
    assert_eq!(gauges, [60_000, 5000]);
}
