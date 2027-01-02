//! What falls, blocks and fluids do to creatures: how much, how often, and to whom nothing.

use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos};

use super::super::statuses::tests::{bodies, bodies_with};
use super::super::tests::{MORNING, Shipped, feet, field, gauge, sea, shipped, shipped_and};
use super::*;
use crate::creatures::TickShare;
use crate::creatures::{HowLoud, Perils};

const LIFE: &str = "mossholm_survival:life";
const LAVA: &str = "mossholm_survival:lava[fluid_falling=false,fluid_level=0]";
const WATER: &str = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";
const BURNING: &str = "mossholm_survival:burning";

/// Four that differ by what they resist; nothing gives them life back.
fn kinds() -> Shipped {
    let like = |resists: &str| format!(r#"(based_on: "dummy", resists: {{{resists}}})"#);
    shipped_and(
        &[
            (
                "dummy.ron",
                r#"(body: "cow", gauges: {"life": (max: 10, at_min: die, changes: [])},
                does: [(name: "wait", do: stand(s: 1000))])"#
                    .to_owned(),
            ),
            ("lander.ron", like(r#""fall": 100"#)),
            ("half.ron", like(r#""fall": 50"#)),
            ("firm.ron", like(r#""burn": 100"#)),
        ]
        .map(|(name, text)| (name.to_owned(), text)),
    )
}

struct Place {
    shipped: Shipped,
    rules: BodyRules,
    world: VoxelWorld,
    creatures: Creatures,
}

impl Place {
    fn new() -> Self {
        Self::with(kinds(), field())
    }

    fn with(shipped: Shipped, world: VoxelWorld) -> Self {
        Self {
            shipped,
            rules: bodies(),
            world,
            creatures: Creatures::default(),
        }
    }

    fn block(&self, name: &str) -> BlockId {
        self.shipped.blocks.id_of(name).unwrap()
    }

    fn put(&mut self, name: &str, y: i32) -> CreatureId {
        let id = self.shipped.kinds.named(name).unwrap();
        let kind = (id, self.shipped.kinds.get(id).unwrap());
        let land = self.shipped.land(&self.world);
        self.creatures.make(kind, feet(0, y, 0), land, 100).unwrap()
    }

    fn lives(&mut self, ticks: u32, spares: bool) {
        for _ in 0..ticks {
            let (kinds, land) = (&self.shipped.kinds, self.shipped.land(&self.world));
            self.creatures.end_due_statuses(&self.rules, kinds);
            self.creatures
                .tick(kinds, land, MORNING, &mut TickShare::of(100));
            self.creatures.suffer(kinds, land, &self.rules, |_| spares);
        }
    }

    fn life(&self, id: CreatureId) -> i32 {
        gauge((&self.creatures, &self.shipped.kinds), id, LIFE).unwrap()
    }
}

/// Three blocks for nothing, then one for each more, as a player's; less by what its kind resists.
#[test]
fn a_fall_harms_by_its_height() {
    for (name, from, left) in [
        ("dummy", 3, 10_000),
        ("dummy", 8, 5000),
        ("half", 8, 7500),
        ("lander", 20, 10_000),
    ] {
        let mut place = Place::new();
        let id = place.put(name, from);
        place.lives(4 * TICK_HZ, false);
        assert_eq!(place.life(id), left, "{name} from {from}");
    }
    let mut place = Place::new();
    let id = place.put("dummy", 20);
    place.lives(4 * TICK_HZ, false);
    assert!(place.creatures.dying.contains_key(&id));
}

/// Where nothing harms, a fall does not either, then nor later.
#[test]
fn nothing_harms_where_nothing_may() {
    let mut place = Place::new();
    let id = place.put("dummy", 20);
    place.lives(4 * TICK_HZ, true);
    place.lives(TICK_HZ, false);
    assert_eq!(place.life(id), 10_000);
}

/// One that stands on what burns, and does not move, is burnt as often as the block says; no more once it is gone.
#[test]
fn a_block_harms_one_that_rests_on_it() {
    let mut place = Place::new();
    let (magma, stone) = (
        place.block("mossholm_survival:magma_block"),
        place.shipped.stone(),
    );
    let under = BlockPos::new(0, -1, 0);
    place.world.set_block(under, magma);
    let dummy = place.put("dummy", 0);
    place.lives(2 * TICK_HZ, false);
    let left = place.life(dummy);
    assert!((5000..=7000).contains(&left), "twice a second: {left}");
    assert!(place.creatures.moving.is_empty(), "at rest");
    // To be looked at again once, however often it was hurt.
    assert_eq!(place.creatures.burns.len(), 1);

    place.world.set_block(under, stone);
    place.lives(TICK_HZ, false);
    let left = place.life(dummy);
    place.lives(3 * TICK_HZ, false);
    assert_eq!(place.life(dummy), left);
    assert!(place.creatures.burns.is_empty());
}

/// Put down under one that rests, it burns from the next tick on: whoever changes a block wakes those beside.
#[test]
fn a_block_that_comes_harms_one_that_was_there() {
    let mut place = Place::new();
    let id = place.put("dummy", 0);
    place.lives(2 * TICK_HZ, false);
    assert_eq!(place.life(id), 10_000);
    let magma = place.block("mossholm_survival:magma_block");
    let under = BlockPos::new(0, -1, 0);
    place.world.set_block(under, magma);
    place.creatures.wake_around([under]);
    place.lives(2, false);
    assert_eq!(place.life(id), 9000);
}

/// A block that seldom harms does not shield one that rests on it from a fluid that comes and does it often.
#[test]
fn a_slow_block_shields_none_from_a_fluid_that_comes() {
    const MAGMA: &str = "mossholm_survival:magma_block";
    let mut place = Place::new();
    place.rules = bodies_with(|rules| {
        for state in rules.touch.get_mut(MAGMA).unwrap() {
            state.hurts.as_mut().unwrap().every_ms = 60_000;
        }
    });
    let magma = place.block(MAGMA);
    place.world.set_block(BlockPos::new(0, -1, 0), magma);
    let id = place.put("dummy", 0);
    place.lives(2 * TICK_HZ, false);
    assert_eq!(place.life(id), 9000, "once a minute");

    let (cell, lava) = (BlockPos::new(0, 0, 0), place.block(LAVA));
    place.world.set_fluid(cell, lava);
    place.creatures.wake_around([cell]);
    place.lives(2, false);
    assert!(place.life(id) <= 5000, "{}", place.life(id));
    assert_eq!(place.creatures.burns.len(), 1);
}

/// A fluid harms, and gives what its file says until another ends it.
#[test]
fn a_fluid_harms_and_gives_its_status() {
    let flood = |place: &mut Place, name: &str| {
        let fluid = place.block(name);
        for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            place.world.set_fluid(BlockPos::new(x, 0, z), fluid);
        }
    };
    let mut place = Place::new();
    flood(&mut place, LAVA);
    let dummy = place.put("dummy", 0);
    place.lives(TICK_HZ / 2, false);
    assert!(place.life(dummy) < 10_000);
    assert!(place.creatures.status_of(dummy, BURNING).is_some());
    place.lives(2 * TICK_HZ, false);
    assert!(place.creatures.dying.contains_key(&dummy));

    // The status harms by the same harm, which this one does not take.
    let mut place = Place::new();
    flood(&mut place, LAVA);
    let firm = place.put("firm", 0);
    place.lives(3 * TICK_HZ, false);
    assert_eq!(place.life(firm), 10_000);
    assert!(place.creatures.status_of(firm, BURNING).is_some());
    flood(&mut place, WATER);
    place.creatures.wake_around([BlockPos::new(0, 0, 0)]);
    place.lives(TICK_HZ + 2, false);
    assert!(place.creatures.status_of(firm, BURNING).is_none());
}

/// What does nothing to it is a way like any other to it, and a peril to the others.
#[test]
fn one_goes_where_nothing_harms_it() {
    let shipped = kinds();
    let magma = shipped
        .blocks
        .id_of("mossholm_survival:magma_block")
        .unwrap();
    let hurts = |name: &str| {
        let id = shipped.kinds.named(name).unwrap();
        let ground = &shipped.kinds.get(id).unwrap().rules.ground;
        ground.hurts.contains(&magma)
    };
    assert!(hurts("dummy") && hurts("lander") && !hurts("firm"));
}

/// A harm that is a kind of one it resists does as little to it, on its way too; what it says of that kind itself counts if
/// it is more.
#[test]
fn what_is_a_kind_of_what_one_resists_is_resisted() {
    let shipped = kinds();
    let (burn, scald) = ("mossholm_survival:burn", "ns:scald");
    let vent = BlockId(1);
    let perils = Perils {
        hurts: [(vent, vec![scald.to_owned()])].into(),
        kinds_of: [(
            scald.to_owned(),
            vec!["ns:heat".to_owned(), burn.to_owned()],
        )]
        .into(),
        ..Perils::default()
    };
    let known = (Some(&shipped.bodies), &HowLoud::default());
    let kinds = Kinds::new(
        &shipped.creatures,
        known,
        (Some(&shipped.blocks), None),
        &perils,
    );
    let of = |name: &str| {
        let rules = &kinds.get(kinds.named(name).unwrap()).unwrap().rules;
        (rules.resists(scald), rules.ground.hurts.contains(&vent))
    };
    assert_eq!(of("firm"), (100, false));
    assert_eq!(of("lander"), (0, true));
}

/// None of the game's goes down by itself farther than it can land.
#[test]
fn none_of_the_game_hurts_itself_on_its_way() {
    let shipped = shipped();
    for (name, creature) in shipped.creatures.iter() {
        let lands = creature.resists.get("mossholm_survival:fall") == Some(&100);
        let drops = creature.ways.drops.unwrap_or(0.0);
        assert!(drops < 4.0 || lands, "{name}: {drops} blocks");
    }
}

/// One of the land that is in deep water swims up and lives; one that is shut in under it does not.
#[test]
fn one_that_cannot_come_up_drowns() {
    for shut_in in [false, true] {
        let shipped = shipped();
        let world = sea(&shipped, 6);
        let mut place = Place::with(shipped, world);
        if shut_in {
            let stone = place.shipped.stone();
            for (x, z) in (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))) {
                for y in 0..4 {
                    let inside = i32::abs(x) < 2 && i32::abs(z) < 2 && y < 3;
                    if !inside {
                        place.world.set_block(BlockPos::new(x, y, z), stone);
                    }
                }
            }
        }
        let id = place.put("cow", 0);
        place.lives(60 * TICK_HZ, false);
        let dies = place.creatures.dying.contains_key(&id);
        assert_eq!(dies, shut_in, "shut in: {shut_in}");
    }
}
