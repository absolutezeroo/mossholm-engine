//! What a search finds, and what it goes round.

use game_sim::VoxelWorld;
use game_voxel::BlockId;

use super::super::tests::{Shipped, feet, field, shipped_and};
use super::*;

const U: i32 = SUB_BLOCK_UNITS;
const MANY: usize = 4000;

/// A body of the game's `cow` that makes of the ground what `ways` says.
fn one(ways: &str) -> Shipped {
    let file = format!(r#"(body: "cow", ways: ({ways}))"#);
    shipped_and(&[("one.ron", &file[..])])
}

/// What `then` makes of what a creature of `shipped` sees of `world`.
fn seen<T>(shipped: &Shipped, world: &VoxelWorld, then: impl FnOnce(&Around<'_>) -> T) -> T {
    let kind = shipped.kinds.named("one").unwrap();
    let kind = shipped.kinds.get(kind).unwrap();
    let body = shipped.bodies.of(Some(&kind.body_in(Default::default())));
    then(&Around {
        world,
        blocks: &shipped.blocks,
        body: &body,
        ground: &kind.rules.ground,
    })
}

fn to(at: SubBlockPos) -> Goal {
    Goal::Near { at, near: U / 2 }
}

/// From the origin to `(8, 0)`.
fn across(shipped: &Shipped, world: &VoxelWorld) -> Found {
    seen(shipped, world, |around| {
        search(around, feet(0, 0, 0), to(feet(8, 0, 0)), MANY)
    })
}

fn whole(found: Found) -> Vec<SubBlockPos> {
    match found {
        Found::Whole(way) => way,
        other => panic!("{other:?}"),
    }
}

/// The places under who walks by `way` from `from`, half a block at a time.
fn under(from: SubBlockPos, way: &[SubBlockPos]) -> Vec<BlockPos> {
    let mut at = from;
    let mut cells = Vec::new();
    for &to in way {
        let steps = (to.x - at.x).abs().max((to.z - at.z).abs()) / (U / 2) + 1;
        for step in 1..=steps {
            let part = |from: i32, to: i32| from + (to - from) * step / steps;
            let y = part(at.y, to.y) - 1;
            cells.push(SubBlockPos::new(part(at.x, to.x), y, part(at.z, to.z)).block());
        }
        at = to;
    }
    cells
}

/// The cells of a ring `half` cells around the origin.
fn ring(half: i32) -> impl Iterator<Item = (i32, i32)> {
    (-half..=half)
        .flat_map(move |x| (-half..=half).map(move |z| (x, z)))
        .filter(move |(x, z)| x.abs().max(z.abs()) == half)
}

#[test]
fn on_open_ground_the_way_is_straight() {
    let way = whole(across(&one(""), &field()));
    assert!(way.len() <= 2, "{way:?}");
    assert_eq!(way.last(), Some(&feet(8, 0, 0)));
}

#[test]
fn it_goes_round_a_wall_and_out_of_a_trap() {
    let shipped = one("");
    let mut world = field();
    // Open to the west alone: straight on leads into it.
    for y in 0..2 {
        for z in -9..=9 {
            world.set_block(BlockPos::new(4, y, z), shipped.stone());
        }
        for x in 0..=4 {
            for z in [-9, 9] {
                world.set_block(BlockPos::new(x, y, z), shipped.stone());
            }
        }
    }
    let way = whole(across(&shipped, &world));
    for cell in under(feet(0, 0, 0), &way) {
        let over = BlockPos::new(cell.x, 0, cell.z);
        assert_eq!(world.block(over), Some(BlockId::AIR), "{way:?}");
    }
    assert!(way.iter().any(|at| at.z.abs() > 9 * U), "{way:?}");
}

#[test]
fn it_climbs_what_it_can_jump_onto() {
    let shipped = one("");
    let mut world = field();
    for (x, z) in (6..12).flat_map(|x| (-3..=3).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 0, z), shipped.stone());
    }
    let way = seen(&shipped, &world, |around| {
        whole(search(around, feet(0, 0, 0), to(feet(8, 1, 0)), MANY))
    });
    assert_eq!(way.last(), Some(&feet(8, 1, 0)));
}

/// It could jump it.
#[test]
fn a_fence_holds_only_who_its_file_says() {
    let mut found = Vec::new();
    for ways in [r##"never: ["#fences"]"##, ""] {
        let shipped = one(ways);
        let fence = (shipped.blocks)
            .id_of("mossholm_survival:oak_planks_fence")
            .unwrap();
        let mut world = field();
        for (x, z) in ring(3) {
            world.set_block(BlockPos::new(x, 0, z), fence);
        }
        found.push(across(&shipped, &world));
    }
    assert_eq!(found[0], Found::Nowhere);
    assert!(matches!(found[1], Found::Whole(_)), "{:?}", found[1]);
}

#[test]
fn it_goes_down_no_deeper_than_it_may() {
    let find = |ways: &str| {
        let shipped = one(ways);
        let mut world = field();
        for (x, y, z) in (0..4).flat_map(|y| [(0, y, 0), (1, y, 0), (0, y, 1)]) {
            world.set_block(BlockPos::new(x, y, z), shipped.stone());
        }
        seen(&shipped, &world, |around| {
            search(around, feet(0, 4, 0), to(feet(8, 0, 0)), MANY)
        })
    };
    assert_eq!(find(""), Found::Nowhere);
    assert_eq!(find("drops: 3.5"), Found::Nowhere);
    assert_eq!(whole(find("drops: 4")).last(), Some(&feet(8, 0, 0)));
}

