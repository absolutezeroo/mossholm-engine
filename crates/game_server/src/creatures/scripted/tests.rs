//! What a script asks of a creature, and what it is told of it.

use game_voxel::ChunkPos;

use super::super::tests::{MORNING, Shipped, feet, field, shipped, shipped_and};
use super::*;
use crate::creatures::TickShare;
use crate::mechanisms::HarmKind;

const LIFE: &str = "mossholm_survival:life";
const FEAR: &str = "mossholm_survival:fear";

/// One that stands there, with deeds asked for: one over in a second, one of a higher rank, one over as it
/// begins, and one of a higher rank still that it does of itself once it fears.
fn kinds() -> Shipped {
    shipped_and(&[(
        "sitter.ron",
        r#"(body: "cow", gauges: {"life": (max: 10, at_min: die), "fear": (max: 100, start: 0)}, does: [
            (name: "idle", do: stand(s: 1000)),
            (name: "nod", do: adds(gauge: "fear", amount: -1), asked: true, told: true),
            (name: "run", do: stand(s: 1000), rank: 10, when: gauge(name: "fear", at_least: 50), told: true),
            (name: "sit", do: stand(s: 1), asked: true, told: true),
            (name: "guard", do: stand(s: 1000), rank: 5, asked: true, told: true),
        ])"#,
    )])
}

fn ticks(creatures: &mut Creatures, there: &Shipped, count: u32) {
    let world = field();
    for _ in 0..count {
        creatures.tick(
            &there.kinds,
            there.land(&world),
            MORNING,
            &mut TickShare::of(100),
        );
    }
}

/// Asks `id` for a deed, on the plain [`field`].
fn asks(
    creatures: &mut Creatures,
    there: &Shipped,
    id: CreatureId,
    deed: (&str, Option<DeedAbout>),
) -> Result<(), &'static str> {
    let world = field();
    creatures.request_deed(id, deed, (&there.kinds, there.land(&world)))
}

/// The deeds told since the last time, each with what became of it.
fn told(creatures: &mut Creatures) -> Vec<(String, Phase)> {
    (creatures.news.drain(..))
        .filter_map(|news| match news {
            CreatureNews::Deed(told) => Some((told.deed, told.phase)),
            CreatureNews::Harmed(_) | CreatureNews::Came(_) => None,
        })
        .collect()
}

fn news(deed: &str, phase: Phase) -> (String, Phase) {
    (deed.to_owned(), phase)
}

