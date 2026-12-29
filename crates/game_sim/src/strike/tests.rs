//! Who a blow strikes: in what order, never too far, beside, nor through a block.

use game_voxel::{BlockPos, ChunkPos, ChunkStorage};
use proptest::prelude::*;

use super::*;
use crate::physics::player::tests::{floor_world, input, standing};
use crate::test_app::{STONE, test_registry};
use crate::{BodyMotion, step_player};

const U: i32 = SUB_BLOCK_UNITS;
const ONE: NonZeroU8 = NonZeroU8::MIN;
const MANY: NonZeroU8 = NonZeroU8::MAX;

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

/// The eyes of all these blows, in the middle of a cell.
fn eyes() -> SubBlockPos {
    SubBlockPos::new(U / 2, U + U / 2, U / 2)
}

/// Yaw 0 looks to -Z.
fn blow(arc: u16) -> Blow {
    Blow {
        eyes: eyes(),
        yaw: 0,
        pitch: 0,
        reach: 3 * U,
        arc,
    }
}

/// A body two blocks high whose middle is `aside` to the right and `ahead` of the eyes, in blocks and tenths.
fn body(aside: i32, ahead: i32) -> Aabb {
    let feet = SubBlockPos::new(U / 2 + aside * U / 10, U / 2, U / 2 - ahead * U / 10);
    Aabb::from_feet(feet, 3 * U / 10, 2 * U)
}

fn who(world: &VoxelWorld, blow: &Blow, bodies: &[(u32, Aabb)], most: NonZeroU8) -> Vec<u32> {
    let struck = struck(world, test_registry(), blow, bodies.iter().copied(), most);
    struck.iter().map(|struck| struck.who).collect()
}

#[test]
fn the_one_aimed_at_comes_before_a_nearer_one_beside() {
    let bodies = [(1, body(8, 12)), (2, body(0, 25)), (3, body(0, 32))];
    assert_eq!(who(&air(), &blow(90), &bodies, MANY), [2, 3, 1]);
    assert_eq!(who(&air(), &blow(90), &bodies, ONE), [2]);
}

#[test]
fn without_an_arc_only_the_line_of_the_view_strikes() {
    let bodies = [(1, body(5, 15))];
    assert!(who(&air(), &blow(0), &bodies, MANY).is_empty());
    assert_eq!(who(&air(), &blow(90), &bodies, MANY), [1]);
    // The line goes through its edge.
    assert_eq!(who(&air(), &blow(0), &[(1, body(2, 15))], MANY), [1]);
}

#[test]
fn an_arc_has_two_sides_and_nothing_behind() {
    let sides = [(1, body(12, 12)), (2, body(-12, 12)), (3, body(0, -12))];
    assert!(who(&air(), &blow(30), &sides, MANY).is_empty());
    assert_eq!(who(&air(), &blow(120), &sides, MANY), [1, 2]);
    assert_eq!(who(&air(), &blow(360), &sides, MANY), [3, 1, 2]);
}

#[test]
fn it_goes_no_farther_than_its_reach() {
    // Its near side is 3 tenths before its middle.
    assert_eq!(who(&air(), &blow(0), &[(1, body(0, 32))], ONE), [1]);
    assert!(who(&air(), &blow(0), &[(1, body(0, 34))], ONE).is_empty());
    assert!(who(&air(), &blow(90), &[(1, body(0, 34))], ONE).is_empty());
}

#[test]
fn it_follows_where_the_attacker_looks() {
    let left = body(-20, 0);
    let turned = Blow {
        // A quarter of a turn, counter-clockwise seen from above.
        yaw: 16_384,
        ..blow(0)
    };
    assert_eq!(who(&air(), &turned, &[(1, left)], ONE), [1]);
    let below = Aabb::from_feet(SubBlockPos::new(U / 2, -U, U / 2), U / 4, U);
    let down = Blow {
        pitch: i8::MIN,
        ..blow(0)
    };
    assert_eq!(who(&air(), &down, &[(1, below)], ONE), [1]);
    let up = Blow {
        pitch: 127,
        ..blow(0)
    };
    assert!(who(&air(), &up, &[(1, below)], ONE).is_empty());
}

