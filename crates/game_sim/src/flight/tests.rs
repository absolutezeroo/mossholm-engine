//! The way of what flies: nothing jumped over at any speed, thrown back and let through as its file says, stopped by the
//! edge of what is loaded, and the bodies on it in the order they are met.

use std::sync::LazyLock;

use game_content::projectiles::Bounces;
use game_voxel::{BlockId, ChunkPos, ChunkStorage};
use proptest::prelude::*;

use super::*;

const U: i32 = SUB_BLOCK_UNITS;

static REGISTRY: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

fn id(name: &str) -> BlockId {
    let full = format!("mossholm_survival:{name}");
    let full = REGISTRY.resolve_name(&full).unwrap();
    REGISTRY.id_of(&full).unwrap()
}

/// Chunks `-1..=0` on each axis, empty.
fn air() -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    world
}

/// One that goes straight ahead, a tenth of a block wide.
fn straight() -> Flight {
    Flight {
        gravity: 0,
        drag: 0,
        size: U / 10,
        lasts_ms: 60_000,
        bounces: None,
        through: Vec::new(),
        shows: None,
    }
}

fn at(x: i32, y: i32, z: i32) -> SubBlockPos {
    SubBlockPos::new(x, y, z)
}

fn going(from: SubBlockPos, vel: SubBlockPos) -> FlightBody {
    FlightBody {
        at: from,
        vel,
        bounced: 0,
    }
}

/// Until it ends, after `most` ticks at most.
fn fly(
    world: &VoxelWorld,
    mut body: FlightBody,
    flight: &Flight,
    most: usize,
) -> Option<FlightTurn> {
    for _ in 0..most {
        let turn = step_flight(world, &REGISTRY, &body, flight)?;
        if turn.met.is_some_and(|met| met.ends) {
            return Some(turn);
        }
        body = turn.body;
    }
    None
}

#[test]
fn it_leaves_the_eyes_the_way_they_look() {
    let look = |yaw: u16, pitch: i8| {
        let input = MoveInput {
            yaw,
            pitch,
            ..MoveInput::default()
        };
        FlightBody::thrown(at(1, 2, 3), input, 30_000, (0, 7)).vel
    };
    // 30 blocks a second are one a tick. Yaw 0 looks to -Z.
    assert_eq!(look(0, 0), at(0, 0, -U));
    assert_eq!(look(1 << 14, 0), at(-U, 0, 0));
    assert_eq!(look(0, 127), at(0, U, 0));
}

#[test]
fn it_goes_astray_within_its_spread() {
    let one = |draw: u32| {
        let input = MoveInput::default();
        FlightBody::thrown(at(0, 0, 0), input, 30_000, (10_000, draw)).vel
    };
    // The sine of ten degrees is 0.174.
    let most = U * 175 / 1000;
    let draws = [0, u32::MAX, 0xffff, 0xffff_0000, 0x1234_5678];
    for draw in draws {
        let vel = one(draw);
        assert!(
            vel.x.abs() <= most && vel.y.abs() <= most,
            "{draw:#x}: {vel:?}"
        );
        assert!(vel.z < 0);
    }
    assert_ne!(one(0), one(u32::MAX));
}

#[test]
fn weight_and_air_bend_its_way() {
    let world = air();
    let mut flight = straight();
    let start = going(at(U / 2, 20 * U, U / 2), at(0, 0, -U / 2));
    let turn = step_flight(&world, &REGISTRY, &start, &flight).unwrap();
    assert_eq!(turn.body.vel, start.vel);
    assert_eq!(turn.body.at, at(U / 2, 20 * U, 0));
    flight.gravity = 100;
    flight.drag = 10;
    let turn = step_flight(&world, &REGISTRY, &start, &flight).unwrap();
    assert!(turn.body.vel.y < 0, "{turn:?}");
    assert!(turn.body.vel.z > start.vel.z, "{turn:?}");
}

#[test]
fn a_wall_stops_it_on_the_side_it_met() {
    let mut world = air();
    let wall = BlockPos::new(0, 5, -10);
    world.set_block(wall, id("stone"));
    let from = going(at(U / 2, 5 * U + U / 2, U / 2), at(0, 0, -3 * U));
    let turn = fly(&world, from, &straight(), 9).unwrap();
    let met = turn.met.unwrap();
    assert_eq!((met.cell, met.face), (wall, Face::PosZ));
    assert_eq!(met.vel, from.vel);
    // Against it: its front is not in it, and not a step away.
    let front = turn.body.at.z - U / 20;
    assert!((-9 * U..=-9 * U + STEP).contains(&front), "{front}");
    assert_eq!(turn.body.vel, SubBlockPos::default());
}