#[test]
fn a_deed_asked_for_is_done_and_told_from_its_beginning_to_its_end() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    creatures.look_who_lives(&[], 5);
    let still = asks(&mut creatures, &there, id, ("sit", None));
    assert!(still.is_err(), "no player is near: it does not move");

    creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], 5);
    ticks(&mut creatures, &there, 10);
    assert_eq!(told(&mut creatures), [], "idle is not told");
    let none = asks(&mut creatures, &there, id, ("fly", None));
    assert!(none.is_err(), "its kind has no such deed");

    let stranger = PlayerId::new(7).unwrap();
    let nobody = asks(
        &mut creatures,
        &there,
        id,
        ("sit", Some(DeedAbout::Player(stranger))),
    );
    assert!(nobody.is_err(), "no such player is there");

    asks(&mut creatures, &there, id, ("sit", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(told(&mut creatures), [news("sit", Phase::Began)]);
    // Asked again while it is at it: it goes on.
    asks(&mut creatures, &there, id, ("sit", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(told(&mut creatures), []);
    ticks(&mut creatures, &there, 40);
    assert_eq!(told(&mut creatures), [news("sit", Phase::Done)]);

    // Over as it begins: told both, and what it was at goes on.
    asks(&mut creatures, &there, id, ("nod", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(
        told(&mut creatures),
        [news("nod", Phase::Began), news("nod", Phase::Done)]
    );

    asks(&mut creatures, &there, id, ("guard", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    asks(&mut creatures, &there, id, ("sit", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(
        told(&mut creatures),
        [news("guard", Phase::Began), news("sit", Phase::Refused)]
    );
}

#[test]
fn a_deed_cut_is_told_before_the_one_that_takes_its_place() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], 5);
    ticks(&mut creatures, &there, 10);
    asks(&mut creatures, &there, id, ("sit", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    told(&mut creatures);

    // By one asked for, of a higher rank.
    asks(&mut creatures, &there, id, ("guard", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(
        told(&mut creatures),
        [news("sit", Phase::Cut), news("guard", Phase::Began)]
    );

    // By one it takes up of itself.
    creatures
        .add_to_gauge(id, (FEAR, 60_000), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(
        told(&mut creatures),
        [news("guard", Phase::Cut), news("run", Phase::Began)]
    );

    creatures.take_away(id).unwrap();
    let gone = asks(&mut creatures, &there, id, ("sit", None));
    assert!(gone.is_err(), "the creature is gone");
    assert!(
        creatures
            .set_trust(id, (PlayerId::new(1).unwrap(), 1))
            .is_err()
    );
}

#[test]
fn the_last_deed_asked_for_wins() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], 5);
    asks(&mut creatures, &there, id, ("sit", None)).unwrap();
    ticks(&mut creatures, &there, 2);
    told(&mut creatures);
    for deed in ["guard", "sit"] {
        asks(&mut creatures, &there, id, (deed, None)).unwrap();
    }
    ticks(&mut creatures, &there, 2);
    assert_eq!(told(&mut creatures), []);
}

#[test]
fn a_trust_is_set_within_its_bounds_and_read_back() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    let player = PlayerId::new(1).unwrap();
    assert_eq!(creatures.trust_of(id, player), Some(0));
    creatures.set_trust(id, (player, 40_000)).unwrap();
    assert_eq!(creatures.trust_of(id, player), Some(40_000));
    for out in [-1, MAX_TRUST + 1] {
        assert!(creatures.set_trust(id, (player, out)).is_err(), "{out}");
    }
    creatures.set_trust(id, (player, 0)).unwrap();
    assert_eq!(creatures.trust_of(id, player), Some(0));
    assert!(
        creatures.all[&id].mind.trusts().is_empty(),
        "a stranger again"
    );
}

#[test]
fn a_harm_is_told_of_one_that_lives_through_it_alone() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    let blow = HarmKind {
        name: "mossholm_survival:blow".to_owned(),
        takes_from: LIFE.to_owned(),
        fall: None,
        kind_of: None,
        gives: None,
        words: None,
    };
    let at = feet(0, 0, 0).block();
    creatures
        .harm_asked(id, (&blow, 4000), None, &there.kinds)
        .unwrap();
    let harms = |creatures: &mut Creatures| -> Vec<_> {
        (creatures.news.drain(..))
            .filter_map(|news| match news {
                CreatureNews::Harmed(told) => Some((told.id, told.cell, told.harm, told.by)),
                CreatureNews::Deed(_) | CreatureNews::Came(_) => None,
            })
            .collect()
    };
    let told = harms(&mut creatures);
    assert_eq!(told, [(id, at, blow.name.clone(), None)]);
    creatures
        .harm_asked(id, (&blow, 100_000), None, &there.kinds)
        .unwrap();
    assert!(harms(&mut creatures).is_empty(), "`died` says it");
}

/// Who appeared since the last time, each with how.
fn arrivals(creatures: &mut Creatures) -> Vec<(CreatureId, Came)> {
    (creatures.news.drain(..))
        .filter_map(|news| match news {
            CreatureNews::Came(came) => Some((came.id, came.how)),
            CreatureNews::Deed(_) | CreatureNews::Harmed(_) => None,
        })
        .collect()
}

/// A kind is in the groups its file names, and in no other.
#[test]
fn a_kind_is_in_its_groups() {
    let kinds = shipped().kinds;
    for tag in ["mossholm_survival:hunters", "#mossholm_survival:hunters"] {
        assert!(kinds.is_in("mossholm_survival:wolf", tag), "{tag}");
    }
    assert!(!kinds.is_in("mossholm_survival:wolf", "mossholm_survival:fishers"));
    assert!(!kinds.is_in("mossholm_survival:none", "mossholm_survival:hunters"));
    assert!(!kinds.is_in("mossholm_survival:wolf", "mossholm_survival:none"));
}

#[test]
fn one_that_is_made_is_told_as_it_appears() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    assert_eq!(arrivals(&mut creatures), [(id, Came::Spawned)]);
    ticks(&mut creatures, &there, 10);
    assert_eq!(arrivals(&mut creatures), [], "once");
}

/// One that does nothing of itself, and goes where it is told.
fn porter() -> Shipped {
    shipped_and(&[
        (
            "porter.ron",
            r#"(body: "squirrel", senses: (hears: 1), does: [
                (name: "idle", do: stand(s: 1000)),
                (name: "fetch", do: go_to_place(), then: [stand(s: 1)], asked: true, told: true),
                (name: "join", do: follow(who: one_of(["post"]), least: 1, most: 2, s: 60), asked: true, told: true),
            ])"#,
        ),
        (
            "post.ron",
            r#"(body: "cow", does: [(name: "idle", do: stand(s: 1000))])"#,
        ),
    ])
}

/// To a cell with a floor it goes and stands in it; to a block, beside it, turned to it.
#[test]
fn one_goes_to_the_place_a_script_says() {
    let there = porter();
    let mut world = field();
    let chest = BlockPos::new(-5, 0, 6);
    world.set_block(chest, there.stone());
    let mut creatures = Creatures::default();
    let id = there.put(&mut creatures, &world, "porter", 0, 0);
    let near = [(-1, -1), (-1, 0), (0, -1), (0, 0)].map(|(x, z)| ChunkPos::new(x, 0, z));
    creatures.look_who_lives(&near, 5);
    let tick = |creatures: &mut Creatures, count: u32| {
        for _ in 0..count {
            creatures.tick(
                &there.kinds,
                there.land(&world),
                MORNING,
                &mut TickShare::of(100),
            );
        }
    };
    let sent = |creatures: &mut Creatures, at: BlockPos| {
        let about = Some(DeedAbout::Place(at));
        creatures.request_deed(id, ("fetch", about), (&there.kinds, there.land(&world)))
    };
    tick(&mut creatures, 10);
    told(&mut creatures);

    let free = BlockPos::new(7, 0, 3);
    sent(&mut creatures, free).unwrap();
    tick(&mut creatures, 30 * 20);
    assert_eq!(
        told(&mut creatures),
        [news("fetch", Phase::Began), news("fetch", Phase::Done)]
    );
    let off = apart(creatures.feet(id).unwrap(), floor_of(free));
    assert!(off <= 0.75, "{off}");

    sent(&mut creatures, chest).unwrap();
    tick(&mut creatures, 30 * 20);
    assert_eq!(
        told(&mut creatures),
        [news("fetch", Phase::Began), news("fetch", Phase::Done)]
    );
    let porter = creatures.get(id).unwrap();
    let off = apart(porter.state.pos, floor_of(chest));
    assert!((0.5..=1.75).contains(&off), "{off}");
    let (x, z) = game_sim::faced_side(porter.input.yaw);
    let (at, to) = (porter.state.pos, floor_of(chest));
    let (east, south) = (to.x - at.x, to.z - at.z);
    let ahead = x * east + z * south;
    assert!(ahead >= east.abs().max(south.abs()), "{at:?}");

    // In the air, too far, and without a place.
    sent(&mut creatures, BlockPos::new(0, 9, 0)).unwrap();
    tick(&mut creatures, 2);
    assert_eq!(told(&mut creatures), [news("fetch", Phase::Refused)]);
    assert!(sent(&mut creatures, BlockPos::new(60, 0, 0)).is_err());
    asks(&mut creatures, &there, id, ("fetch", None)).unwrap();
    tick(&mut creatures, 2);
    assert_eq!(told(&mut creatures), [news("fetch", Phase::Refused)]);
}

/// Two of a kind: the one a script says, and not the nearest.
#[test]
fn a_deed_is_about_the_creature_a_script_says() {
    let (there, world) = (porter(), field());
    let mut creatures = Creatures::default();
    let id = there.put(&mut creatures, &world, "porter", 0, 0);
    let near = there.put(&mut creatures, &world, "post", 4, 0);
    let far = there.put(&mut creatures, &world, "post", 0, 10);
    creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], 5);
    ticks(&mut creatures, &there, 10);
    let about = |id| Some(DeedAbout::Creature(id));
    let itself = asks(&mut creatures, &there, id, ("join", about(id)));
    assert!(itself.is_err(), "a creature does nothing about itself");
    assert_eq!(creatures.deed_of(id, &there.kinds), Some("idle"));
    told(&mut creatures);
    asks(&mut creatures, &there, id, ("join", about(far))).unwrap();
    ticks(&mut creatures, &there, 6 * 30);
    assert_eq!(creatures.deed_of(id, &there.kinds), Some("join"));
    let began = (creatures.news.iter()).find_map(|news| match news {
        CreatureNews::Deed(told) => Some((told.phase, told.other)),
        CreatureNews::Harmed(_) | CreatureNews::Came(_) => None,
    });
    assert_eq!(began, Some((Phase::Began, Some(far))));
    let to = |creatures: &Creatures, other| {
        apart(creatures.feet(id).unwrap(), creatures.feet(other).unwrap())
    };
    let (to_far, to_near) = (to(&creatures, far), to(&creatures, near));
    assert!(to_far < 5.0 && to_near > 5.0, "{to_far} {to_near}");
    creatures.take_away(far).unwrap();
    let gone = asks(&mut creatures, &there, id, ("join", about(far)));
    assert!(gone.is_err(), "the other creature is gone");
}
