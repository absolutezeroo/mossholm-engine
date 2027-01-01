//! What the client makes of what it is told of lying stacks: the way between two messages, corrections that
//! are not seen, and a server that says anything.

use std::num::NonZeroU16;

use game_voxel::motion::LyingMotion;
use game_voxel::{BlockPos, ChunkPos, ChunkStorage};

use super::*;

const U: i32 = SUB_BLOCK_UNITS;

fn land() -> (VoxelWorld, BlockRegistry) {
    let blocks = game_content::test_support::shipped_registry();
    let stone = blocks.id_of("mossholm_survival:stone").unwrap();
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::default());
    }
    for z in 0..32 {
        for x in 0..32 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    (world, blocks)
}

fn stack(id: u32, at: SubBlockPos) -> LyingStack {
    LyingStack {
        id: LyingId(id),
        kind: ItemTypeId(1),
        count: NonZeroU16::new(5).unwrap(),
        at,
        vel: SubBlockPos::default(),
        points: None,
        improved: false,
    }
}

fn high() -> SubBlockPos {
    SubBlockPos::new(16 * U, 6 * U, 16 * U)
}

#[test]
fn one_that_comes_falls_by_itself_and_is_heard_once_on_the_ground() {
    let (world, blocks) = land();
    let mut lying = Lying::default();
    lying.told(LyingEvent::Came(stack(1, high())));
    assert_eq!(lying.happened[0].did, LyingDid::Comes);
    lying.happened.clear();
    for _ in 0..400 {
        lying.advance(1.0 / 60.0, (&world, &blocks, None));
    }
    let (_, lies, at) = lying.drawn().next().unwrap();
    assert!(!lies.moves);
    assert_eq!(at, Vec3::new(16.0, 0.0, 16.0));
    let did: Vec<_> = lying.happened.iter().map(|one| one.did).collect();
    assert_eq!(did, [LyingDid::Lands]);
}

#[test]
fn a_correction_fades_and_a_far_one_jumps() {
    let (world, blocks) = land();
    let mut lying = Lying::default();
    lying.told(LyingEvent::Here(stack(
        1,
        SubBlockPos::new(16 * U, 0, 16 * U),
    )));
    let near = SubBlockPos::new(17 * U, 0, 16 * U);
    let id = LyingId(1);
    lying.told(LyingEvent::Rests { id, at: near });
    let drawn = |lying: &Lying| lying.drawn().next().unwrap().2;
    assert_eq!(drawn(&lying), Vec3::new(16.0, 0.0, 16.0));
    for _ in 0..120 {
        lying.advance(1.0 / 60.0, (&world, &blocks, None));
    }
    assert!((drawn(&lying) - Vec3::new(17.0, 0.0, 16.0)).length() < 0.01);
    let far = SubBlockPos::new(25 * U, 0, 16 * U);
    lying.told(LyingEvent::Rests { id, at: far });
    assert_eq!(drawn(&lying), Vec3::new(25.0, 0.0, 16.0));
}

#[test]
fn what_is_taken_flies_and_what_is_left_stays() {
    let mut lying = Lying::default();
    lying.told(LyingEvent::Here(stack(1, high())));
    let (id, to) = (LyingId(1), high());
    lying.told(LyingEvent::Taken { id, to, left: 2 });
    assert_eq!(lying.drawn().next().unwrap().1.count, 2);
    assert_eq!(lying.flying().next().unwrap().1.count, 3);
    lying.told(LyingEvent::Taken { id, to, left: 0 });
    assert_eq!((lying.drawn().count(), lying.flying().count()), (0, 2));
    lying.arrive(|_| 0.0);
    assert_eq!(lying.flying().count(), 0);
}

