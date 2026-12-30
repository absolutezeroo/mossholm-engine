//! Creatures harmed: what takes from them, that they die once and give what their file says, and what they do of
//! who struck them.

use game_voxel::{ChunkPos, SUB_BLOCK_UNITS};

use super::super::tests::{MORNING, Shipped, feet, field, gauge, shipped_and, went};
use super::*;
use crate::loot::tests::rules_with_table;

const LIFE: &str = "mossholm_survival:life";
const STICK: &str = "mossholm_survival:stick";
const SWORD: &str = "mossholm_survival:stone_sword";

/// One that is struck and stands there, one that has no life, and one that runs from who struck it.
fn kinds() -> Shipped {
    shipped_and(&[
        (
            "dummy.ron",
            r#"(body: "cow", gauges: {"life": (max: 10, at_min: die)}, gives: "carcass")"#,
        ),
        ("statue.ron", r#"(body: "cow")"#),
        ("heavy.ron", r#"(body: "cow", resists_push: 50)"#),
        ("rock.ron", r#"(body: "cow", resists_push: 100)"#),
        (
            "clinger.ron",
            r#"(body: "squirrel", does: [(name: "wait", do: stand(s: 1000))])"#,
        ),
        (
            "shy.ron",
            r#"(
                body: "cow",
                gauges: {"life": (max: 10, at_min: die)},
                senses: (hears: 1),
                does: [
                    (name: "bolt", rank: 9, when: harmed_within(3), while: harmed_within(3),
                        do: flee(from: striker, to: 30)),
                ],
            )"#,
        ),
        (
            "mayfly.ron",
            r#"(body: "cow", gauges: {"life": (max: 1, at_min: die, changes: [(each_s: -1)])},
                does: [(name: "wait", do: stand(s: 0.2))])"#,
        ),
    ])
}

fn blow() -> HarmKind {
    HarmKind {
        name: "mossholm_survival:blow".to_owned(),
        takes_from: LIFE.to_owned(),
        fall: None,
        kind_of: None,
        gives: None,
        words: None,
    }
}

fn attacker(at: SubBlockPos, with: Option<ItemTypeId>) -> Attacker {
    Attacker {
        player: PlayerId::new(1).unwrap(),
        feet: at,
        eyes: 3 * SUB_BLOCK_UNITS / 2,
        sensed: true,
        with,
    }
}

#[test]
fn a_harm_takes_from_the_gauge_it_names_and_from_no_other_kind() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let dummy = shipped.put(&mut creatures, &world, "dummy", 0, 0);
    let statue = shipped.put(&mut creatures, &world, "statue", 5, 0);
    let by = attacker(feet(0, 0, 2), None);
    assert!(creatures.harm(dummy, (&blow(), 4000), by, &shipped.kinds));
    assert!(!creatures.harm(statue, (&blow(), 4000), by, &shipped.kinds));
    let left = gauge((&creatures, &shipped.kinds), dummy, LIFE);
    assert_eq!(left, Some(6000));
    assert_eq!(creatures.hurt.len(), 1);
    assert!(creatures.dying.is_empty());
}

/// Two strike it in one tick: both did, and it dies once.
#[test]
fn one_struck_to_death_twice_in_a_tick_dies_once() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "dummy", 0, 0);
    let by = attacker(feet(0, 0, 2), None);
    for _ in 0..2 {
        assert!(creatures.harm(id, (&blow(), 10_000), by, &shipped.kinds));
    }
    assert_eq!(creatures.bury(&shipped.kinds).len(), 1);
    assert!(creatures.get(id).is_none());
    assert_eq!((&creatures.gone[..], creatures.died.len()), (&[id][..], 1));
    assert!(creatures.bury(&shipped.kinds).is_empty());
    assert!(!creatures.harm(id, (&blow(), 1), by, &shipped.kinds));
}

#[test]
fn one_whose_life_goes_by_itself_dies_of_it() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "mayfly", 0, 0);
    for _ in 0..60 {
        creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
    }
    assert_eq!(creatures.dying.get(&id), Some(&DiesOf::Itself));
}

