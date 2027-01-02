//! What is written of creatures and when, and how they come back.

use game_persistence::StoredTrait;
use game_protocol::PlayerId;

use super::super::tests::{MORNING, Shipped, feet, field, gauge, shipped, shipped_and};
use super::*;
use crate::creatures::TickShare;
use crate::creatures::senses::Other;
use crate::creatures::statuses::tests::{SECOND, there as with_statuses, ticks};
use crate::creatures::{Came, Creature, CreatureNews, NotMade};
use crate::gauges::StatusKinds;
use crate::realm::open_realm;

const DAY: u64 = AWAY_AT_MOST;

fn key(number: i64) -> CreatureKey {
    CreatureKey::new(number).unwrap()
}

/// What is to be written by now, as its records.
fn written(
    creatures: &mut Creatures,
    shipped: &Shipped,
) -> Vec<(CreatureKey, ChunkPos, CreatureRecord)> {
    let writes = creatures.due(creatures.now, &shipped.kinds).into_iter();
    writes
        .map(|write| {
            let (chunk, record) = write.now.unwrap();
            (write.key, chunk.pos(), record)
        })
        .collect()
}

fn stored(rows: &[(CreatureKey, ChunkPos, CreatureRecord)]) -> StoredCreatures {
    StoredCreatures {
        creatures: (rows.iter())
            .map(|(key, _, record)| (*key, record.clone()))
            .collect(),
        left: 0,
    }
}

/// A server that opens a world at `clock` where `rows` are.
fn opened(rows: &[(CreatureKey, ChunkPos, CreatureRecord)], clock: u64) -> Creatures {
    let index = CreatureIndex {
        chunks: (rows.iter())
            .filter_map(|(_, chunk, _)| ChunkKey::main(*chunk))
            .collect(),
        last: rows.iter().map(|(key, ..)| key.get()).max().unwrap_or(0),
        ..CreatureIndex::default()
    };
    Creatures::stored_as(index, WorldClock::at(clock))
}

fn hunger(creatures: &Creatures, shipped: &Shipped, id: CreatureId) -> i32 {
    let creature = &creatures.all[&id];
    let rules = &shipped.kinds.get(creature.kind).unwrap().rules;
    let number = (rules.measures.iter())
        .position(|(name, _)| name.ends_with(":hunger"))
        .unwrap();
    creature.mind.gauge(rules, number, creatures.now)
}

#[test]
fn one_comes_back_where_it_was_with_what_time_did_to_it() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 5000);
    let id = shipped.put(&mut creatures, &world, "cow", 3, 4);
    let trusts = [game_persistence::StoredTrust {
        player: game_protocol::PlayerId::new(1).unwrap(),
        value: 12_000,
        seen: 4000,
    }];
    let cow = creatures.all.get_mut(&id).unwrap();
    cow.input.yaw = 777;
    cow.mind.remembers(trusts.to_vec(), None);
    let rows = written(&mut creatures, &shipped);
    let [(first, chunk, record)] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert_eq!((*first, *chunk), (key(1), ChunkPos::new(0, 0, 0)));
    assert_eq!((record.at, record.yaw), (feet(3, 0, 4), 777));
    assert_eq!((record.born, record.saved), (5000, 5000));
    assert_eq!(record.kind, "mossholm_survival:cow");
    // All its file has, whatever that is.
    let (_, cow) = (shipped.creatures.iter())
        .find(|(name, _)| *name == record.kind)
        .unwrap();
    let saved: Vec<&str> = (record.gauges.iter())
        .map(|gauge| gauge.gauge.as_str())
        .collect();
    let has: Vec<&str> = cow.gauges.iter().map(|(name, _)| name).collect();
    assert_eq!(saved, has);
    let was = hunger(&creatures, &shipped, id);

    // A cow loses a quarter of a point of what fills it each second.
    for (away, lost) in [(0, 0), (40 * u64::from(TICK_HZ), 10_000)] {
        let mut again = opened(&rows, 5000 + away);
        assert!(
            again.kept.wanted.is_empty(),
            "not before its chunk is there"
        );
        again.arrived(*chunk);
        assert_eq!(again.kept.wanted.len(), 1);
        again.come_back(
            *chunk,
            stored(&rows),
            (&shipped.kinds, &StatusKinds::default()),
            shipped.land(&world),
        );
        assert!(again.kept.wanted.is_empty() && again.kept.stored.is_empty());
        let (&back, creature) = again.all.first_key_value().unwrap();
        assert_eq!(
            (creature.state.pos, creature.input.yaw),
            (feet(3, 0, 4), 777)
        );
        assert_eq!(creature.mind.trusts(), trusts, "it knows who fed it");
        let off = was - lost - hunger(&again, &shipped, back);
        assert!(off.abs() < 50, "{off} after {away} ticks");
        // Its row says so already.
        assert_eq!(written(&mut again, &shipped), []);
    }

    // Away for a year, it is as after a day.
    let after = |away| {
        let mut again = opened(&rows, 5000 + away);
        again.come_back(
            *chunk,
            stored(&rows),
            (&shipped.kinds, &StatusKinds::default()),
            shipped.land(&world),
        );
        let (&back, _) = again.all.first_key_value().unwrap();
        hunger(&again, &shipped, back)
    };
    assert_eq!(after(DAY), after(400 * DAY));
}

