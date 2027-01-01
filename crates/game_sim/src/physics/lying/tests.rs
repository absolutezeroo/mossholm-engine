//! Stacks lying in the world: what they do on each kind of floor and in fluids, that they come to rest, and
//! that nothing leaves them inside a block. The blocks are the shipped pack's.

use std::sync::LazyLock;

use game_voxel::motion::{MAX_LYING_OUT, MAX_LYING_SHARE};
use game_voxel::{BlockId, ChunkPos, ChunkStorage, Face};
use proptest::prelude::*;

use super::*;

const U: i32 = SUB_BLOCK_UNITS;

static REGISTRY: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

fn id(name: &str) -> BlockId {
    let name = format!("mossholm_survival:{name}");
    REGISTRY
        .resolve_name(&name)
        .and_then(|full| REGISTRY.id_of(&full))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Chunks `-1..=0` on each axis, empty but for a floor of `block` whose top is y = 0.
fn floor(block: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), id(block));
        }
    }
    world
}

/// `body` until it rests, and after how many ticks.
fn settle(world: &VoxelWorld, body: LyingBody) -> (LyingBody, usize) {
    settle_as(world, body, &LyingMotion::DEFAULT)
}

/// The same for one that moves as `motion` says.
fn settle_as(world: &VoxelWorld, mut body: LyingBody, motion: &LyingMotion) -> (LyingBody, usize) {
    for ticks in 0..3_000 {
        let next = step_lying(world, &REGISTRY, &body, motion).expect("a loaded world");
        if next == body {
            return (body, ticks);
        }
        body = next;
    }
    panic!("never at rest: {body:?}");
}

fn middle(x: i32, y: i32, z: i32) -> SubBlockPos {
    SubBlockPos::new(x * U + U / 2, y * U, z * U + U / 2)
}

#[test]
fn it_falls_to_the_floor_and_rests() {
    let world = floor("stone");
    let (body, ticks) = settle(&world, LyingBody::still(middle(0, 4, 0)));
    assert_eq!(body.at, middle(0, 0, 0));
    assert!(body.grounded);
    assert!((10..60).contains(&ticks), "{ticks} ticks");
}

#[test]
fn a_throw_goes_ahead_of_the_eyes_and_stops_a_few_blocks_away() {
    let world = floor("stone");
    let eyes = SubBlockPos::new(U / 2, 13 * U / 8, U / 2);
    // Yaw 0 faces -Z.
    let (body, _) = settle(&world, LyingBody::thrown(eyes, 0, 0));
    assert_eq!((body.at.x, body.at.y), (U / 2, 0));
    let gone = eyes.z - body.at.z;
    assert!((U..5 * U).contains(&gone), "{gone}");
    // Straight up it comes back down on the thrower.
    let (up, _) = settle(&world, LyingBody::thrown(eyes, 0, 127));
    assert_eq!((up.at.x, up.at.y), (U / 2, 0));
    assert!((eyes.z - up.at.z).abs() < U / 8);
}

#[test]
fn a_slippery_floor_takes_it_farther() {
    let eyes = SubBlockPos::new(U / 2, 13 * U / 8, U / 2);
    let gone = |block| {
        let (body, _) = settle(&floor(block), LyingBody::thrown(eyes, 0, 0));
        eyes.z - body.at.z
    };
    // Only the end of its way is on the floor: 2.7 blocks in all, and 1.8 on ordinary ground.
    assert!(gone("ice") > gone("stone") + U / 2);
}

#[test]
fn a_belt_carries_it_until_something_stops_it() {
    let mut world = floor("stone");
    for z in -8..8 {
        world.set_block(BlockPos::new(0, 0, z), id("conveyor_belt"));
    }
    // A belt is a plate laid on the floor, two sixteenths thick.
    let start = SubBlockPos::new(U / 2, U / 8, U / 2);
    let mut body = LyingBody::still(start);
    for _ in 0..30 {
        body = step_lying(&world, &REGISTRY, &body, &LyingMotion::DEFAULT).expect("a loaded world");
    }
    let gone = (body.at.z - start.z).abs() + (body.at.x - start.x).abs();
    assert!(gone > 2 * U, "carried {gone}");
    // Against a wall it rests, though the floor goes on.
    for side in [-3, 3] {
        for across in -3..=3 {
            world.set_block(BlockPos::new(across, 0, side), id("stone"));
            world.set_block(BlockPos::new(side, 0, across), id("stone"));
        }
    }
    let (body, _) = settle(&world, LyingBody::still(start));
    assert_eq!(body.at.y, start.y);
}

#[test]
fn it_floats_at_the_surface() {
    let world = pond();
    let (sunk, _) = settle(&world, LyingBody::still(middle(0, 0, 0)));
    let (dropped, _) = settle(&world, LyingBody::still(middle(0, 7, 0)));
    for body in [sunk, dropped] {
        assert!(!body.grounded);
        assert!((3 * U..4 * U).contains(&body.at.y), "{:?}", body.at);
    }
}

