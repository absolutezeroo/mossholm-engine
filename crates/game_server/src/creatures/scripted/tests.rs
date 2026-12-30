//! What a script asks of a creature, and what it is told of it.

use game_voxel::ChunkPos;

use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;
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
        creatures.tick(&there.kinds, there.land(&world), MORNING, 100);
    }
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
    let still = creatures.request_deed(id, ("sit", None), &there.kinds);
    assert!(still.is_err(), "no player is near: it does not move");

    creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], 5);
    ticks(&mut creatures, &there, 10);
    assert_eq!(told(&mut creatures), [], "idle is not told");
    let none = creatures.request_deed(id, ("fly", None), &there.kinds);
    assert!(none.is_err(), "its kind has no such deed");

    let stranger = PlayerId::new(7).unwrap();
    let nobody = creatures.request_deed(id, ("sit", Some(stranger)), &there.kinds);
    assert!(nobody.is_err(), "no such player is there");

    creatures
        .request_deed(id, ("sit", None), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(told(&mut creatures), [news("sit", Phase::Began)]);
    // Asked again while it is at it: it goes on.
    creatures
        .request_deed(id, ("sit", None), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(told(&mut creatures), []);
    ticks(&mut creatures, &there, 40);
    assert_eq!(told(&mut creatures), [news("sit", Phase::Done)]);

    // Over as it begins: told both, and what it was at goes on.
    creatures
        .request_deed(id, ("nod", None), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    assert_eq!(
        told(&mut creatures),
        [news("nod", Phase::Began), news("nod", Phase::Done)]
    );

    creatures
        .request_deed(id, ("guard", None), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    creatures
        .request_deed(id, ("sit", None), &there.kinds)
        .unwrap();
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
    creatures
        .request_deed(id, ("sit", None), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    told(&mut creatures);

    // By one asked for, of a higher rank.
    creatures
        .request_deed(id, ("guard", None), &there.kinds)
        .unwrap();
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
    let gone = creatures.request_deed(id, ("sit", None), &there.kinds);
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
    creatures
        .request_deed(id, ("sit", None), &there.kinds)
        .unwrap();
    ticks(&mut creatures, &there, 2);
    told(&mut creatures);
    for deed in ["guard", "sit"] {
        creatures
            .request_deed(id, (deed, None), &there.kinds)
            .unwrap();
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

#[test]
fn one_that_is_made_is_told_as_it_appears() {
    let (there, mut creatures) = (kinds(), Creatures::default());
    let id = there.put(&mut creatures, &field(), "sitter", 0, 0);
    assert_eq!(arrivals(&mut creatures), [(id, Came::Spawned)]);
    ticks(&mut creatures, &there, 10);
    assert_eq!(arrivals(&mut creatures), [], "once");
}
