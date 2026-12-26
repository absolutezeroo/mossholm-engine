//! The rules a pack may turn on for a body and the engine's own has off (ADR 0055, bodies step 7).

use game_content::bodies::EdgeGuard;
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};

use super::*;
use crate::physics::body::{AirMotion, FallMotion, JumpMotion};

const FORWARD: u8 = MoveInput::FORWARD;
const SPRINT: u8 = MoveInput::SPRINT;
const OWN: BodyMotion = BodyMotion::DEFAULT;

/// `state` after `ticks` ticks of `buttons` at `yaw`, each given to `see`.
fn run_as(
    body: &BodyMotion,
    mut state: PlayerState,
    (yaw, buttons): (u16, u8),
    ticks: u32,
    world: &VoxelWorld,
    mut see: impl FnMut(&PlayerState),
) -> PlayerState {
    for _ in 0..ticks {
        let input = input(yaw, buttons);
        super::super::step_player(&mut state, body, input, world, test_registry());
        see(&state);
    }
    state
}

fn walking(change: impl FnOnce(&mut WalkMotion)) -> BodyMotion {
    let mut walk = OWN.walk;
    change(&mut walk);
    BodyMotion { walk, ..OWN }
}

/// Half as fast back and a quarter to each side, ahead as before, whatever the way it looks.
#[test]
fn a_body_walks_slower_backward_and_sideways() {
    let world = floor_world();
    let body = walking(|walk| {
        walk.backward = Q16_ONE / 2;
        walk.sideways = Q16_ONE / 4;
    });
    let speed = |body: &BodyMotion, held| {
        let end = run_as(body, standing(), held, 25, &world, |_| {});
        horizontal_speed_sq(&end).isqrt()
    };
    for yaw in [0, 0x4000, 0x8000] {
        let full = speed(&OWN, (yaw, FORWARD));
        assert_eq!(speed(&body, (yaw, FORWARD)), full);
        for (button, share) in [
            (MoveInput::BACK, 2),
            (MoveInput::LEFT, 4),
            (MoveInput::RIGHT, 4),
        ] {
            let slower = speed(&body, (yaw, button));
            assert!((slower * share - full).abs() <= 12, "{slower} for {full}");
        }
    }
}

/// It slides longer once the keys go, and walks as before while they are held.
#[test]
fn a_body_stops_in_its_own_time() {
    let world = floor_world();
    let icy = walking(|walk| walk.stop_momentum = 60_000);
    let walk = |body| run_as(body, standing(), (0, FORWARD), 20, &world, |_| {});
    let (own, slider) = (walk(&OWN), walk(&icy));
    assert_eq!(own, slider);
    let slide = |body| {
        let end = run_as(body, own, (0, NONE), 60, &world, |_| {});
        assert_eq!(end.vel.z, 0);
        own.pos.z - end.pos.z
    };
    assert!(slide(&icy) > 4 * slide(&OWN));
}

/// Over the same speed on the ground, in the air its sprint pushes it and its sneaking holds it.
#[test]
fn a_body_steers_in_the_air_by_its_pace() {
    let world = chunks_world(&[-1, 0], &[-1, 0], None);
    let body = BodyMotion {
        air: AirMotion {
            sprint_accel: 2 * OWN.air.accel,
            sneak_accel: 0,
            ..OWN.air
        },
        ..OWN
    };
    let mut start = standing();
    start.pos.y = 30 * U;
    start.movement = MoveState::default();
    let speed = |buttons| -run_as(&body, start, (0, buttons), 15, &world, |_| {}).vel.z;
    let plain = speed(FORWARD);
    assert!(speed(FORWARD | SPRINT) > 3 * plain / 2);
    assert_eq!(speed(FORWARD | MoveInput::SNEAK), 0);
}

/// Pulled harder on its way down only: it rises as high, and lands sooner.
#[test]
fn a_heavier_fall_leaves_the_jump_as_high() {
    let world = floor_world();
    let heavy = BodyMotion {
        fall: FallMotion {
            falling: 2 * OWN.fall.falling,
            ..OWN.fall
        },
        ..OWN
    };
    let jump = |body: &BodyMotion| {
        let (mut top, mut airborne) = (0, 0);
        run_as(
            body,
            standing(),
            (0, MoveInput::JUMP),
            60,
            &world,
            |state| {
                top = top.max(state.pos.y);
                airborne += u32::from(!state.movement.on_ground);
            },
        );
        (top, airborne)
    };
    let ((own_top, own_time), (top, time)) = (jump(&OWN), jump(&heavy));
    assert_eq!(top, own_top);
    assert!(time < own_time, "{time} ticks for {own_time}");
}