#[test]
fn it_never_goes_over_what_hurts() {
    let shipped = one("");
    let magma = shipped.blocks.id_of("mossholm_survival:magma_block");
    let magma = magma.unwrap();
    let mut world = field();
    for (x, z) in ring(3) {
        world.set_block(BlockPos::new(x, -1, z), magma);
    }
    assert_eq!(across(&shipped, &world), Found::Nowhere);
    // A gap at the back.
    world.set_block(BlockPos::new(-3, -1, 0), shipped.stone());
    let way = whole(across(&shipped, &world));
    let mut cells = under(feet(0, 0, 0), &way).into_iter();
    assert!(
        cells.all(|cell| world.block(cell) != Some(magma)),
        "{way:?}"
    );
}

#[test]
fn what_it_avoids_is_gone_round_and_what_it_likes_is_gone_to() {
    let crosses = |ways: &str, change: &dyn Fn(BlockId, &mut VoxelWorld)| {
        let shipped = one(ways);
        let sand = shipped.blocks.id_of("mossholm_survival:sand").unwrap();
        let mut world = field();
        change(sand, &mut world);
        let way = whole(across(&shipped, &world));
        let cells = under(feet(0, 0, 0), &way);
        cells.iter().any(|&cell| world.block(cell) == Some(sand))
    };
    let strip = |sand, world: &mut VoxelWorld| {
        for z in -4..=4 {
            world.set_block(BlockPos::new(4, -1, z), sand);
        }
    };
    let avoids = r#"avoids: ["mossholm_survival:sand"]"#;
    assert!(crosses("", &strip));
    assert!(!crosses(avoids, &strip));
    // All around: there is no other way.
    assert!(crosses(avoids, &|sand, world| {
        for (x, z) in ring(4) {
            world.set_block(BlockPos::new(x, -1, z), sand);
        }
    }));
    let road = |sand, world: &mut VoxelWorld| {
        for x in 0..=8 {
            world.set_block(BlockPos::new(x, -1, 2), sand);
        }
    };
    assert!(!crosses("", &road));
    assert!(crosses(r#"likes: ["mossholm_survival:sand"]"#, &road));
}

#[test]
fn it_swims_only_when_its_file_says() {
    let find = |ways: &str| {
        let shipped = one(ways);
        let water = (shipped.blocks)
            .id_of("mossholm_survival:water[fluid_falling=false,fluid_level=0]")
            .unwrap();
        let mut world = field();
        for (x, z) in (3..=5).flat_map(ring) {
            world.set_block(BlockPos::new(x, -3, z), shipped.stone());
            for y in [-2, -1] {
                world.set_block(BlockPos::new(x, y, z), BlockId::AIR);
                world.set_fluid(BlockPos::new(x, y, z), water);
            }
        }
        across(&shipped, &world)
    };
    assert_eq!(find(""), Found::Nowhere);
    assert_eq!(find("fluids: wades"), Found::Nowhere);
    assert!(matches!(find("fluids: swims"), Found::Whole(_)));
}

/// It may go down farther than the world is loaded: what is under the floor it stands on is no matter.
#[test]
fn one_that_goes_down_from_anywhere_walks_on_what_is_loaded() {
    let way = whole(across(&one("drops: 32"), &field()));
    assert_eq!(way.last(), Some(&feet(8, 0, 0)));
}

/// It goes to the edge of what is loaded, and not a step farther.
#[test]
fn it_stops_where_the_world_does() {
    let shipped = one("");
    let found = seen(&shipped, &field(), |around| {
        search(around, feet(50, 0, 0), to(feet(75, 0, 0)), MANY)
    });
    let Found::Part(way) = found else {
        panic!("{found:?}");
    };
    let last = way.last().unwrap();
    assert!(last.x > 60 * U, "{way:?}");
    assert!(way.iter().all(|at| at.x < 64 * U), "{way:?}");
}

#[test]
fn a_long_way_is_found_part_after_part() {
    let shipped = one("");
    let goal = to(feet(40, 0, 7));
    let (world, mut at) = (field(), feet(0, 0, 0));
    for _ in 0..20 {
        match seen(&shipped, &world, |around| search(around, at, goal, 60)) {
            Found::Whole(way) => {
                at = way.last().copied().unwrap_or(at);
                break;
            }
            Found::Part(way) => at = *way.last().unwrap(),
            Found::Nowhere => panic!("nowhere from {at:?}"),
        }
    }
    assert!(goal.is_met(at), "{at:?}");
}

#[test]
fn away_is_past_who_it_flees_when_there_is_no_other() {
    let shipped = one("");
    let mut world = field();
    for y in 0..2 {
        for (x, z) in ring(4) {
            world.set_block(BlockPos::new(x, y, z), shipped.stone());
        }
        world.set_block(BlockPos::new(4, y, 0), BlockId::AIR);
    }
    let from = feet(2, 0, 0);
    let goal = Goal::Away { from, far: 12 * U };
    let way = seen(&shipped, &world, |around| {
        whole(search(around, feet(-2, 0, 0), goal, MANY))
    });
    assert!(aside(*way.last().unwrap(), from) >= i64::from(12 * U));
}

/// Whatever it is asked, it ends, and reads no farther than it says.
#[test]
fn a_place_out_of_the_world_is_no_harm() {
    let shipped = one("");
    let world = field();
    // One whose body is not there never asks: nothing is loaded around it.
    let far = SubBlockPos::new(i32::MAX, i32::MIN, i32::MIN);
    for (from, goal) in [
        (feet(0, 0, 0), to(far)),
        (feet(900, 0, 0), to(feet(0, 0, 0))),
    ] {
        let found = seen(&shipped, &world, |around| search(around, from, goal, 300));
        assert!(!matches!(found, Found::Whole(_)), "{found:?}");
    }
}