#[test]
fn one_inside_the_attacker_is_struck() {
    assert_eq!(who(&air(), &blow(0), &[(1, body(0, 0))], ONE), [1]);
}

#[test]
fn a_block_on_the_way_hides_and_the_next_is_struck_instead() {
    let mut world = air();
    world.set_block(BlockPos::new(0, 1, -1), STONE);
    let ahead = (1, body(0, 25));
    let aside = (2, body(12, 5));
    assert!(who(&world, &blow(0), &[ahead], ONE).is_empty());
    assert_eq!(who(&world, &blow(180), &[ahead, aside], ONE), [2]);
}

/// Struck slantwise at the edge that touches the block it leans on, it is there to be struck, not the block.
#[test]
fn one_that_leans_on_a_block_is_not_hidden_by_it() {
    let mut world = air();
    world.set_block(BlockPos::new(1, 1, -2), STONE);
    // Its right side is where the block begins, at x = 1.
    let feet = SubBlockPos::new(3 * U / 4, U / 2, -3 * U / 2);
    let leans = Aabb::from_feet(feet, U / 4, 2 * U);
    let turned = Blow {
        // Past its right side, a twelfth of a turn from -Z.
        yaw: 60_000,
        ..blow(120)
    };
    assert_eq!(who(&world, &turned, &[(1, leans)], ONE), [1]);
}

#[test]
fn what_is_not_loaded_hides() {
    assert!(who(&VoxelWorld::default(), &blow(0), &[(1, body(0, 15))], ONE).is_empty());
}

#[test]
fn two_as_near_are_told_apart_by_their_names() {
    let same = body(0, 15);
    assert_eq!(who(&air(), &blow(0), &[(7, same), (3, same)], MANY), [3, 7]);
}

proptest! {
    /// Whatever is asked, nobody is touched past the reach, nor outside of its own box; and a wider arc never
    /// strikes fewer.
    #[test]
    fn nobody_is_struck_past_the_reach(
        yaw: u16,
        pitch: i8,
        reach in 0..8 * U,
        arc in 0_u16..=360,
        places in proptest::collection::vec((-8 * U..8 * U, -8 * U..8 * U, -8 * U..8 * U), 0..12),
    ) {
        let world = air();
        let bodies: Vec<(usize, Aabb)> = (places.iter().enumerate())
            .map(|(who, &(x, y, z))| (who, Aabb::from_feet(SubBlockPos::new(x, y, z), U / 3, 2 * U)))
            .collect();
        let blow = Blow { eyes: eyes(), yaw, pitch, reach, arc };
        let found = struck(&world, test_registry(), &blow, bodies.iter().copied(), MANY);
        for one in &found {
            // The line's length is right to a thousandth: the table of sines has 16 bits.
            let far = length(from_to(eyes(), one.at));
            prop_assert!(far <= i64::from(reach) + i64::from(reach) / 1000 + 2, "{far} past {reach}");
            let (_, body) = bodies[one.who];
            let off = length(from_to(within(body, one.at), one.at));
            prop_assert!(off <= 4, "{off} out of its box");
        }
        let round = Blow { arc: 360, ..blow };
        let all = struck(&world, test_registry(), &round, bodies.iter().copied(), MANY);
        prop_assert!(found.iter().all(|one| all.iter().any(|other| other.who == one.who)));
    }
}