/// It knows who struck it though it sees nothing, and runs from there; then it is calm again.
#[test]
fn one_that_is_struck_runs_from_who_did_it() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "shy", 0, 0);
    let ticks = |creatures: &mut Creatures, count: u32| {
        for _ in 0..count {
            creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
            creatures.look_now(&shipped.kinds, shipped.land(&world), 4000);
        }
    };
    ticks(&mut creatures, 30);
    let from = feet(0, 0, 2);
    let far = |creatures: &Creatures| super::super::apart(creatures.feet(id).unwrap(), from);
    let before = far(&creatures);
    assert!(before < 2.5, "nothing moved it: {before}");
    let by = attacker(from, None);
    assert!(creatures.harm(id, (&blow(), 1000), by, &shipped.kinds));
    ticks(&mut creatures, 60);
    assert!(far(&creatures) > before + 3.0, "{}", far(&creatures));
    ticks(&mut creatures, 90);
    assert_eq!(creatures.get(id).unwrap().input.buttons, 0, "it is over");
}

/// Away from who struck it, less by what it resists; the clients are told once as it goes, and once as it stops.
#[test]
fn a_push_moves_one_by_what_it_does_not_resist() {
    let (shipped, world) = (kinds(), field());
    let goes = |name: &str| {
        let mut creatures = Creatures::default();
        let id = shipped.put(&mut creatures, &world, name, 0, 0);
        let tick = |creatures: &mut Creatures| {
            creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
        };
        // It settles first.
        for _ in 0..30 {
            tick(&mut creatures);
        }
        creatures.changed.clear();
        let was = creatures.feet(id).unwrap();
        let by = attacker(feet(0, 0, 2), None);
        creatures.push(id, (by, 0), 6000, &shipped.kinds);
        let mut told = usize::from(creatures.changed.remove(&id));
        for _ in 0..60 {
            tick(&mut creatures);
            told += usize::from(creatures.changed.remove(&id));
        }
        let is = creatures.feet(id).unwrap();
        assert_eq!((is.x, is.y), (was.x, was.y));
        assert!(!creatures.moving.contains_key(&id), "it is at rest");
        (was.z - is.z, told)
    };
    let (far, told) = goes("statue");
    assert!(
        (SUB_BLOCK_UNITS / 2..2 * SUB_BLOCK_UNITS).contains(&far),
        "{far}"
    );
    assert!((2..=5).contains(&told), "{told}");
    let less = goes("heavy").0;
    assert!((1..far * 2 / 3).contains(&less), "{less} of {far}");
    assert_eq!(goes("rock"), (0, 0));
}

/// Struck off what it held on to, it falls.
#[test]
fn a_push_makes_one_let_go() {
    let (shipped, mut world) = (kinds(), field());
    for y in 0..6 {
        world.set_block(game_voxel::BlockPos::new(1, y, 0), shipped.stone());
    }
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "clinger", 0, 0);
    let half = {
        let kind = shipped.kinds.get(creatures.get(id).unwrap().kind);
        let body = kind.unwrap().body_in(Default::default());
        shipped.bodies.of(Some(&body)).half_width
    };
    let creature = creatures.all.get_mut(&id).unwrap();
    (creature.state.pos.x, creature.state.pos.y) = (SUB_BLOCK_UNITS - half, 3 * SUB_BLOCK_UNITS);
    creature.state.movement.on_ground = false;
    creature.state.movement.prev_modes = MoveInput::CLING;
    (creature.input.modes, creature.input.yaw) = (MoveInput::CLING, 3 << 14);
    let tick = |creatures: &mut Creatures| {
        creatures.tick(&shipped.kinds, shipped.land(&world), MORNING, 100);
    };
    for _ in 0..30 {
        tick(&mut creatures);
    }
    assert!(creatures.get(id).unwrap().state.movement.clinging());
    let by = attacker(feet(0, 3, 2), None);
    creatures.push(id, (by, 0), 3000, &shipped.kinds);
    assert!(!creatures.get(id).unwrap().state.movement.clinging());
    for _ in 0..60 {
        tick(&mut creatures);
    }
    assert_eq!(creatures.feet(id).unwrap().y, 0);
}

