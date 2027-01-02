//! Others that one has come: how many, where, and for how long.

use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{BlockPos, ChunkPos};

use super::super::tests::{MORNING, Shipped, feet, field, sea, shipped_and};
use super::*;
use crate::creatures::CreatureNews;
use crate::creatures::TickShare;
use crate::creatures::senses::{Met, Other, apart};

/// One that has two or three others come, again and again, with no more than four around it.
fn callers() -> Shipped {
    callers_of(r#"body: "cow""#, "(8, 20)")
}

/// The same of a `body`, that have them come `away`.
fn callers_of(body: &str, away: &str) -> Shipped {
    let caller = format!(
        r#"({body}, does: [
            (name: "call_them", do: brings(creature: "called", count: (2, 3), most: 4, away: {away}, leaves: (beyond: 30)), then: [stand(s: 5)]),
        ])"#
    );
    let called = format!(r#"({body}, does: [(name: "wait", do: stand(s: 1000))])"#);
    shipped_and(&[("caller.ron", &caller[..]), ("called.ron", &called[..])])
}

fn player_at(feet: SubBlockPos) -> Met {
    Met {
        who: Other::Player(game_protocol::PlayerId::new(1).unwrap()),
        kind: None,
        feet,
        eyes: 6636,
        half: 1229,
        loud: 0.0,
        works: 0.0,
        sneaks: false,
        is_nothing: false,
        lit: None,
        holds: None,
    }
}

struct Glade {
    shipped: Shipped,
    world: VoxelWorld,
    creatures: Creatures,
}

impl Glade {
    fn new() -> (Self, CreatureId) {
        Self::of(callers(), field(), 0)
    }

    /// One that calls at the height `y` of `world`.
    fn of(shipped: Shipped, world: VoxelWorld, y: i32) -> (Self, CreatureId) {
        let mut creatures = Creatures::default();
        let caller = shipped.put_at(&mut creatures, &world, "caller", feet(0, y, 0));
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
            (self.creatures).tick(&self.shipped.kinds, land, MORNING, &mut TickShare::of(100));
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
    glade.creatures.players = vec![player_at(feet(0, 0, 6))];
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

/// It is seen from as far as one that comes by itself is, and by its middle alone.
#[test]
fn one_is_seen_from_far_and_through_a_gap() {
    let (mut glade, _) = Glade::new();
    glade.creatures.players = vec![player_at(feet(-50, 0, 0))];
    let (there, tall) = (feet(30, 0, 0), 3 * SUB_BLOCK_UNITS);
    let is_seen = |glade: &Glade| {
        let land = glade.shipped.land(&glade.world);
        glade.creatures.is_seen(there, tall, land)
    };
    assert!(is_seen(&glade), "80 blocks away on a field");
    let stone = glade.shipped.stone();
    for (y, z) in (0..6).flat_map(|y| (-3..=3).map(move |z| (y, z))) {
        glade.world.set_block(BlockPos::new(-10, y, z), stone);
    }
    assert!(!is_seen(&glade), "behind a wall");
    // Half way, the eyes look at the middle of the body through the second block of the wall, at its feet through the first
    // and at its head through the third.
    glade
        .world
        .set_block(BlockPos::new(-10, 1, 0), game_voxel::BlockId::AIR);
    assert!(is_seen(&glade), "through the gap");
}

/// Those that stand a little past where the farthest may come are counted: one is put in the middle of its cell, higher or lower.
#[test]
fn those_at_the_end_of_where_they_may_come_are_counted() {
    let shipped = callers_of(r#"body: "cow""#, "(32, 32)");
    let (mut glade, _) = Glade::of(shipped, field(), 0);
    for (x, z) in [(33, 0), (-33, 0), (0, 33), (0, -33)] {
        let (creatures, world) = (&mut glade.creatures, &glade.world);
        glade.shipped.put(creatures, world, "called", x, z);
    }
    glade.tick(2);
    assert_eq!(glade.came().len(), 4, "{:?}", glade.came());
}

/// Far over the bottom of the sea, those that live there come beside who calls them.
#[test]
fn those_of_a_fluid_come_far_over_its_bottom() {
    let shipped = callers_of(r#"body: "trout", ways: (fluids: lives)"#, "(8, 20)");
    let world = sea(&shipped, 30);
    let (mut glade, _) = Glade::of(shipped, world, 24);
    glade.tick(2);
    let came = glade.came();
    assert!((2..=3).contains(&came.len()), "{came:?}");
    assert!(
        came.iter().all(|(_, at)| at.y > 20 * SUB_BLOCK_UNITS),
        "{came:?}"
    );
}

/// What a tick has to tell is forgotten where nobody hears it, but for the calls.
#[test]
fn what_nobody_hears_is_forgotten() {
    let (mut glade, caller) = Glade::new();
    glade.tick(2);
    let creatures = &mut glade.creatures;
    creatures.renews.push((caller, "m:s".into()));
    assert!(!creatures.news.is_empty());
    creatures.nobody_hears();
    assert!(creatures.news.is_empty() && creatures.renews.is_empty());
    assert!(creatures.changed.is_empty() && creatures.acted.is_empty());
}