/// Its row does not say that it held on: what is beside it, or over it, does.
#[test]
fn one_that_held_on_to_a_block_still_does() {
    let (shipped, mut world) = (shipped(), field());
    for y in 0..4 {
        world.set_block(BlockPos::new(6, y, 5), shipped.stone());
    }
    let box_of = |name: &str| {
        let kind = shipped.kinds.get(shipped.kinds.named(name).unwrap());
        let body = kind.unwrap().body_in(Default::default());
        let body = shipped.bodies.of(Some(&body));
        (body.half_width, body.height)
    };
    let u = game_voxel::SUB_BLOCK_UNITS;
    let (wide, _) = box_of("squirrel");
    let (_, tall) = box_of("bat");
    let mut up = feet(5, 1, 5);
    up.x = 6 * u - wide;
    world.set_block(BlockPos::new(20, 5, 5), shipped.stone());
    let mut under = feet(20, 0, 5);
    under.y = 5 * u - tall;
    let clings = MoveInput::CLING;
    for (name, at, holds) in [
        ("squirrel", up, clings),
        ("bat", under, clings | MoveState::UNDER),
        // On the ground beside the wall; and one whose body holds on to nothing.
        ("squirrel", SubBlockPos { y: 0, ..up }, 0),
        ("hen", feet(4, 1, 5), 0),
    ] {
        let mut creatures = opened(&[], 0);
        let id = shipped.put(&mut creatures, &world, name, 0, 0);
        let creature = creatures.all.get_mut(&id).unwrap();
        // To the east.
        (creature.state.pos, creature.input.yaw) = (at, 3 << 14);
        let rows = written(&mut creatures, &shipped);
        let mut again = opened(&rows, 0);
        let chunk = rows[0].1;
        let kinds = (&shipped.kinds, &StatusKinds::default());
        again.come_back(chunk, stored(&rows), kinds, shipped.land(&world));
        let (_, creature) = again.all.first_key_value().unwrap();
        assert_eq!(creature.state.pos, at, "{name}");
        assert_eq!(creature.state.movement.prev_modes, holds, "{name}");
        assert_eq!(creature.input.modes, holds & clings, "{name}");
    }
}

/// A number is never given again, even that of one that is no more.
#[test]
fn a_new_one_has_a_number_of_its_own() {
    let (shipped, world) = (shipped(), field());
    let index = CreatureIndex {
        last: 41,
        ..CreatureIndex::default()
    };
    let mut creatures = Creatures::stored_as(index, WorldClock::at(0));
    shipped.put(&mut creatures, &world, "hen", 0, 0);
    shipped.put(&mut creatures, &world, "hen", 4, 0);
    let keys: Vec<_> = (written(&mut creatures, &shipped).iter())
        .map(|(key, ..)| key.get())
        .collect();
    assert_eq!(keys, [42, 43]);
}