#[test]
fn it_is_stopped_at_once_from_within_a_block() {
    let mut world = air();
    world.set_block(BlockPos::new(0, 5, 0), id("stone"));
    let inside = going(at(U / 2, 5 * U + U / 2, U / 2), at(0, 0, -U));
    let turn = step_flight(&world, &REGISTRY, &inside, &straight()).unwrap();
    assert_eq!(turn.body.at, inside.at);
    assert_eq!(turn.met.unwrap().face, Face::PosZ);
}

#[test]
fn it_bounces_as_often_as_it_may_then_ends() {
    let mut world = air();
    for x in -32..32 {
        for z in -32..32 {
            world.set_block(BlockPos::new(x, 0, z), id("stone"));
        }
    }
    let flight = Flight {
        gravity: 100,
        bounces: Some(Bounces {
            percent: 50,
            times: 2,
        }),
        ..straight()
    };
    let mut body = going(at(U / 2, 3 * U, U / 2), at(U / 10, -U, 0));
    let mut met = Vec::new();
    for _ in 0..300 {
        let turn = step_flight(&world, &REGISTRY, &body, &flight).unwrap();
        body = turn.body;
        let Some(there) = turn.met else {
            continue;
        };
        assert_eq!(there.face, Face::PosY);
        met.push(there.ends);
        if there.ends {
            break;
        }
        assert!(body.vel.y > 0 && body.vel.y <= there.vel.y.abs() / 2);
        assert!(body.vel.x > 0);
    }
    assert_eq!(met, [false, false, true]);
}

#[test]
fn what_its_file_names_does_not_stop_it() {
    let mut world = air();
    for x in -3..=3 {
        world.set_block(BlockPos::new(x, 5, -4), id("glass"));
        world.set_block(BlockPos::new(x, 5, -8), id("stone"));
    }
    let from = going(at(U / 2, 5 * U + U / 2, U / 2), at(0, 0, -U));
    let first = |flight: &Flight| fly(&world, from, flight, 30).unwrap().met.unwrap().cell.z;
    assert_eq!(first(&straight()), -4);
    let mut flight = straight();
    let glass = REGISTRY.block_type(id("glass")).unwrap();
    flight.through = vec![REGISTRY.type_name(glass).unwrap().to_owned()];
    assert_eq!(first(&flight), -8);
}

#[test]
fn it_waits_at_the_edge_of_what_is_loaded_and_ends_at_that_of_the_world() {
    let world = air();
    let edge = going(at(31 * U, 5 * U, U / 2), at(3 * U, 0, 0));
    assert_eq!(step_flight(&world, &REGISTRY, &edge, &straight()), None);

    let mut world = air();
    let low = BlockPos::new(0, game_voxel::WORLD_MIN_Y, 0);
    world.insert_chunk(low.chunk(), ChunkStorage::default());
    let falls = going(at(U / 2, low.y * U + 2 * U, U / 2), at(0, -3 * U, 0));
    let met = step_flight(&world, &REGISTRY, &falls, &straight())
        .unwrap()
        .met;
    assert_eq!(met.unwrap().face, Face::PosY);
}

#[test]
fn the_bodies_on_its_way_are_met_in_order_and_none_is_jumped_over() {
    let body = |z: i32| Aabb::from_feet(at(0, 0, z * U), U / 4, 2 * U);
    let way = (at(0, U, 0), at(0, U, -10 * U));
    let met = flown_into(
        way,
        U / 10,
        [(3, body(-9)), (1, body(-2)), (2, body(-2)), (4, body(3))],
    );
    let who: Vec<_> = met.iter().map(|(who, _)| *who).collect();
    assert_eq!(who, [1, 2, 3]);
    // Where its front touches the first.
    let far = met[0].1.z;
    assert!((far + 2 * U - U / 4 - U / 20).abs() <= 2, "{far}");
    // Beside it, or beyond where it goes.
    let beside = Aabb::from_feet(at(U, 0, -2 * U), U / 4, 2 * U);
    assert_eq!(flown_into(way, U / 10, [(1, beside), (2, body(-11))]), []);
    // One in which it stands is met at once.
    let still = (at(0, U, 0), at(0, U, 0));
    assert_eq!(flown_into(still, U / 10, [(1, body(0))]), [(1, still.0)]);
}