/// Water over a floor, four blocks deep, with a rim of stone around it.
fn pond() -> VoxelWorld {
    let mut world = floor("stone");
    for y in 0..4 {
        for z in -5..5 {
            for x in -5..5 {
                let pos = BlockPos::new(x, y, z);
                if [-5, 4].contains(&x) || [-5, 4].contains(&z) {
                    world.set_block(pos, id("stone"));
                } else {
                    world.set_fluid(pos, id("water"));
                }
            }
        }
    }
    world
}

#[test]
fn an_item_says_how_much_of_it_is_out_of_the_water_or_that_it_sinks() {
    let world = pond();
    let rests = |floats| {
        let motion = LyingMotion {
            floats,
            ..LyingMotion::DEFAULT
        };
        settle_as(&world, LyingBody::still(middle(0, 6, 0)), &motion).0
    };
    let (low, high) = (rests(Some(0)), rests(Some(80)));
    assert!(high.at.y > low.at.y + HEIGHT / 2, "{high:?} and {low:?}");
    let sunk = rests(None);
    assert_eq!(sunk.at.y, 0);
    assert!(sunk.grounded);
}

#[test]
fn a_light_one_takes_its_time_and_one_that_weighs_nothing_stays_in_the_air() {
    let world = floor("stone");
    let falls = |gravity| {
        let motion = LyingMotion {
            gravity,
            ..LyingMotion::DEFAULT
        };
        settle_as(&world, LyingBody::still(middle(0, 12, 0)), &motion)
    };
    let (_, ordinary) = falls(100);
    let (light, ticks) = falls(10);
    assert_eq!(light.at, middle(0, 0, 0));
    assert!(ticks > 2 * ordinary, "{ticks} against {ordinary}");
    let (_, heavy) = falls(400);
    assert!(heavy < ordinary);
    assert_eq!(falls(0).0.at, middle(0, 12, 0));
}

#[test]
fn a_bouncy_one_comes_back_from_the_floor_and_from_a_wall() {
    let mut world = floor("stone");
    let motion = LyingMotion {
        bounce: 60,
        ..LyingMotion::DEFAULT
    };
    let mut body = LyingBody::still(middle(0, 4, 0));
    let mut most = 0;
    let mut landed = false;
    for _ in 0..200 {
        body = step_lying(&world, &REGISTRY, &body, &motion).expect("a loaded world");
        landed |= body.vel.y > 0;
        if landed {
            most = most.max(body.at.y);
        }
    }
    // 60 percent of the speed is a third of the height.
    assert!((U..2 * U).contains(&most), "{most}");
    for y in 0..4 {
        for x in -4..4 {
            world.set_block(BlockPos::new(x, y, -2), id("stone"));
        }
    }
    let thrown = LyingBody::thrown(SubBlockPos::new(U / 2, 2 * U, U / 2), 0, 0);
    let (back, _) = settle_as(&world, thrown, &motion);
    let (stops, _) = settle(&world, thrown);
    assert!(back.at.z > stops.at.z, "{back:?} and {stops:?}");
}

#[test]
fn how_long_it_slides_is_the_items_too() {
    let slid = |slides| {
        let motion = LyingMotion {
            slides,
            ..LyingMotion::DEFAULT
        };
        let start = LyingBody {
            at: middle(0, 0, 10),
            vel: SubBlockPos::new(0, 0, -U / 4),
            grounded: true,
        };
        start.at.z - settle_as(&floor("stone"), start, &motion).0.at.z
    };
    assert_eq!(slides(43_780, &LyingMotion::DEFAULT), 43_780);
    assert!(slid(0) < slid(100));
    assert!(slid(400) > 2 * slid(100));
}

#[test]
fn a_block_put_on_it_lets_it_out_by_the_nearest_free_side() {
    let mut world = floor("stone");
    world.set_block(BlockPos::new(0, 0, 0), id("stone"));
    let near_east = SubBlockPos::new(3 * U / 4, 0, U / 2);
    let (body, _) = settle(&world, LyingBody::still(near_east));
    assert_eq!(body.cell(), BlockPos::new(1, 0, 0));
    // That side closed, another; all four closed, the top.
    world.set_block(BlockPos::new(1, 0, 0), id("stone"));
    let (body, _) = settle(&world, LyingBody::still(near_east));
    assert_eq!(body.cell().y, 0);
    assert!(!overlaps_solid(&world, &REGISTRY, body.aabb()));
    for (x, z) in [(-1, 0), (0, -1), (0, 1)] {
        world.set_block(BlockPos::new(x, 0, z), id("stone"));
    }
    let (body, _) = settle(&world, LyingBody::still(near_east));
    assert_eq!(body.at.y, U);
}