/// A floor that gives everything back never sends a body higher than it fell from, however much
/// harder its falls pull it than its rises.
#[test]
fn a_heavier_fall_never_bounces_higher_each_time() {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "stone.ron",
                "(color: (1, 1, 1), components: [surface(bounce: 100)])",
            ),
        ],
    )
    .unwrap();
    let floor = registry.id_of("mossholm:stone").unwrap();
    let mut world = floor_world();
    world.set_block(BlockPos::new(0, -1, 0), floor);
    for (gravity, falling) in [(126, 63), (126, 126), (126, 378), (20, 60), (450, 1350)] {
        let body = BodyMotion {
            fall: FallMotion {
                gravity,
                falling,
                ..OWN.fall
            },
            ..OWN
        };
        let mut state = standing();
        state.pos = SubBlockPos::new(U / 2, 20 * U, U / 2);
        state.movement = MoveState::default();
        let (mut before, mut highest, mut bounces) = (state.pos.y, 0, 0);
        for _ in 0..900 {
            let fell = state.vel.y <= 0;
            super::super::step_player(&mut state, &body, input(0, NONE), &world, &registry);
            if fell && state.vel.y > 0 {
                // Just bounced: the last flight's top is known.
                if bounces > 0 {
                    assert!(
                        highest <= before,
                        "{highest} from {before}, {gravity}/{falling}"
                    );
                    before = highest;
                }
                bounces += 1;
                highest = 0;
            }
            highest = highest.max(state.pos.y);
        }
        assert!(bounces > 1, "{gravity}/{falling}");
    }
}

/// A sprinting jump goes faster by the boost, a walking one does not, and jumps in a row under a
/// low ceiling do not add up.
#[test]
fn a_sprinting_jump_is_boosted_once() {
    const BOOST: i32 = 400;
    let mut world = chunks_world(&[-1, 0], &[-1, 0, 1], Some(-1));
    let body = BodyMotion {
        jump: JumpMotion {
            sprint_boost: BOOST,
            ..OWN.jump
        },
        ..OWN
    };
    let leap = |body: &BodyMotion, buttons| {
        let run = run_as(body, standing(), (0, buttons), 20, &world, |_| {});
        -run_as(body, run, (0, buttons | MoveInput::JUMP), 1, &world, |_| {})
            .vel
            .z
    };
    assert_eq!(
        leap(&body, FORWARD | SPRINT),
        leap(&OWN, FORWARD | SPRINT) + BOOST
    );
    assert_eq!(leap(&body, FORWARD), leap(&OWN, FORWARD));

    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, 2, z), STONE);
        }
    }
    let mut state = standing();
    let mut fastest = 0;
    for tick in 0..200 {
        let jump = if tick % 2 == 0 { MoveInput::JUMP } else { NONE };
        let held = (0, FORWARD | SPRINT | jump);
        state = run_as(&body, state, held, 1, &world, |_| {});
        state.pos.z = 0;
        fastest = fastest.max(-state.vel.z);
    }
    let most = OWN.walk.sprint_speed + BOOST;
    assert!(
        (most - BOOST / 2..=most + 2).contains(&fastest),
        "{fastest}"
    );
}

/// Turning between the jumps gives no more, nor does a way it goes slower: what is held is how
/// fast it goes, not how fast it goes the way it looks.
#[test]
fn a_boost_never_adds_up_whatever_the_way() {
    const BOOST: i32 = 400;
    let mut world = floor_world();
    for z in -4..4 {
        for x in -4..4 {
            world.set_block(BlockPos::new(x, 2, z), STONE);
        }
    }
    let mut body = walking(|walk| walk.backward = Q16_ONE / 2);
    body.jump.sprint_boost = BOOST;
    // Its head against the ceiling: down again on the next tick, the most jumps there can be.
    body.height = 2 * U - 1;
    let most = OWN.walk.sprint_speed + BOOST;
    let fastest = |turn: u16, way: u8| {
        let mut state = standing();
        let (mut yaw, mut fastest) = (0_u16, 0);
        for tick in 0..300 {
            let jump = if tick % 2 == 0 { MoveInput::JUMP } else { NONE };
            state = run_as(&body, state, (yaw, way | SPRINT | jump), 1, &world, |_| {});
            (state.pos.x, state.pos.z) = (0, 0);
            fastest = fastest.max(horizontal_speed_sq(&state).isqrt());
            yaw = yaw.wrapping_add(turn);
        }
        fastest
    };
    for turn in [0, 0x400, 0x800, 0xc00, 0x1800] {
        for (way, limit) in [(FORWARD, most), (MoveInput::BACK, most / 2)] {
            let fastest = fastest(turn, way);
            assert!(
                fastest <= i64::from(limit) + 2,
                "{fastest} over {limit}, turning by {turn}"
            );
        }
    }
    // It does get there, or nothing was held.
    assert!(fastest(0x800, FORWARD) > i64::from(most) - 10);
}