#[test]
fn a_row_is_written_when_it_must_and_no_more() {
    let shipped = shipped_and(&[("statue.ron", r#"(body: "cow")"#)]);
    let world = field();
    let mut creatures = opened(&[], 0);
    creatures.kept.every = 100;
    let id = shipped.put(&mut creatures, &world, "statue", 0, 0);
    let mut wrote = 0;
    for _ in 0..1000 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
        wrote += written(&mut creatures, &shipped).len();
    }
    // At first, then every hundred ticks.
    assert!((10..=11).contains(&wrote), "{wrote}");

    // Left alone, once more; then nothing.
    creatures.look_who_lives(&[], 5);
    assert_eq!(written(&mut creatures, &shipped).len(), 1);
    for _ in 0..1000 {
        creatures.tick(
            &shipped.kinds,
            shipped.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    assert_eq!(written(&mut creatures, &shipped), []);
    assert!(creatures.kept.due.is_empty());

    // It leaves with its chunk, which has its row.
    let chunk = ChunkPos::new(0, 0, 0);
    assert_eq!(creatures.unload(chunk, &shipped.kinds), []);
    assert!(creatures.get(id).is_none() && creatures.kept.here.is_empty());
    assert!(creatures.kept.stored.contains(&chunk));
}

/// One that goes into another chunk says which its row was in, and leaves the memory written.
#[test]
fn a_row_follows_its_creature() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    let id = shipped.put(&mut creatures, &world, "rabbit", 0, 0);
    written(&mut creatures, &shipped);
    let (from, to) = (ChunkPos::new(0, 0, 0), ChunkPos::new(-1, 0, 0));
    let creature = creatures.all.get_mut(&id).unwrap();
    creature.state.pos = feet(-1, 0, 0);
    creature.chunk = to;
    let kind = creature.kind;
    creatures.take_out(from, kind, id);
    creatures.put_in(to, kind, id);
    let writes = creatures.unload(to, &shipped.kinds);
    let [write] = &writes[..] else {
        panic!("{writes:?}");
    };
    assert_eq!(write.from, [ChunkKey::main(from).unwrap()]);
    let (chunk, record) = write.now.as_ref().unwrap();
    assert_eq!((chunk.pos(), record.at), (to, feet(-1, 0, 0)));
}

/// A chunk read before the last save of one that left it does not make it twice.
#[test]
fn one_that_is_here_is_not_read_again() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    shipped.put(&mut creatures, &world, "hen", 0, 0);
    let rows = written(&mut creatures, &shipped);
    creatures.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    assert_eq!(creatures.counts().0, 1);
}

#[test]
fn one_whose_place_is_taken_stands_beside_it() {
    let (shipped, mut world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    shipped.put(&mut creatures, &world, "hen", 5, 5);
    let rows = written(&mut creatures, &shipped);
    for y in 0..32 {
        world.set_block(BlockPos::new(5, y, 5), shipped.stone());
    }
    let mut again = opened(&rows, 0);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    let (_, creature) = again.all.first_key_value().unwrap();
    let at = creature.state.pos.block();
    assert_ne!((at.x, at.z), (5, 5));
    assert!(
        (at.x - 5).abs() <= 2 && at.y == 0 && (at.z - 5).abs() <= 2,
        "{at:?}"
    );
    // Its row is to say so.
    assert_eq!(written(&mut again, &shipped).len(), 1);
}

/// A pack that went may come back: the rows of its creatures are not touched.
#[test]
fn one_whose_kind_is_gone_stays_in_its_row() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    shipped.put(&mut creatures, &world, "hen", 5, 5);
    let mut rows = written(&mut creatures, &shipped);
    rows[0].2.kind = "gone:dodo".to_owned();
    let mut again = opened(&rows, 0);
    let chunk = rows[0].1;
    again.arrived(chunk);
    again.come_back(
        chunk,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    assert_eq!(again.counts().0, 0);
    assert_eq!(written(&mut again, &shipped), []);
    assert!(again.kept.stored.contains(&chunk) && again.kept.wanted.is_empty());
}

/// Those of the world are more than may be made: they come back all the same.
#[test]
fn as_many_as_there_were_come_back() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    let hen = shipped.kinds.named("hen").unwrap();
    let kind = (hen, shipped.kinds.get(hen).unwrap());
    for x in 0..3 {
        shipped.put(&mut creatures, &world, "hen", 3 * x, 5);
    }
    let rows = written(&mut creatures, &shipped);
    let mut again = opened(&rows, 0);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    assert_eq!(again.counts().0, 3);
    let more = again.make(kind, feet(20, 0, 5), shipped.land(&world), 3);
    assert_eq!(more, Err(NotMade::TooMany));
}

/// One that is taken away is gone from the database, whether it had a row yet or not.
#[test]
fn one_that_is_no_more_has_no_row() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    let cow = shipped.put(&mut creatures, &world, "cow", 0, 0);
    shipped.put(&mut creatures, &world, "hen", 4, 0);
    shipped.put(&mut creatures, &world, "hen", 40, 0);
    written(&mut creatures, &shipped);
    let hen = shipped.kinds.named("hen");
    assert_eq!(creatures.remove_around(BlockPos::new(0, 0, 0), 20, hen), 1);
    assert_eq!(creatures.remove_around(BlockPos::new(0, 0, 0), 20, None), 1);
    assert!(creatures.get(cow).is_none());
    assert_eq!((creatures.counts().0, creatures.kept.here.len()), (1, 1));
    let writes = creatures.due(creatures.now, &shipped.kinds);
    let gone: Vec<_> = writes.iter().map(|write| (write.key, &write.now)).collect();
    assert_eq!(gone, [(key(2), &None), (key(1), &None)]);
    assert!(writes.iter().all(|write| write.from.len() == 1));
    // Once.
    assert_eq!(creatures.due(creatures.now, &shipped.kinds), []);
}

/// One that only passes is never written, and goes once it is alone for long enough.
#[test]
fn one_that_passes_is_not_kept() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    let hen = shipped.kinds.named("hen").unwrap();
    let kind = (hen, shipped.kinds.get(hen).unwrap());
    let comes = Comes {
        feet: feet(0, 0, 0),
        yaw: 0,
        passing: Some(super::super::Passing::new(20.0, 60)),
    };
    let land = shipped.land(&world);
    let id = creatures.make_as(kind, comes, land, 9).unwrap();
    assert_eq!(written(&mut creatures, &shipped), []);
    // Nothing is kept of it: a mod is told rather than losing what it gave.
    assert!(creatures.set_data(id, ("ns", Some(b"one"))).is_err());
    let wait = |creatures: &mut Creatures, player| {
        creatures.let_go(&[player], false);
        for _ in 0..61 {
            creatures.tick(&shipped.kinds, land, MORNING, &mut TickShare::of(100));
        }
        creatures.let_go(&[player], false);
        creatures.get(id).is_some()
    };
    assert!(wait(&mut creatures, feet(9, 0, 0)));
    assert!(!wait(&mut creatures, feet(60, 0, 0)));
    assert_eq!(creatures.gone, [id]);
    assert!(creatures.passing.is_empty() && creatures.chunks.is_empty());
}

