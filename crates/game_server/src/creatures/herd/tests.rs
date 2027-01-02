//! That those of a group find the same one to lead them, whoever goes.

use std::collections::BTreeSet;

use game_sim::TICK_HZ;

use super::super::tests::{MORNING, Shipped, field, shipped_and};
use super::*;
use crate::creatures::TickShare;

const ONE: &str = r#"(body: "cow", senses: (hears: 0), group: (within: 20, most: 3),
    does: [(name: "wait", do: stand(s: 1000))])"#;

struct Herds {
    shipped: Shipped,
    world: game_sim::VoxelWorld,
    creatures: Creatures,
}

impl Herds {
    /// One at each of `at`, along a line, the oldest first.
    fn new(at: &[i32]) -> (Self, Vec<CreatureId>) {
        let (shipped, world) = (shipped_and(&[("one.ron", ONE)]), field());
        let mut creatures = Creatures::default();
        let ids = (at.iter())
            .map(|x| shipped.put(&mut creatures, &world, "one", *x, 0))
            .collect();
        let herds = Self {
            shipped,
            world,
            creatures,
        };
        (herds, ids)
    }

    /// Whom each follows and how many it is with, after three seconds.
    fn led(&mut self, ids: &[CreatureId]) -> Vec<(Option<CreatureId>, usize)> {
        let land = self.shipped.land(&self.world);
        for _ in 0..3 * TICK_HZ {
            self.creatures
                .tick(&self.shipped.kinds, land, MORNING, &mut TickShare::of(100));
        }
        let herd = |id: &CreatureId| {
            let herd = self.creatures.get(*id)?.mind.herd();
            let leader = herd.leader.map(|met| match met.who {
                Other::Creature(id) => id,
                Other::Player(_) => panic!("led by a player"),
            });
            Some((leader, herd.count))
        };
        ids.iter().filter_map(herd).collect()
    }
}

#[test]
fn the_oldest_leads_and_the_next_once_it_is_gone() {
    let (mut herds, ids) = Herds::new(&[0, 6, 12]);
    let led = herds.led(&ids);
    assert_eq!(led, [(None, 3), (Some(ids[0]), 3), (Some(ids[0]), 3)]);
    herds.creatures.remove(ids[0]);
    assert_eq!(herds.led(&ids), [(None, 2), (Some(ids[1]), 2)]);
}

/// More than a group holds: they make two, and nobody follows one of the other.
#[test]
fn too_many_make_another_group() {
    let (mut herds, ids) = Herds::new(&[0, 3, 6, 9, 12]);
    let led = herds.led(&ids);
    let first = Some(ids[0]);
    let second = Some(ids[3]);
    assert_eq!(
        led,
        [(None, 3), (first, 3), (first, 3), (None, 2), (second, 2)]
    );
}

#[test]
fn one_too_far_is_alone() {
    let (mut herds, ids) = Herds::new(&[0, 21]);
    assert_eq!(herds.led(&ids), [(None, 1), (None, 1)]);
}

/// Of those in one place, one stays where it is.
#[test]
fn those_in_one_place_come_out_of_each_other() {
    let (mut herds, ids) = Herds::new(&[0, 0, 0]);
    for _ in 0..8 {
        herds.led(&ids);
    }
    let at = |id| herds.creatures.get(id).unwrap().state.pos;
    assert_eq!(at(ids[0]), super::super::tests::feet(0, 0, 0));
    let places: BTreeSet<_> = (ids.iter()).map(|id| (at(*id).x, at(*id).z)).collect();
    assert_eq!(places.len(), 3);
    let kind = herds.shipped.kinds.named("one").unwrap();
    let kind = herds.shipped.kinds.get(kind).unwrap();
    let known = (&herds.shipped.kinds, &herds.shipped.bodies);
    for id in ids {
        let creature = herds.creatures.get(id).unwrap();
        assert_eq!(herds.creatures.stands_in((id, creature), kind, known), None);
    }
}
