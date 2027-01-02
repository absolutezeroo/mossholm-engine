//! Creatures that have young: when, how many, what it costs, and what the young has of its parents.

use game_persistence::{CreatureIndex, CreatureKey};
use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::BlockPos;

use super::super::tests::{MORNING, Shipped, feet, field, gauge, shipped_and};
use super::*;
use crate::creatures::TickShare;
use crate::creatures::{CreatureNews, Passing};
use crate::world::WorldClock;

const EASE: &str = "mossholm_survival:ease";

/// One that goes to the other and has its young, one that only waits, and the young, which has none.
fn family() -> Shipped {
    shipped_and(&[
        (
            "ewe.ron",
            r#"(body: "cow", senses: (smells: 30),
                gauges: {"ease": (max: 100, start: 100)},
                does: [
                    (name: "court", rank: 1, when: knows(who: mate), do: approach(who: mate, stops: 1.5), then: [breed]),
                    (name: "wait", do: stand(s: 2)),
                ],
                breeds: (with: ["tup"], when: gauge(name: "ease", at_least: 50),
                    gauges: [(gauge: "ease", by: -100)], young: "kid", most: 4),
                traits: {"calm": (from: 0.5, to: 1.5, moves: feels("ease"))})"#,
        ),
        (
            "tup.ron",
            r#"(based_on: "ewe", without: ["does.court"],
                breeds: (with: ["ewe"], when: gauge(name: "ease", at_least: 50), gauges: [(gauge: "ease", by: -60)]),
                traits: {"coated": (from: 1, to: 2, moves: gives)})"#,
        ),
        (
            "kid.ron",
            r#"(based_on: "ewe", body: "hen", without: ["breeds", "does.court"],
                grows: (into: "ewe", after_s: 1000))"#,
        ),
    ])
}

struct Pen {
    shipped: Shipped,
    world: VoxelWorld,
    creatures: Creatures,
}

impl Pen {
    fn new() -> Self {
        Self {
            shipped: family(),
            world: field(),
            creatures: Creatures::stored_as(CreatureIndex::default(), WorldClock::at(500)),
        }
    }

    /// One more, as it is known once it thought.
    fn put(&mut self, name: &str, x: i32) -> CreatureId {
        let id = (self.shipped).put(&mut self.creatures, &self.world, name, x, 0);
        let there = (self.shipped.land(&self.world), MORNING);
        self.creatures.marks(id, &self.shipped.kinds, there);
        id
    }

    fn tick(&mut self, ticks: u32) {
        for _ in 0..ticks {
            let land = self.shipped.land(&self.world);
            (self.creatures).tick(&self.shipped.kinds, land, MORNING, &mut TickShare::of(100));
        }
    }

    fn births(&mut self, asked: &[(CreatureId, CreatureId)]) {
        let there = (self.shipped.land(&self.world), MORNING);
        (self.creatures).births(asked.to_vec(), &self.shipped.kinds, there);
    }

    fn ease(&self, id: CreatureId) -> Option<i32> {
        gauge((&self.creatures, &self.shipped.kinds), id, EASE)
    }

    fn all_of(&self, name: &str) -> Vec<CreatureId> {
        let kind = self.shipped.kinds.named(name).unwrap();
        let all = self.creatures.all.iter();
        all.filter(|(_, one)| one.kind == kind)
            .map(|(id, _)| *id)
            .collect()
    }

    fn key(&self, id: CreatureId) -> CreatureKey {
        self.creatures.all[&id].row.unwrap().key
    }
}

/// One goes to the other, their young is there, both paid by their own files, and neither has another until it is ready
/// again.
#[test]
fn two_that_are_ready_have_one_young() {
    let mut pen = Pen::new();
    let (ewe, tup) = (pen.put("ewe", 0), pen.put("tup", 8));
    pen.tick(40 * TICK_HZ);
    let kids = pen.all_of("kid");
    assert_eq!(kids.len(), 1);
    assert_eq!((pen.ease(ewe), pen.ease(tup)), (Some(0), Some(40_000)));
    let is_born = |news: &CreatureNews| matches!(news, CreatureNews::Came(came) if (came.id, came.how) == (kids[0], Came::Born));
    assert!(pen.creatures.news.iter().any(is_born));
    // It knows who it was born of, has the colours of one of the two, and no young itself.
    let kid = &pen.creatures.all[&kids[0]];
    let row = kid.row.unwrap();
    assert_eq!(row.mother, Some(pen.key(ewe)));
    let coats = [ewe, tup].map(|id| tell::own(id, &pen.creatures.all[&id]));
    assert!(coats.contains(&row.coat.unwrap()));
    assert_eq!(tell::own(kids[0], kid), row.coat.unwrap());
    assert!(!kid.ready);
    // Of every trait that one of the two has.
    let names: Vec<&str> = kid.born.iter().map(|born| &*born.name).collect();
    assert_eq!(names, ["calm", "coated"]);
}

/// Two that ask for the same birth in one tick, or for one with the same third, have one: the first took what it costs.
#[test]
fn nobody_pays_twice() {
    let mut pen = Pen::new();
    let (ewe, other, tup) = (pen.put("ewe", 0), pen.put("ewe", 2), pen.put("tup", 1));
    pen.births(&[(ewe, tup), (tup, ewe), (other, tup), (ewe, tup)]);
    assert_eq!(pen.all_of("kid").len(), 1);
    assert_eq!(pen.ease(ewe), Some(0));
    assert_eq!(
        (pen.ease(tup), pen.ease(other)),
        (Some(40_000), Some(100_000))
    );
}