/// What a mod keeps on one is written with it at once, comes back with it, and is bounded.
#[test]
fn what_mods_keep_on_one_goes_with_its_row() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    let id = shipped.put(&mut creatures, &world, "hen", 0, 0);
    written(&mut creatures, &shipped);
    let gone = CreatureId(u32::MAX);
    assert!(creatures.set_data(gone, ("ns", Some(b"one"))).is_err());
    creatures.set_data(id, ("ns", Some(b"one"))).unwrap();
    let rows = written(&mut creatures, &shipped);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].2.data.is_some());

    // The same again changes nothing, and nothing is written.
    creatures.set_data(id, ("ns", Some(b"one"))).unwrap();
    let long = vec![0; game_persistence::MAX_CREATURE_DATA_LEN];
    assert!(creatures.set_data(id, ("other", Some(&long))).is_err());
    assert_eq!(written(&mut creatures, &shipped), []);

    let mut again = opened(&rows, 0);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    let back = again.kept.id_of(rows[0].0).unwrap();
    let kept = again.data_of(back).unwrap();
    assert_eq!(kept.compartment("ns"), Some(&b"one"[..]));
    again.set_data(back, ("ns", None)).unwrap();
    assert_eq!(written(&mut again, &shipped)[0].2.data, None);
}

/// Whom each follows, by the numbers of their rows, after three seconds near a player.
fn led(
    creatures: &mut Creatures,
    shipped: &Shipped,
    world: &VoxelWorld,
) -> BTreeMap<i64, Option<i64>> {
    creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], 5);
    for _ in 0..3 * TICK_HZ {
        creatures.tick(
            &shipped.kinds,
            shipped.land(world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
    let row = |id: CreatureId| creatures.all[&id].row.unwrap().key.get();
    let leader = |creature: &Creature| match creature.mind.herd().leader?.who {
        Other::Creature(id) => Some(row(id)),
        Other::Player(_) => panic!("led by a player"),
    };
    (creatures.all.iter())
        .map(|(id, creature)| (row(*id), leader(creature)))
        .collect()
}

/// A group that lives across two chunks: the same ones, led by the same one, whichever chunk comes back first; the next
/// oldest leads while the leader is away, and once it is no more.
#[test]
fn a_group_across_two_chunks_is_the_same_after_a_restart() {
    let one = r#"(body: "cow", senses: (hears: 0), group: (within: 20, most: 8),
        does: [(name: "wait", do: stand(s: 1000))])"#;
    let (shipped, world) = (shipped_and(&[("one.ron", one)]), field());
    let mut creatures = opened(&[], 0);
    for x in [4, -4, 9, -9] {
        shipped.put(&mut creatures, &world, "one", x, 0);
    }
    let together = BTreeMap::from([(1, None), (2, Some(1)), (3, Some(1)), (4, Some(1))]);
    assert_eq!(led(&mut creatures, &shipped, &world), together);
    // Left by the players: all of them are written.
    creatures.look_who_lives(&[], 5);
    let rows = written(&mut creatures, &shipped);
    assert_eq!(rows.len(), 4);

    let (left, right) = (ChunkPos::new(-1, 0, 0), ChunkPos::new(0, 0, 0));
    for order in [[left, right], [right, left]] {
        let mut again = opened(&rows, creatures.now);
        for chunk in order {
            let there: Vec<_> = (rows.iter())
                .filter(|(_, at, _)| *at == chunk)
                .cloned()
                .collect();
            assert_eq!(there.len(), 2);
            again.come_back(
                chunk,
                stored(&there),
                (&shipped.kinds, &StatusKinds::default()),
                shipped.land(&world),
            );
        }
        assert_eq!(led(&mut again, &shipped, &world), together, "{order:?}");

        let mut without = again.clone();
        without.unload(right, &shipped.kinds);
        let two = BTreeMap::from([(2, None), (4, Some(2))]);
        assert_eq!(led(&mut without, &shipped, &world), two, "{order:?}");

        let first = (again.all.iter()).find(|(_, one)| one.row.unwrap().key == key(1));
        let first = *first.unwrap().0;
        again.remove(first);
        let three = BTreeMap::from([(2, None), (3, Some(2)), (4, Some(2))]);
        assert_eq!(led(&mut again, &shipped, &world), three, "{order:?}");
    }
}

/// Whom one trusts by a script's word is written at once, and it trusts them still when it comes back.
#[test]
fn a_trust_a_mod_sets_goes_with_its_row() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    let id = shipped.put(&mut creatures, &world, "hen", 0, 0);
    written(&mut creatures, &shipped);
    let player = PlayerId::new(1).unwrap();
    creatures.set_trust(id, (player, 40_000)).unwrap();
    let rows = written(&mut creatures, &shipped);
    assert_eq!(rows.len(), 1);

    let mut again = opened(&rows, 0);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    let back = again.kept.id_of(rows[0].0).unwrap();
    assert_eq!(again.trust_of(back, player), Some(40_000));
}

