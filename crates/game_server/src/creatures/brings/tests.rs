//! Others that one has come: how many, where, and for how long.

use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{BlockPos, ChunkPos};

use super::super::tests::{MORNING, Shipped, feet, field, shipped_and};
use super::*;
use crate::creatures::CreatureNews;
use crate::creatures::senses::{Met, Other};

/// One that has two or three others come, again and again, with no more than four around it.
fn callers() -> Shipped {
    shipped_and(&[
        (
            "caller.ron",
            r#"(body: "cow", does: [
                (name: "call_them", do: brings(creature: "called", count: (2, 3), most: 4, away: (8, 20), leaves: (beyond: 30)), then: [stand(s: 5)]),
            ])"#,
        ),
        (
            "called.ron",
            r#"(body: "cow", does: [(name: "wait", do: stand(s: 1000))])"#,
        ),
    ])
}

struct Glade {
    shipped: Shipped,
    world: VoxelWorld,
    creatures: Creatures,
}

impl Glade {
    fn new() -> (Self, CreatureId) {
        let (shipped, world) = (callers(), field());
        let mut creatures = Creatures::default();
        let caller = shipped.put(&mut creatures, &world, "caller", 0, 0);
        let glade = Self {
            shipped,
            world,
            creatures,
        };
        (glade, caller)
    }

    fn tick(&mut self, ticks: u32) {
        for _ in 0..ticks {
            let land = self.shipped.land(&self.world);
            (self.creatures).tick(&self.shipped.kinds, land, MORNING, 100);
        }
    }

    /// Those that came, and where they stand.
    fn came(&self) -> Vec<(CreatureId, SubBlockPos)> {
        let kind = self.shipped.kinds.named("called").unwrap();
        (self.creatures.all.iter())
            .filter(|(_, one)| one.kind == kind)
            .map(|(id, one)| (*id, one.state.pos))
            .collect()
    }
}

#[test]
fn so_many_come_around_it_and_only_pass() {
    let (mut glade, _) = Glade::new();
    glade.tick(2);
    let came = glade.came();
    assert!((2..=3).contains(&came.len()), "{came:?}");
    for (id, at) in &came {
        // The middle of a cell: up to a block off.
        let far = apart(*at, feet(0, 0, 0));
        assert!((7.0..=21.0).contains(&far), "{far}");
        assert!(glade.creatures.passing.contains_key(id));
        assert!(glade.creatures.all[id].row.is_none(), "it is not kept");
        let is_told = |news: &CreatureNews| matches!(news, CreatureNews::Came(of) if of.id == *id);
        assert!(glade.creatures.news.iter().any(is_told));
    }
    // No more than four, however often it calls.
    glade.tick(60 * TICK_HZ);
    assert_eq!(glade.came().len(), 4);
    // Far from every player, they go.
    glade.creatures.let_go(&[], false);
    assert!(glade.came().is_empty());
}

/// Where a wall hides half of the land from the player who is there, they come from behind it.
#[test]
fn they_come_where_no_player_sees_them() {
    let (mut glade, _) = Glade::new();
    let stone = glade.shipped.stone();
    for (x, y) in (-40..40).flat_map(|x| (0..6).map(move |y| (x, y))) {
        glade.world.set_block(BlockPos::new(x, y, -4), stone);
    }
    glade.creatures.players = vec![Met {
        who: Other::Player(game_protocol::PlayerId::new(1).unwrap()),
        kind: None,
        feet: feet(0, 0, 6),
        eyes: 6636,
        half: 1229,
        loud: 0.0,
        works: 0.0,
        sneaks: false,
        is_nothing: false,
        lit: None,
        holds: None,
    }];
    glade.tick(2);
    let came = glade.came();
    assert!(!came.is_empty());
    assert!(came.iter().all(|(_, at)| at.block().z < -4), "{came:?}");
}

/// One that is dead, one in a world that is full, and one in a land that is not there have nobody come.
#[test]
fn nobody_comes_where_nobody_may() {
    let (mut glade, caller) = Glade::new();
    glade.creatures.kept.most = 2;
    glade.tick(2);
    assert_eq!(glade.came().len(), 1, "as many as the world has room for");

    let (mut glade, _) = Glade::new();
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        glade.world.remove_chunk(ChunkPos::new(x, -1, z));
    }
    glade.tick(2);
    assert!(glade.came().is_empty());

    let (mut glade, _) = Glade::new();
    glade
        .creatures
        .dying
        .insert(caller, crate::creatures::harmed::DiesOf::Itself);
    glade.tick(2);
    assert!(glade.came().is_empty());
}