/// By the file of the one that asks: the other would have one of its own kind.
#[test]
fn what_is_born_is_for_the_one_that_does_the_step_to_say() {
    let mut pen = Pen::new();
    let (ewe, tup) = (pen.put("ewe", 0), pen.put("tup", 1));
    pen.births(&[(tup, ewe)]);
    assert_eq!((pen.all_of("kid").len(), pen.all_of("tup").len()), (0, 2));
}

/// Whatever was true as they thought: nothing is born, and nothing is paid.
#[test]
fn nothing_is_paid_when_none_is_born() {
    // With itself, with one of a kind it does not breed with, and with one that is too far.
    let mut pen = Pen::new();
    let (ewe, other, far) = (pen.put("ewe", 0), pen.put("ewe", 1), pen.put("tup", 9));
    pen.births(&[(ewe, ewe), (ewe, other), (ewe, far), (far, ewe)]);
    assert_eq!(pen.creatures.all.len(), 3);
    // One that went, one that dies, and one that needs something meanwhile.
    let mut pen = Pen::new();
    let ewe = pen.put("ewe", 0);
    let (gone, tup) = (pen.put("tup", 1), pen.put("tup", 1));
    pen.creatures.remove(gone);
    pen.births(&[(ewe, gone)]);
    pen.creatures
        .dying
        .insert(tup, crate::creatures::DiesOf::Itself);
    pen.births(&[(ewe, tup), (tup, ewe)]);
    pen.creatures.dying.clear();
    let kinds = &pen.shipped.kinds;
    (pen.creatures)
        .add_to_gauge(tup, (EASE, -80_000), kinds)
        .unwrap();
    pen.births(&[(ewe, tup), (tup, ewe)]);
    assert_eq!(pen.creatures.all.len(), 2);
    assert_eq!(pen.ease(ewe), Some(100_000));
}

/// The young stands where its mother does: with no room for it there, none is born. Nor past what a world may have.
#[test]
fn without_room_none_is_born() {
    let mut pen = Pen::new();
    let (ewe, tup) = (pen.put("ewe", 0), pen.put("tup", 1));
    pen.creatures.kept.most = 2;
    pen.births(&[(ewe, tup)]);
    pen.creatures.kept.most = 100;
    let stone = pen.shipped.stone();
    pen.world.set_block(BlockPos::new(0, 0, 0), stone);
    pen.births(&[(ewe, tup)]);
    assert!(pen.all_of("kid").is_empty());
    assert_eq!(pen.ease(ewe), Some(100_000));
}

/// Among as many as there may be none is born, and none goes to another for it.
#[test]
fn a_crowd_does_not_grow() {
    let mut pen = Pen::new();
    let (ewe, tup) = (pen.put("ewe", 0), pen.put("tup", 1));
    for x in 2..4 {
        pen.put("kid", x);
    }
    pen.births(&[(ewe, tup)]);
    pen.tick(20 * TICK_HZ);
    assert_eq!(pen.creatures.all.len(), 4);
    let court = |id: CreatureId| pen.creatures.all[&id].mind.herd().partner;
    assert_eq!((court(ewe), pen.ease(ewe)), (None, Some(100_000)));
    // One goes: there is room for one more.
    let kid = pen.all_of("kid")[0];
    pen.creatures.remove(kid);
    pen.tick(20 * TICK_HZ);
    assert_eq!((pen.creatures.all.len(), pen.ease(ewe)), (4, Some(0)));
}

/// One that only passes has no young: it would leave some that stay.
#[test]
fn one_that_passes_has_none() {
    let mut pen = Pen::new();
    let tup = pen.put("tup", 1);
    let id = pen.shipped.kinds.named("ewe").unwrap();
    let comes = Comes {
        feet: feet(0, 0, 0),
        yaw: 0,
        passing: Some(Passing::new(8.0, 1000)),
    };
    let kind = (id, pen.shipped.kinds.get(id).unwrap());
    let land = pen.shipped.land(&pen.world);
    let ewe = pen.creatures.make_as(kind, comes, land, 100).unwrap();
    pen.births(&[(ewe, tup), (tup, ewe)]);
    pen.tick(300);
    assert_eq!(pen.creatures.all.len(), 2);
}

/// The middle of the two, as far from it as the trait says at most, and never past what there may be.
#[test]
fn a_trait_is_between_those_of_the_parents() {
    let one = |name: &str| Trait {
        name: name.into(),
        from: 500,
        to: 1500,
        strays: 100,
        moves: crate::creatures::rules::Moves::Gives,
    };
    let (both, alone) = ([one("a"), one("b")], [one("b")]);
    let mut draws = Draws::new(7);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..500 {
        let parents = [(&both[..], &[600, 1500][..]), (&alone[..], &[1300][..])];
        let [a, b] = &inherits(parents, &mut draws)[..] else {
            panic!("two traits");
        };
        assert_eq!((&*a.name, &*b.name), ("a", "b"));
        // The first alone has it: about as it is.
        assert!((500..=700).contains(&a.value), "{}", a.value);
        assert!((1300..=1500).contains(&b.value), "{}", b.value);
        seen.insert(b.value);
    }
    assert!(seen.len() > 50, "not all the same");
}