/// One that comes back with its land is told to the scripts again, under the id it has now.
#[test]
fn one_that_comes_back_is_told_as_such() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = opened(&[], 0);
    shipped.put(&mut creatures, &world, "hen", 0, 0);
    let rows = written(&mut creatures, &shipped);
    let mut again = opened(&rows, 0);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    let back = again.kept.id_of(rows[0].0).unwrap();
    let told: Vec<_> = (again.news.iter())
        .filter_map(|news| match news {
            CreatureNews::Came(came) => Some((came.id, came.how)),
            CreatureNews::Deed(_) | CreatureNews::Harmed(_) => None,
        })
        .collect();
    assert_eq!(told, [(back, Came::Back)]);
}

/// What lasts on one goes with its row, and the time it was away is taken from what is left.
#[test]
fn what_lasts_on_one_is_kept_and_its_time_runs_while_it_is_away() {
    let (there, bodies, mut creatures, id) = with_statuses();
    let world = field();
    let rules = (&bodies, &there.kinds);
    let [quick, slow, tired] =
        ["quick", "slow", "tired"].map(|it| format!("mossholm_survival:{it}"));
    for name in [&quick, &quick, &slow] {
        creatures.give_status(id, (name, None), rules).unwrap();
    }
    let rows = written(&mut creatures, &there);
    let kept = |name: &str, times, seconds: u32| game_persistence::StoredStatus {
        status: name.to_owned(),
        times,
        left: Some(seconds * SECOND),
    };
    assert_eq!(rows[0].2.statuses, [kept(&quick, 2, 10), kept(&slow, 1, 1)]);

    let away = u64::from(3 * SECOND);
    let mut again = opened(&rows, creatures.clock + away);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&there.kinds, &bodies.statuses),
        there.land(&world),
    );
    let back = again.kept.id_of(rows[0].0).unwrap();
    ticks(&mut again, (&there, &bodies), 1);
    assert_eq!(again.status_of(back, &slow), None, "its time ran out");
    assert!(again.status_of(back, &tired).is_some(), "what follows it");
    let left = again.status_of(back, &quick).unwrap().unwrap();
    assert!((6.9..=7.0).contains(&left), "{left}");
    // Twice quick, once tired.
    assert_eq!(again.all[&back].lasts.body.walk, 2 * 20 - 10);
}