/// Far from every player nothing steps it: it would keep its speed until one came.
#[test]
fn one_that_nobody_is_near_to_is_not_pushed() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "statue", 0, 0);
    creatures.sleeps(id);
    let by = attacker(feet(0, 0, 2), None);
    creatures.push(id, (by, 0), 6000, &shipped.kinds);
    assert_eq!(creatures.get(id).unwrap().state.vel, SubBlockPos::default());
    assert!(!creatures.moving.contains_key(&id));
}

/// It is out of the world at the end of the tick: nothing more is told of how it moves.
#[test]
fn one_that_dies_is_not_pushed() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "dummy", 0, 0);
    let by = attacker(feet(0, 0, 2), None);
    assert!(creatures.harm(id, (&blow(), 10_000), by, &shipped.kinds));
    creatures.push(id, (by, 0), 6000, &shipped.kinds);
    assert_eq!(creatures.get(id).unwrap().state.vel, SubBlockPos::default());
}

/// Where its attacker saw it, and where it is once it has not moved since.
#[test]
fn a_blow_meets_a_body_where_it_was() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "dummy", 1, 1);
    let was = creatures.feet(id).unwrap();
    went(&mut creatures, id, 4, feet(6, 0, 1));
    let places = |back: u64| -> Vec<i32> {
        let from = (was, 3 * SUB_BLOCK_UNITS);
        let boxes = creatures.boxes_back(from, back, (&shipped.kinds, &shipped.bodies));
        boxes
            .map(|(_, body)| i32::midpoint(body.min.x, body.max.x))
            .collect()
    };
    let is = feet(6, 0, 1).x;
    assert_eq!(places(0), [is]);
    assert_eq!(places(3), [is]);
    assert_eq!(places(4), [was.x]);
    assert_eq!(places(15), [was.x]);
}

/// Its body leaves the world and what it gives is owed where it was, by what it was struck with.
#[test]
fn what_one_gives_lies_where_it_died() {
    let items = game_content::test_support::shipped().items;
    let (sword, stick) = (items.id_of(SWORD).unwrap(), items.id_of(STICK).unwrap());
    for (with, gives) in [(Some(sword), 1), (Some(stick), 0), (None, 0)] {
        let (shipped, world) = (kinds(), field());
        let mut creatures = Creatures::default();
        let id = shipped.put(&mut creatures, &world, "dummy", 0, 0);
        let by = attacker(feet(0, 0, 2), with);
        assert!(creatures.harm(id, (&blow(), 10_000), by, &shipped.kinds));
        let mut app = App::new();
        app.insert_resource(Tick(1))
            .insert_resource(shipped.kinds)
            .insert_resource(Blocks(shipped.blocks))
            .insert_resource(rules_with_table("mossholm_survival:carcass", STICK, SWORD))
            .insert_resource(creatures)
            .init_resource::<ChunkSaves>()
            .init_resource::<OwedGives>()
            .add_systems(Update, die);
        app.update();
        app.update();
        assert!(app.world().resource::<Creatures>().get(id).is_none());
        let owed = app.world().resource::<OwedGives>();
        let owed = owed.owed_in(ChunkPos::new(0, 0, 0));
        assert_eq!(owed.get(&stick).copied().unwrap_or(0), gives, "{with:?}");
        assert_eq!(owed.len(), usize::from(gives > 0));
    }
}

/// Without saves to tell of it, it is neither gone nor given for: both wait.
#[test]
fn nobody_dies_while_nothing_is_saved() {
    let (shipped, world) = (kinds(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "dummy", 0, 0);
    let by = attacker(feet(0, 0, 2), None);
    assert!(creatures.harm(id, (&blow(), 10_000), by, &shipped.kinds));
    let mut app = App::new();
    let mut saves = ChunkSaves::default();
    saves.halt("a test");
    app.insert_resource(Tick(1))
        .insert_resource(shipped.kinds)
        .insert_resource(creatures)
        .insert_resource(saves)
        .init_resource::<OwedGives>()
        .add_systems(Update, die);
    app.update();
    assert!(app.world().resource::<Creatures>().get(id).is_some());
}