/// Four blocks a side, nothing around or under them.
fn platform() -> VoxelWorld {
    let mut world = chunks_world(&[-1, 0], &[-1, 0], None);
    for z in -2..2 {
        for x in -2..2 {
            world.set_block(BlockPos::new(x, -1, z), STONE);
        }
    }
    world
}

/// Whatever way it goes, at every pace, a guarded body never leaves its floor; it goes out until
/// only a last part of its box is over it.
#[test]
fn a_guarded_body_never_walks_off_its_floor() {
    let world = platform();
    let body = walking(|walk| walk.edge_guard = EdgeGuard::Always);
    let out = 2 * U + OWN.half_width;
    for yaw in (0..=0xffff_u16).step_by(0x0800) {
        for pace in [NONE, SPRINT, MoveInput::SNEAK] {
            for way in [FORWARD, FORWARD | MoveInput::RIGHT] {
                let held = (yaw, way | pace);
                let end = run_as(&body, standing(), held, 120, &world, |state| {
                    assert!(
                        state.movement.on_ground && state.pos.y == 0,
                        "{yaw} {state:?}"
                    );
                });
                let far = end.pos.x.abs().max(end.pos.z.abs());
                assert!((out - 64..out).contains(&far), "{yaw}: {far} of {out}");
            }
        }
    }
    // At a right angle the other axis is free: it slides along the edge.
    let edge = run_as(&body, standing(), (0, FORWARD), 60, &world, |_| {});
    let slid = run_as(
        &body,
        edge,
        (0, FORWARD | MoveInput::RIGHT),
        5,
        &world,
        |_| {},
    );
    assert!(slid.pos.x > edge.pos.x + U / 4, "{slid:?}");
}

/// Only while it sneaks, only on its feet: a jump leaves, and without the guard it falls.
#[test]
fn a_guard_holds_a_walk_and_no_jump() {
    let world = platform();
    let falls = |body: &BodyMotion, buttons| {
        run_as(body, standing(), (0, buttons), 60, &world, |_| {})
            .pos
            .y
            < 0
    };
    let sneaking = walking(|walk| walk.edge_guard = EdgeGuard::Sneaking);
    let sneak = FORWARD | MoveInput::SNEAK;
    assert!(!falls(&sneaking, sneak) && falls(&sneaking, FORWARD));
    assert!(falls(&OWN, FORWARD));
    // From the edge, with the key.
    let edge = run_as(&sneaking, standing(), (0, sneak), 60, &world, |_| {});
    let leapt = run_as(
        &sneaking,
        edge,
        (0, sneak | MoveInput::JUMP),
        40,
        &world,
        |_| {},
    );
    assert!(leapt.pos.y < 0);
}

/// A drop it follows on its feet is no edge, a deeper one is.
#[test]
fn a_guard_lets_a_step_down_through() {
    let mut world = platform();
    // One block lower ahead.
    for z in -6..-2 {
        for x in -2..2 {
            world.set_block(BlockPos::new(x, -2, z), STONE);
        }
    }
    let guarded = |step_down| {
        walking(|walk| {
            walk.edge_guard = EdgeGuard::Always;
            walk.step_down = step_down;
        })
    };
    let end = |step_down| {
        run_as(
            &guarded(step_down),
            standing(),
            (0, FORWARD),
            60,
            &world,
            |state| {
                assert!(state.movement.on_ground, "{state:?}");
            },
        )
        .pos
    };
    // A block down is within reach of a sweep one unit longer, as `BodyMotion::of` gives it.
    assert_eq!(end(U).y, 0);
    let down = end(U + 1);
    assert_eq!(down.y, -U);
    assert!(down.z < -5 * U, "on to the next edge: {down:?}");
}