/// A gauge over its plain highest value, by what lasts on it, keeps what it had.
#[test]
fn a_gauge_a_status_raises_comes_back_as_high() {
    let (there, bodies, mut creatures, id) = with_statuses();
    let world = field();
    let life = "mossholm_survival:life";
    let big = ("mossholm_survival:big", None);
    creatures
        .give_status(id, big, (&bodies, &there.kinds))
        .unwrap();
    creatures
        .add_to_gauge(id, (life, 5000), &there.kinds)
        .unwrap();
    assert_eq!(creatures.gauge_of(id, life, &there.kinds), Some(15_000));
    let rows = written(&mut creatures, &there);

    let mut again = opened(&rows, creatures.clock);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&there.kinds, &bodies.statuses),
        there.land(&world),
    );
    let back = again.kept.id_of(rows[0].0).unwrap();
    ticks(&mut again, (&there, &bodies), 1);
    assert_eq!(again.gauge_of(back, life, &there.kinds), Some(15_000));
}

/// A status of a pack taken away keeps its name until its time runs out.
#[test]
fn a_status_no_pack_has_stays_in_the_row_for_its_time() {
    let (there, bodies, mut creatures, id) = with_statuses();
    let world = field();
    let mut rows = written(&mut creatures, &there);
    assert_eq!(rows.len(), 1, "{id:?}");
    rows[0].2.statuses = vec![game_persistence::StoredStatus {
        status: "gone:away".to_owned(),
        times: 1,
        left: Some(2 * SECOND),
    }];
    let mut again = opened(&rows, creatures.clock);
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&there.kinds, &bodies.statuses),
        there.land(&world),
    );
    let back = again.kept.id_of(rows[0].0).unwrap();
    ticks(&mut again, (&there, &bodies), 1);
    let again_rows = written(&mut again, &there);
    assert_eq!(again_rows[0].2.statuses[0].status, "gone:away");
    ticks(&mut again, (&there, &bodies), 2 * SECOND);
    assert_eq!(again.status_of(back, "gone:away"), None);
}