#[test]
fn a_block_put_beside_it_only_moves_its_edge() {
    let mut world = floor("stone");
    for z in -4..4 {
        world.set_block(BlockPos::new(1, 0, z), id("stone"));
    }
    let across = SubBlockPos::new(U - 100, 0, U / 2);
    let (body, _) = settle(&world, LyingBody::still(across));
    assert_eq!(body.at, SubBlockPos::new(U - HALF_WIDTH, 0, U / 2));
}

#[test]
fn an_unloaded_chunk_holds_it() {
    let mut world = floor("stone");
    world.remove_chunk(ChunkPos::new(0, -1, 0));
    let resting = LyingBody::still(middle(1, 0, 1));
    assert_eq!(
        step_lying(&world, &REGISTRY, &resting, &LyingMotion::DEFAULT),
        None
    );
    let leaving = LyingBody {
        at: middle(0, 0, 31),
        vel: SubBlockPos::new(0, 0, U),
        grounded: false,
    };
    assert_eq!(
        step_lying(&floor("stone"), &REGISTRY, &leaving, &LyingMotion::DEFAULT),
        None
    );
}

#[test]
fn one_that_leaves_a_block_stays_within_its_cell_at_first() {
    for draw in [0, u32::MAX, 0x1234_5678] {
        let body = LyingBody::tossed(BlockPos::new(-3, 7, 5), draw);
        assert_eq!(body.cell(), BlockPos::new(-3, 7, 5));
        assert!(body.vel.x.abs() <= TOSS_SPREAD && body.vel.z.abs() <= TOSS_SPREAD);
    }
}

#[test]
fn one_that_a_block_throws_starts_beside_it_and_goes_away_from_it() {
    let cell = BlockPos::new(-3, 7, 5);
    let from = SubBlockPos::from_block(cell);
    let from = [from.x, from.y, from.z].map(|along| along + U / 2);
    for side in Face::ALL {
        for draw in [0, u32::MAX, 0x1234_5678] {
            let body = LyingBody::cast(cell, side, draw);
            assert_eq!(body.cell(), side.neighbor(cell));
            let next = SubBlockPos::new(
                body.at.x + body.vel.x,
                body.at.y + body.vel.y + HEIGHT / 2,
                body.at.z + body.vel.z,
            );
            let away = [next.x - from[0], next.y - from[1], next.z - from[2]];
            let ahead: i32 = (away.iter().zip(side.offset()))
                .map(|(at, way)| at * way)
                .sum();
            assert!(ahead > U, "{side:?}: {ahead}");
        }
    }
}

/// What sinks goes as fast whatever it weighs: a light one is not thrown back for ever by a floor that bounces.
#[test]
fn a_light_one_comes_to_rest_in_a_fluid_on_what_bounces() {
    let mut world = pond();
    world.set_block(BlockPos::new(1, 0, 2), id("slime_block"));
    for gravity in [1, 8, 50, 100, MAX_LYING_SHARE] {
        let motion = LyingMotion {
            gravity,
            floats: None,
            ..LyingMotion::DEFAULT
        };
        let (body, _) = settle_as(&world, LyingBody::still(middle(1, 3, 2)), &motion);
        assert!(body.grounded, "{gravity}");
        assert_eq!(body.at.y, U, "{gravity}");
    }
}

proptest! {
    /// Whatever stands around, it comes to rest outside every block, and the same way twice.
    #[test]
    fn it_always_comes_to_rest_outside_blocks(
        blocks in proptest::collection::vec((-3_i32..3, 0_i32..3, -3_i32..3, 0_usize..4), 0..40),
        yaw in any::<u16>(),
        pitch in any::<i8>(),
        x in 0..U, z in 0..U,
        ordinary in any::<bool>(),
        (gravity, bounce, slides) in (0..=MAX_LYING_SHARE, 0..=MAX_LYING_BOUNCE, 0..=MAX_LYING_SHARE),
        floats in proptest::option::of(0..=MAX_LYING_OUT),
        flooded in any::<bool>(),
    ) {
        let kinds = ["stone", "ice", "oak_planks", "slime_block"].map(id);
        let mut world = if flooded { pond() } else { floor("stone") };
        let motion = if ordinary {
            LyingMotion::DEFAULT
        } else {
            LyingMotion { gravity, floats, bounce, slides }
        };
        for (bx, by, bz, kind) in blocks {
            world.set_block(BlockPos::new(bx, by, bz), kinds[kind]);
        }
        let start = LyingBody::thrown(SubBlockPos::new(x, 5 * U, z), yaw, pitch);
        let (body, _) = settle_as(&world, start, &motion);
        prop_assert!(!overlaps_solid(&world, &REGISTRY, body.aabb()));
        prop_assert_eq!(body, settle_as(&world, start, &motion).0);
    }
}