/// The next blow of a chain, up to the last tick it may, then the first again.
#[test]
fn a_chain_is_followed_in_time() {
    let blow = |every_ms| game_content::items::StrikeBlow {
        arc: 0,
        every_ms,
        lands_ms: 0,
    };
    let strikes = Strikes {
        reach: 3 * U,
        chain_ms: 600,
        blows: vec![blow(500), blow(1000)],
    };
    assert_eq!(next_blow(&strikes, None, Tick(9)), 0);
    let after = |number, ticks: u32| {
        // Over the end of the count of ticks too.
        let since = Tick(u32::MAX - 3);
        let now = Tick(since.0.wrapping_add(ticks));
        // What the hands took for it, not what its file says: here the same.
        next_blow(
            &strikes,
            Some((since, number, 15 * (number as u32 + 1))),
            now,
        )
    };
    assert_eq!([after(0, 15), after(0, 33), after(0, 34)], [1, 1, 0]);
    assert_eq!([after(1, 30), after(1, 48), after(1, 49)], [0, 0, 0]);
    assert_eq!(after(2, 1), 0, "a place it does not have");
    let slowed = |ticks| next_blow(&strikes, Some((Tick(0), 0, 30)), Tick(ticks));
    assert_eq!([slowed(48), slowed(49)], [1, 0], "by slower hands");
}

/// Away from who strikes, off the ground, and it comes to rest again: a slight blow about half a block farther.
#[test]
fn a_push_sends_away_and_lets_go() {
    let world = floor_world();
    let goes = |speed: u16| {
        let mut body = standing();
        let start = body.pos;
        let from = SubBlockPos::new(start.x + 2 * U, start.y, start.z);
        push_away(&mut body, (from, 0), speed);
        assert!(body.vel.x < 0 && body.vel.z == 0);
        assert!(body.vel.y > 0 && !body.movement.on_ground);
        let mut highest = 0;
        for _ in 0..40 {
            step_player(
                &mut body,
                &BodyMotion::DEFAULT,
                input(0, 0),
                &world,
                test_registry(),
            );
            highest = highest.max(body.pos.y - start.y);
        }
        assert_eq!((body.vel, body.pos.y), (SubBlockPos::default(), start.y));
        assert!((1..U / 4).contains(&highest), "{highest}");
        start.x - body.pos.x
    };
    let (slight, strong) = (goes(3000), goes(6000));
    assert!((U / 3..U).contains(&slight), "{slight}");
    assert!((slight * 3 / 2..2 * U).contains(&strong), "{strong}");
}

/// Failed otherwise: struck again before it was down, it went up for ever.
#[test]
fn quick_blows_do_not_carry_a_body_up() {
    let world = floor_world();
    let mut body = standing();
    let mut highest = 0;
    for tick in 0..60 {
        if tick % 3 == 0 {
            // To and fro, or it would leave the floor.
            let (here, yaw) = (body.pos, if tick % 2 == 0 { 0 } else { 32_768 });
            push_away(&mut body, (here, yaw), 3000);
        }
        step_player(
            &mut body,
            &BodyMotion::DEFAULT,
            input(0, 0),
            &world,
            test_registry(),
        );
        highest = highest.max(body.pos.y);
    }
    assert!((1..U / 4).contains(&highest), "{highest}");
}

#[test]
fn a_push_from_the_same_place_goes_the_way_one_looks() {
    let mut body = standing();
    let here = body.pos;
    push_away(&mut body, (here, 0), 3000);
    assert!(body.vel.x == 0 && body.vel.z < 0, "{:?}", body.vel);
    // Nothing at all without a push.
    let mut still = standing();
    push_away(&mut still, (here, 0), 0);
    assert_eq!(still, standing());
}

proptest! {
    /// However many push it, from wherever, it goes no faster than the strongest blow says, nor up by their sum.
    #[test]
    fn pushes_add_up_within_their_bound(
        from in proptest::collection::vec((any::<i32>(), any::<i32>(), any::<i32>(), any::<u16>(), 0..=MAX_PUSH), 1..20),
    ) {
        let mut body = standing();
        for (x, y, z, yaw, speed) in from {
            push_away(&mut body, (SubBlockPos::new(x, y, z), yaw), speed);
            let flat = length([body.vel.x.into(), 0, body.vel.z.into()]);
            prop_assert!(flat <= i64::from(per_tick(MAX_PUSH)) + 2, "{flat}");
            prop_assert!((0..=per_tick(PUSH_UP)).contains(&body.vel.y));
        }
    }
}