/// One that was born comes back with the traits and the colours it was born with, and its gauges went at its own pace.
#[test]
fn what_one_was_born_with_comes_back() {
    let file = r#"(body: "cow", gauges: {"coat": (max: 1000, start: 0, changes: [(each_s: 1)])},
        traits: {"hardy": (from: 0.5, to: 2, moves: needs("coat"))})"#;
    let (shipped, world) = (shipped_and(&[("ewe.ron", file)]), field());
    let mut creatures = opened(&[], 100);
    let id = shipped.put(&mut creatures, &world, "ewe", 3, 4);
    let kind = shipped.kinds.get(shipped.kinds.named("ewe").unwrap());
    let born = vec![StoredTrait {
        name: "hardy".to_owned(),
        value: 2000,
    }];
    let one = creatures.all.get_mut(&id).unwrap();
    one.born_with(kind.unwrap(), born.clone(), (id, creatures.now));
    let row = one.row.as_mut().unwrap();
    (row.coat, row.sooner) = (Some(200), 7);
    let rows = written(&mut creatures, &shipped);
    let mut again = opened(&rows, 100 + 50 * u64::from(TICK_HZ));
    again.come_back(
        rows[0].1,
        stored(&rows),
        (&shipped.kinds, &StatusKinds::default()),
        shipped.land(&world),
    );
    let (&back, one) = again.all.first_key_value().unwrap();
    let row = one.row.unwrap();
    assert_eq!((&one.born, row.coat, row.sooner), (&born, Some(200), 7));
    let coat = gauge((&again, &shipped.kinds), back, "mossholm_survival:coat");
    assert!((coat.unwrap() - 100_000).abs() < 50, "{coat:?}");
    // It says the same of itself when it is written again.
    let write = again.write(back, rows[0].1, &shipped.kinds).unwrap();
    let (_, record) = write.now.unwrap();
    assert_eq!((record.traits, record.coat), (born, Some(200)));
}

/// The database finds a row by its number, whatever its realm: of two that come in two realms, none takes the other's.
#[test]
fn the_rows_of_every_realm_are_counted_together() {
    let (shipped, field) = (shipped(), field());
    let number = RealmId::new(3).unwrap();
    let mut world = World::new();
    Creatures::begin(&mut world, opened(&[], 5000));
    let other = open_realm(&mut world, number);
    for x in [3, 6] {
        let mut here = world.main_state_mut::<Creatures>().unwrap();
        shipped.put(&mut here, &field, "cow", x, 4);
        let mut there = world.get_mut::<Creatures>(other).unwrap();
        shipped.put(&mut there, &field, "cow", x, 4);
    }
    let mut rows = Vec::new();
    let mut read = |mut creatures: Mut<'_, Creatures>| {
        let now = creatures.now;
        for write in creatures.due(now, &shipped.kinds) {
            rows.push((write.key.get(), write.now.unwrap().0.realm()));
        }
    };
    read(world.main_state_mut::<Creatures>().unwrap());
    read(world.get_mut::<Creatures>(other).unwrap());
    rows.sort_unstable_by_key(|&(key, _)| key);
    let main = RealmId::MAIN;
    assert_eq!(rows, [(1, main), (2, number), (3, main), (4, number)]);
}