proptest! {
    /// Shut in a room, it never leaves it: whatever its size, its speed and its way, no wall of one block is jumped over.
    #[test]
    fn nothing_leaves_a_closed_room(
        yaw in any::<u16>(),
        pitch in any::<i8>(),
        speed in 1_000_u32..=100_000,
        size in U / 20..=U / 2,
        gravity in 0_u16..=300,
        percent in 1_u8..=100,
    ) {
        let mut world = air();
        let stone = id("stone");
        for a in -5..=5 {
            for b in -5..=5 {
                for wall in [-5, 5] {
                    world.set_block(BlockPos::new(a, b, wall), stone);
                    world.set_block(BlockPos::new(a, wall, b), stone);
                    world.set_block(BlockPos::new(wall, a, b), stone);
                }
            }
        }
        let flight = Flight {
            gravity,
            size,
            bounces: Some(Bounces { percent, times: 16 }),
            ..straight()
        };
        let input = MoveInput { yaw, pitch, ..MoveInput::default() };
        let mut body = FlightBody::thrown(at(U / 2, U / 2, U / 2), input, speed, (0, 0));
        for _ in 0..120 {
            let turn = step_flight(&world, &REGISTRY, &body, &flight).unwrap();
            // The same again, from the same.
            prop_assert_eq!(step_flight(&world, &REGISTRY, &body, &flight), Some(turn));
            body = turn.body;
            let cell = body.at.block();
            for along in [cell.x, cell.y, cell.z] {
                prop_assert!((-4..=4).contains(&along), "{:?}", body);
            }
            if turn.met.is_some_and(|met| met.ends) {
                break;
            }
        }
    }
}

/// How near `body` comes to `to` on its way, in units.
fn nearest(mut body: FlightBody, to: SubBlockPos, flight: &Flight) -> i64 {
    let world = air();
    let mut near = i64::MAX;
    for _ in 0..300 {
        let Some(turn) = step_flight(&world, &REGISTRY, &body, flight) else {
            break;
        };
        // Along the segment of the tick, and not at its ends alone.
        for part in 0..=16 {
            let along = |from: i32, to: i32| i64::from(from) + i64::from(to - from) * part / 16;
            let far = [
                along(body.at.x, turn.body.at.x) - i64::from(to.x),
                along(body.at.y, turn.body.at.y) - i64::from(to.y),
                along(body.at.z, turn.body.at.z) - i64::from(to.z),
            ];
            near = near.min(far.iter().map(|d| d * d).sum::<i64>().isqrt());
        }
        body = turn.body;
    }
    near
}

/// Whatever it weighs and however the air slows it, up or down, it gets there.
#[test]
fn one_that_is_aimed_gets_there() {
    let from = at(-10 * U, 0, 3 * U);
    for (gravity, drag) in [(0, 0), (100, 1), (60, 0), (150, 2)] {
        let flight = Flight {
            gravity,
            drag,
            ..straight()
        };
        for to in [
            at(8 * U, 0, 3 * U),
            at(0, 6 * U, -9 * U),
            at(-4 * U, -9 * U, 12 * U),
            at(-10 * U, 7 * U, 3 * U),
        ] {
            let body = FlightBody::aimed((from, to), 20_000, &flight, (0, 0, 7));
            let near = nearest(body, to, &flight);
            assert!(near < i64::from(U) / 4, "{gravity} {drag} {to:?}: {near}");
        }
    }
}

/// What the air stops on its way is thrown straight at it all the same, no faster than it is thrown.
#[test]
fn one_that_cannot_get_there_goes_straight() {
    let (from, to) = (at(0, 0, 0), at(12 * U, 0, 0));
    let flight = Flight {
        gravity: 100,
        drag: 10,
        ..straight()
    };
    let vel = FlightBody::aimed((from, to), 20_000, &flight, (0, 0, 32_768)).vel;
    assert_eq!((vel.y, vel.z), (0, 0));
    assert_eq!(vel.x, 20 * U / 30);
}

/// To the left as it looks, by the angle that is said, and astray by no more than it may.
#[test]
fn one_that_is_aimed_aside_goes_there() {
    let (from, to) = (at(0, 0, 0), at(0, 0, -10 * U));
    let aimed = |aside, spread, draw| {
        FlightBody::aimed((from, to), 30_000, &straight(), (aside, spread, draw)).vel
    };
    let (left, right) = (aimed(6_000, 0, 0), aimed(-6_000, 0, 0));
    assert_eq!((left.x, left.z), (-right.x, right.z));
    // The tangent of six degrees is a tenth, and a bit.
    assert!((left.x * 1000 / left.z - 104).abs() < 3, "{left:?}");
    for draw in [0, u32::MAX, 0x00FF_7F00, 12_345] {
        let astray = aimed(0, 6_000, draw);
        assert!(astray.x.abs() <= left.x.abs() + 1, "{astray:?}");
        assert!(astray.y.abs() <= left.x.abs() + 1, "{astray:?}");
    }
}