/// Unknown stacks, places outside the world, speeds nothing has: nothing of it is kept, nothing panics.
#[test]
fn a_server_may_say_anything() {
    let (world, blocks) = land();
    let mut lying = Lying::default();
    let id = LyingId(9);
    let nowhere = SubBlockPos::new(i32::MAX, i32::MIN, i32::MAX);
    for event in [
        LyingEvent::Moves {
            id,
            at: high(),
            vel: nowhere,
        },
        LyingEvent::Rests { id, at: nowhere },
        LyingEvent::Taken {
            id,
            to: nowhere,
            left: 1,
        },
        LyingEvent::Gone {
            id,
            why: LyingEnd::Destroyed,
        },
        LyingEvent::Came(stack(9, nowhere)),
        LyingEvent::Here(LyingStack {
            vel: nowhere,
            ..stack(9, high())
        }),
    ] {
        lying.told(event);
        lying.advance(10.0, (&world, &blocks, None));
        assert_eq!(lying.drawn().count(), 0, "{event:?}");
    }
    // Taken by someone nowhere: gone, and flying to nobody.
    lying.told(LyingEvent::Here(stack(9, high())));
    lying.told(LyingEvent::Taken {
        id,
        to: nowhere,
        left: 0,
    });
    assert_eq!((lying.drawn().count(), lying.flying().count()), (0, 0));
}

/// Stuck, it stays as it points, in the air as far as the ground is concerned, until it is said to go.
#[test]
fn a_stuck_one_points_and_does_not_fall() {
    let (world, blocks) = land();
    let mut lying = Lying::default();
    // A quarter of a turn: to -X, and up.
    let points = |yaw, pitch| Some(Points { yaw, pitch });
    for (id, points, way) in [
        (1, points(16_384, 0), Vec3::NEG_X),
        (2, points(0, 127), Vec3::Y),
        (3, points(0, -127), Vec3::NEG_Y),
    ] {
        lying.told(LyingEvent::Came(LyingStack {
            points,
            ..stack(id, high())
        }));
        let lies = &lying.stacks[&LyingId(id)];
        assert!((lies.points.unwrap() - way).length() < 1e-5, "{lies:?}");
    }
    for _ in 0..60 {
        lying.advance(1.0 / 60.0, (&world, &blocks, None));
    }
    assert!(
        lying
            .drawn()
            .all(|(_, _, at)| at == Vec3::new(16.0, 6.0, 16.0))
    );
    let (id, at, vel) = (LyingId(1), high(), SubBlockPos::default());
    lying.told(LyingEvent::Moves { id, at, vel });
    for _ in 0..200 {
        lying.advance(1.0 / 60.0, (&world, &blocks, None));
    }
    let lies = &lying.stacks[&id];
    assert!(lies.points.is_none() && lies.body.grounded, "{lies:?}");
}

/// Thousands that move: every frame has its share of them, none has them all, and each goes the way the
/// server's do, a tick at a time, whoever stepped it.
#[test]
fn many_are_stepped_in_turn_and_all_as_far() {
    const MANY: u32 = 4000;
    ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
    let (world, blocks) = land();
    let mut lying = Lying::default();
    // Too high to come down in what follows.
    let start = SubBlockPos::new(16 * U, 30 * U, 16 * U);
    for id in 0..MANY {
        lying.told(LyingEvent::Here(stack(id, start)));
    }
    let bodies = |lying: &Lying| lying.stacks.values().map(|lies| lies.body).collect();
    let mut before: Vec<LyingBody> = bodies(&lying);
    // Eight frames a tick, for ten ticks.
    for frame in 0..80 {
        lying.advance(1.0 / 240.0, (&world, &blocks, None));
        let now: Vec<LyingBody> = bodies(&lying);
        let stepped = before.iter().zip(&now).filter(|(a, b)| a != b).count();
        assert!((450..=550).contains(&stepped), "{stepped} in frame {frame}");
        before = now;
    }
    let mut way = LyingBody::still(start);
    for _ in 0..10 {
        way = step_lying(&world, &blocks, &way, &LyingMotion::DEFAULT).unwrap();
    }
    assert!(before.iter().all(|body| *body == way));
}
