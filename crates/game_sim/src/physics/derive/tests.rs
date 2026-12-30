//! From outcomes to integers: the engine's body exactly, every other one near what it asks for,
//! and those that cannot be refused.

use std::sync::LazyLock;

use game_content::bodies::{
    BodyAir, BodyClimb, BodyCling, BodyFall, BodyFeels, BodyFly, BodyGlide, BodyJump, BodyPostures,
    BodySwim, BodyWalk, EdgeGuard,
};
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::MoveInput;
use game_voxel::{Aabb, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SubBlockPos};
use proptest::option;
use proptest::prelude::*;

use super::*;
use crate::VoxelWorld;
use crate::physics::player::{
    AIR_ACCEL, AIR_MOMENTUM, FLY_ACCEL, FLY_MOMENTUM, GRAVITY, GROUND_MOMENTUM, MoveAbilities,
    MoveState, PlayerState, SNEAK_ACCEL, SPRINT_ACCEL, SPRINT_SPEED, VERTICAL_DRAG, WALK_ACCEL,
    step_player,
};

const U: i32 = SUB_BLOCK_UNITS;

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap()
});

/// Three chunks a side, a floor under `y` = 0.
static FLAT: LazyLock<VoxelWorld> = LazyLock::new(|| {
    let stone = REGISTRY.id_of("mossholm:stone").unwrap();
    let mut world = VoxelWorld::default();
    for x in -1..=1 {
        for z in -1..=1 {
            for y in -1..=1 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    // Wide enough for the widest body, held over the same block.
    for x in -8..8 {
        for z in -8..8 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    world
});

/// Where a body starts at rest, on the floor.
fn standing() -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(U / 2, 0, U / 2),
        movement: MoveState {
            on_ground: true,
            ..MoveState::default()
        },
        ..PlayerState::default()
    }
}

fn step(state: &mut PlayerState, body: &BodyMotion, buttons: u8) {
    let input = MoveInput {
        buttons,
        ..MoveInput::default()
    };
    step_player(state, body, input, &FLAT, &REGISTRY);
}

/// The speed `body` settles at, holding `buttons`.
fn speed(body: &BodyMotion, buttons: u8) -> i32 {
    let mut state = standing();
    for _ in 0..1000 {
        step(&mut state, body, buttons);
        // The speed is asked, not the way made: back over the same block each tick.
        state.pos.x = U / 2;
        state.pos.z = U / 2;
    }
    -state.vel.z
}

fn errors(body: &Body) -> Vec<BodyError> {
    BodyMotion::of(body).unwrap_err()
}

#[test]
fn a_body_that_says_nothing_is_the_engines() {
    assert_eq!(BodyMotion::of(&Body::default()), Ok(BodyMotion::DEFAULT));
}

/// Changing one value leaves the others the engine's own integers.
#[test]
fn a_value_given_changes_only_what_it_names() {
    let body = Body {
        jump: BodyJump {
            height: Some(2 * U),
            ..BodyJump::default()
        },
        ..Body::default()
    };
    let derived = BodyMotion::of(&body).unwrap();
    assert!(derived.jump.velocity > BodyMotion::DEFAULT.jump.velocity);
    let mut expected = BodyMotion::DEFAULT;
    expected.jump.velocity = derived.jump.velocity;
    // Letting go still changes nothing.
    expected.jump.release = derived.jump.velocity;
    assert_eq!(derived, expected);
}

/// The speeds the engine's constants document, written by an author, give those constants.
#[test]
fn the_engines_speeds_written_out_give_its_constants() {
    let to = |speed: u16| accel_to(per_tick(speed), GROUND_MOMENTUM);
    assert_eq!(
        (to(4310), to(5590), to(1280)),
        (WALK_ACCEL, SPRINT_ACCEL, SNEAK_ACCEL)
    );
    assert_eq!(settled(SPRINT_ACCEL, GROUND_MOMENTUM), SPRINT_SPEED);
    assert_eq!(settled(AIR_ACCEL, AIR_MOMENTUM), 575);
    assert_eq!(gravity_of(27_700), GRAVITY);
    assert_eq!((ticks(100), ticks(133)), (3, 4));
}

/// The exact boundary: what `damp` lets grow and what it stops.
#[test]
fn a_gain_too_small_to_grow_is_known() {
    let settles = |accel| settled(accel, GROUND_MOMENTUM);
    let straight = |accel| builds_up(settles(accel), accel, GROUND_MOMENTUM);
    let between = |value| mul_q16(value, INV_SQRT_2);
    let diagonal = |accel| builds_up(between(settles(accel)), between(accel), GROUND_MOMENTUM);
    assert_eq!((straight(11), straight(12)), (false, true));
    assert_eq!((diagonal(16), diagonal(17)), (false, true));
    assert!(straight(0), "none asked for");
    // The speed asked is what counts, not the one a gain rounded to nothing would settle at.
    assert!(!builds_up(6, 1, GROUND_MOMENTUM) && !builds_up(6, 0, GROUND_MOMENTUM));
    // The weakest gravity a body may have still makes it fall faster and faster.
    assert_eq!((damp(8, VERTICAL_DRAG), gravity_of(2000)), (0, 9));
    assert_ne!(damp(9, VERTICAL_DRAG), 0);
}

/// What a rule adds follows what it is a part of, and one too small to act is refused.
#[test]
fn a_rule_left_out_follows_the_value_it_changes() {
    let body = Body {
        walk: BodyWalk {
            half_life_ms: Some(200),
            step_up: Some(U),
            ..BodyWalk::default()
        },
        air: BodyAir {
            speed: Some(500),
            ..BodyAir::default()
        },
        fall: BodyFall {
            gravity: Some(20_000),
            ..BodyFall::default()
        },
        ..Body::default()
    };
    let derived = BodyMotion::of(&body).unwrap();
    assert_eq!(derived.walk.stop_momentum, derived.walk.momentum);
    // A drop of exactly that much is followed.
    assert_eq!(derived.walk.step_down, U + 1);
    assert_eq!(derived.air.sprint_accel, derived.air.accel);
    assert_eq!(derived.air.sneak_accel, derived.air.accel);
    assert_eq!(derived.fall.falling, derived.fall.gravity);
    assert_eq!((share_q16(1000), share_q16(500)), (Q16_ONE, Q16_ONE / 2));

    let faint = Body {
        walk: BodyWalk {
            backward: Some(100),
            ..BodyWalk::default()
        },
        fall: BodyFall {
            gravity: Some(2000),
            falling: Some(500),
            ..BodyFall::default()
        },
        ..Body::default()
    };
    assert_eq!(
        errors(&faint),
        ["walk.backward", "fall.falling"].map(|field| BodyError::NeverBuildsUp { field })
    );
}

#[test]
fn a_body_that_cannot_be_is_refused_with_every_fault() {
    let tiny = Body {
        height: Some(U / 4),
        ..Body::default()
    };
    let below = |field, value| BodyError::NotBelowHeight {
        field,
        value,
        height: U / 4,
    };
    let own = BodyMotion::DEFAULT;
    // The engine's own eyes and step do not fit: they are asked for, not guessed.
    assert_eq!(
        errors(&tiny),
        [
            below("eyes", own.eyes),
            below("walk.step_up", own.walk.step_height)
        ]
    );

    // A posture's own eyes are asked for too, and the step is under the lowest box.
    let crouched = Body {
        postures: BodyPostures {
            sneaking: Some(BodyPosture {
                height: Some(U / 2),
                ..BodyPosture::default()
            }),
            ..BodyPostures::default()
        },
        ..Body::default()
    };
    let below = |field, value| BodyError::NotBelowHeight {
        field,
        value,
        height: U / 2,
    };
    assert_eq!(
        errors(&crouched),
        [
            below("postures.sneaking.eyes", own.eyes),
            below("walk.step_up", own.walk.step_height)
        ]
    );

    let slow = Body {
        walk: BodyWalk {
            speed: Some(400),
            sneak: Some(100),
            half_life_ms: Some(1000),
            ..BodyWalk::default()
        },
        air: BodyAir {
            speed: Some(0),
            ..BodyAir::default()
        },
        ..Body::default()
    };
    let fields: Vec<_> = errors(&slow)
        .into_iter()
        .map(|error| match error {
            BodyError::NeverBuildsUp { field } => field,
            other => panic!("{other}"),
        })
        .collect();
    // Not the air: no speed there is what it asks for.
    assert_eq!(fields, ["walk.speed", "walk.sprint", "walk.sneak"]);

    let huge = Body {
        half_width: Some(2 * U),
        height: Some(4 * U),
        ..Body::default()
    };
    assert!(matches!(
        errors(&huge)[..],
        [BodyError::TooLarge { cells }] if cells > MAX_BODY_SWEEP
    ));

    // A value out of its range stops there: nothing is computed from it.
    let hostile = Body {
        half_width: Some(i32::MAX),
        height: Some(i32::MAX),
        ..Body::default()
    };
    assert!(matches!(
        errors(&hostile)[..],
        [BodyError::Range(_), BodyError::Range(_)]
    ));
}

/// The cells of the table in `reports/Data driven bodies and movement.md`, or more where a way
/// between the axes and their diagonal is worse.
#[test]
fn the_sweep_is_the_worst_one() {
    assert_eq!(
        (cells(1), cells(2), cells(U + 1), cells(U + 2)),
        (1, 2, 2, 3)
    );
    assert_eq!(BodyMotion::DEFAULT.worst_sweep(), 252);
    let sized = |half_width, height| BodyMotion {
        half_width,
        height,
        ..BodyMotion::DEFAULT
    };
    assert_eq!(sized(U / 2, 2 * U).worst_sweep(), 343);
    assert_eq!(sized(U, 3 * U).worst_sweep(), MAX_BODY_SWEEP);
}

/// A height of 0 is no jump: the press moves nothing, not even for a tick.
#[test]
fn a_body_without_a_jump_stays_on_the_ground() {
    let body = BodyMotion::of(&Body {
        jump: BodyJump {
            height: Some(0),
            ..BodyJump::default()
        },
        ..Body::default()
    })
    .unwrap();
    let mut state = standing();
    for _ in 0..10 {
        step(&mut state, &body, MoveInput::JUMP);
        assert!(state.movement.on_ground && state.pos.y == 0);
    }
}

/// Any body whose every value is in its range.
fn any_body() -> impl Strategy<Value = Body> {
    let shape = (
        option::of(U / 10..=2 * U),
        option::of(U / 5..=4 * U),
        option::of(1..=4 * U),
        option::of(U / 2..=8 * U),
    );
    // Lower than the smallest eyes and steps would be refused nearly always: seldom given.
    let posture = || {
        let one = (
            option::of(U / 10..=2 * U),
            option::of(U..=4 * U),
            option::of(1..=U),
        );
        option::weighted(
            0.2,
            one.prop_map(|(half_width, height, eyes)| BodyPosture {
                half_width,
                height,
                eyes,
            }),
        )
    };
    let postures =
        (posture(), posture(), posture()).prop_map(|(sneaking, swimming, flying)| BodyPostures {
            sneaking,
            swimming,
            flying,
        });
    let walk = (
        option::of(400..=12_000_u16),
        option::of(1000..=3000_u16),
        option::of(0..=1000_u16),
        option::of(15..=1000_u16),
        option::of(0..=2 * U),
        option::of(0..=2 * U),
        option::of(100..=1000_u16),
        option::of(100..=1000_u16),
        option::of(15..=1000_u16),
        proptest::sample::select(vec![
            None,
            Some(EdgeGuard::Never),
            Some(EdgeGuard::Sneaking),
            Some(EdgeGuard::Always),
        ]),
    )
        .prop_map(
            |(
                speed,
                sprint,
                sneak,
                half_life_ms,
                step_up,
                step_down,
                backward,
                sideways,
                stop_half_life_ms,
                edge_guard,
            )| BodyWalk {
                speed,
                sprint,
                sneak,
                half_life_ms,
                step_up,
                step_down,
                backward,
                sideways,
                stop_half_life_ms,
                edge_guard,
            },
        );
    let air = (
        option::of(0..=2000_u16),
        option::of(0..=3000_u16),
        option::of(0..=3000_u16),
        option::of(50..=5000_u16),
    )
        .prop_map(|(speed, sprint, sneak, half_life_ms)| BodyAir {
            speed,
            sprint,
            sneak,
            half_life_ms,
        });
    let jump = (
        option::of(0..=8 * U),
        option::of(0..=500_u16),
        option::of(0..=500_u16),
        option::of(0..=10_000_u16),
        option::weighted(0.3, 0..=1000_i32),
    )
        .prop_map(
            |(height, coyote_ms, buffer_ms, sprint_boost, least)| BodyJump {
                height,
                coyote_ms,
                buffer_ms,
                sprint_boost,
                // A share of the height, so that it is seldom refused.
                min_height: least.map(|least| height.unwrap_or(U) / 1000 * least),
            },
        );
    let fall = (
        option::of(2000..=100_000_u32),
        option::of(500..=3000_u16),
        option::of(1000..=60_000_u16),
    )
        .prop_map(|(gravity, falling, max_speed)| BodyFall {
            gravity,
            falling,
            max_speed,
        });
    let swim = (
        option::of(0..=4 * U),
        option::of(0..=2 * U),
        option::of(0..=12_000_u16),
        [option::of(0..=3000_u16), option::of(0..=3000_u16)],
        [option::of(0..=3000_u16), option::of(0..=3000_u16)],
        option::of(-1000..=3000_i16),
    )
        .prop_map(
            |(wade_depth, ledge_reach, ledge_kick, [speed, sprint], [rise, current], sink)| {
                BodySwim {
                    speed,
                    sprint,
                    rise,
                    current,
                    sink,
                    wade_depth,
                    ledge_reach,
                    ledge_kick,
                }
            },
        );
    let climb = proptest::array::uniform4(option::of(0..=3000_u16)).prop_map(
        |[up, down, sideways, sneak_down]| BodyClimb {
            up,
            down,
            sideways,
            sneak_down,
        },
    );
    let feels = proptest::array::uniform5(option::of(0..=1000_u16)).prop_map(
        |[slip, bounce, drag, carries, lift]| BodyFeels {
            slip,
            bounce,
            drag,
            carries,
            lift,
        },
    );
    let fly = (
        option::of(2500..=12_000_u16),
        option::of(1000..=2000_u16),
        option::of(2000..=7500_u16),
        option::of(30..=2000_u16),
    )
        .prop_map(|(speed, sprint, vertical, half_life_ms)| BodyFly {
            speed,
            sprint,
            vertical,
            half_life_ms,
        });
    let glide = (
        option::of(1000..=20_000_u16),
        option::of(100..=20_000_u16),
        option::of(30..=2000_u16),
    )
        .prop_map(|(speed, fall, half_life_ms)| BodyGlide {
            speed,
            fall,
            half_life_ms,
        });
    let cling = (option::of(200..=8000_u16), option::of(1000..=3000_u16))
        .prop_map(|(speed, sprint)| BodyCling { speed, sprint });
    let blocks = (climb, feels, glide, cling);
    (shape, postures, walk, air, jump, fall, swim, fly, blocks).prop_map(
        |(
            (half_width, height, eyes, reach),
            postures,
            walk,
            air,
            jump,
            fall,
            swim,
            fly,
            (climb, feels, glide, cling),
        )| Body {
            half_width,
            height,
            eyes,
            reach,
            postures,
            walk,
            air,
            jump,
            fall,
            swim,
            climb,
            fly,
            glide,
            feels,
            // Asked of each mode by `player/tests/modes.rs`: the others here ask for speeds.
            can: BodyCan::default(),
            cling,
        },
    )
}

/// The cells `aabb` crosses moving by `by`, and the row under them.
fn swept(aabb: Aabb, by: SubBlockPos) -> i32 {
    let along = |min: i32, max: i32, by: i32| {
        (max + by.max(0) - 1).div_euclid(U) - (min + by.min(0)).div_euclid(U) + 1
    };
    along(aabb.min.x, aabb.max.x, by.x)
        * (along(aabb.min.y, aabb.max.y, by.y) + 1)
        * along(aabb.min.z, aabb.max.z, by.z)
}

proptest! {
    /// The closed forms are what the tick does: a body at rest gaining `accel` settles there.
    #[test]
    fn the_settled_speed_is_what_repeating_the_tick_gives(
        accel in 1..3000_i32,
        momentum in 14_000..65_200_i32,
    ) {
        let mut speed = 0;
        for _ in 0..6000 {
            speed = damp(speed, momentum) + accel;
        }
        if damp(accel, momentum) == 0 {
            prop_assert_eq!(speed, accel);
        } else {
            prop_assert_eq!(speed, settled(accel, momentum));
        }
        prop_assert!(speed <= top(accel, momentum));
    }

    #[test]
    fn no_acceleration_settles_nearer(speed in 1..5000_i32, momentum in 14_000..65_200_i32) {
        let found = accel_to(speed, momentum);
        let off = |accel| (settled(accel, momentum) - speed).abs();
        prop_assert!(off(found) <= off(found + 1));
        prop_assert!(found == 0 || off(found) <= off(found - 1));
    }

    /// Whatever the ranges allow: derived or refused, never a panic; and what is derived does what
    /// was asked for.
    #[test]
    fn a_body_does_what_it_says(body in any_body()) {
        let Ok(derived) = BodyMotion::of(&body) else {
            return Ok(());
        };
        let near = |reached: i32, asked: i32, momentum: i32| {
            let unit = Q16_ONE / (Q16_ONE - momentum) + 1;
            (reached - asked).abs() <= unit / 2 + 1
        };
        let forward = MoveInput::FORWARD;
        let walk = derived.walk;
        if let Some(asked) = body.walk.speed {
            let reached = speed(&derived, forward);
            prop_assert!(near(reached, per_tick(asked), walk.momentum), "{reached}");
        }
        let reached = speed(&derived, forward | MoveInput::SPRINT);
        prop_assert!(near(reached, walk.sprint_speed, walk.momentum), "{reached}");
        if let Some(asked) = body.jump.height {
            let mut state = standing();
            let mut highest = 0;
            // The slowest rise: 8 blocks under the weakest gravity.
            for _ in 0..200 {
                step(&mut state, &derived, MoveInput::JUMP);
                highest = highest.max(state.pos.y);
            }
            prop_assert!(highest <= asked, "{highest} for {asked}");
            // A unit of velocity more would pass it: worth a tick of rise each.
            prop_assert!(asked - highest <= 200, "{highest} for {asked}");
        }
        if let Some(least) = body.jump.min_height {
            let mut state = standing();
            let mut highest = 0;
            for tick in 0..200 {
                let jump = if tick == 0 { MoveInput::JUMP } else { 0 };
                step(&mut state, &derived, jump);
                highest = highest.max(state.pos.y);
            }
            // The jump's own tick is made whole.
            let least = least.max(derived.jump.velocity);
            prop_assert!(highest <= least, "{highest} for at least {least}");
            prop_assert!(least - highest <= 200, "{highest} for at least {least}");
        }
    }

    /// No move reads more cells than the bound the body was accepted with, however it goes.
    #[test]
    fn no_move_passes_the_worst_sweep(
        body in any_body(),
        at in (0..U, 0..U, 0..U),
        script in proptest::collection::vec((any::<u16>(), any::<u8>()), 1..60),
        level in FLY_SPEED_MIN..=FLY_SPEED_MAX,
    ) {
        let Ok(derived) = BodyMotion::of(&body) else {
            return Ok(());
        };
        // It glides where the script does not fly.
        let derived = BodyMotion {
            lent: Modes::GLIDE,
            ..derived
        };
        let most = derived.worst_sweep();
        prop_assert!(most <= MAX_BODY_SWEEP);
        // High enough to touch nothing: the velocity after the step is the one it moved by.
        let start = SubBlockPos::new(at.0, 28 * U + at.1, at.2);
        let mut state = PlayerState {
            pos: start,
            abilities: MoveAbilities {
                fly: true,
                max_fly_speed: FLY_SPEED_MAX,
                noclip: false,
                inert: false,
                aloft: false,
            },
            ..PlayerState::default()
        };
        for (yaw, buttons) in script {
            // Long enough to reach the speed.
            for _ in 0..20 {
                state.pos = start;
                let input = MoveInput {
                    buttons,
                    yaw,
                    fly_speed: level,
                    ..MoveInput::default()
                };
                step_player(&mut state, &derived, input, &FLAT, &REGISTRY);
                let read = swept(derived.held(state.posture).aabb(start), state.vel);
                prop_assert!(read <= most, "{read} over {most}");
            }
        }
    }
}

/// The bound of a walk holds on the floors that make it the fastest, for bodies slow and quick to
/// answer.
#[test]
fn no_walk_passes_its_bound() {
    let registry = |slip: u16| {
        let fast = format!("(color: (1, 1, 1), components: [surface(slip: {slip}, speed: 2000)])");
        game_content::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                ("stone.ron", fast.as_str()),
            ],
        )
        .unwrap()
    };
    for slip in [600, 800, 990] {
        let registry = registry(slip);
        for half_life_ms in [15, 60, 1000] {
            let body = Body {
                walk: BodyWalk {
                    speed: Some(12_000),
                    sprint: Some(3000),
                    half_life_ms: Some(half_life_ms),
                    ..BodyWalk::default()
                },
                ..Body::default()
            };
            let (derived, _) = derive(&body);
            let mut state = standing();
            let input = MoveInput {
                buttons: MoveInput::FORWARD | MoveInput::SPRINT,
                ..MoveInput::default()
            };
            for _ in 0..6000 {
                step_player(&mut state, &derived, input, &FLAT, &registry);
                state.pos.x = U / 2;
                state.pos.z = U / 2;
            }
            let (reached, most) = (-state.vel.z, derived.fastest_on_foot());
            assert!(
                reached <= most,
                "{slip} {half_life_ms}: {reached} over {most}"
            );
            // And not by never getting there.
            assert!(4 * reached >= 2 * most, "{slip} {half_life_ms}: {reached}");
        }
    }
}

/// A glide written out goes as fast and comes down as slowly as it says.
#[test]
fn a_glide_does_what_it_says() {
    let body = Body {
        glide: BodyGlide {
            speed: Some(12_000),
            fall: Some(900),
            half_life_ms: Some(500),
        },
        ..Body::default()
    };
    let derived = BodyMotion {
        lent: Modes::GLIDE,
        ..BodyMotion::of(&body).unwrap()
    };
    assert_eq!(derived.glide.fall, per_tick(900));
    let mut state = PlayerState::default();
    for _ in 0..600 {
        state.pos = SubBlockPos::new(U / 2, 28 * U, U / 2);
        step(&mut state, &derived, MoveInput::JUMP | MoveInput::FORWARD);
    }
    assert_eq!(state.vel.y, -derived.glide.fall);
    let off = (-state.vel.z - per_tick(12_000)).abs();
    assert!(off <= per_tick(12_000) / 100, "{off}");
    let crawls = Body {
        glide: BodyGlide {
            speed: Some(1000),
            half_life_ms: Some(2000),
            ..BodyGlide::default()
        },
        ..Body::default()
    };
    let slow = BodyError::NeverBuildsUp {
        field: "glide.speed",
    };
    assert_eq!(errors(&crawls), [slow]);
}

/// Holding on is asked for by the body's file alone, and goes at the speed it says.
#[test]
fn only_a_body_that_says_so_holds_on() {
    let can = |cling| Body {
        can: BodyCan {
            cling,
            ..BodyCan::default()
        },
        cling: BodyCling {
            speed: Some(3000),
            sprint: Some(2000),
        },
        ..Body::default()
    };
    for (said, holds) in [(None, false), (Some(false), false), (Some(true), true)] {
        let derived = BodyMotion::of(&can(said)).unwrap();
        assert_eq!(derived.can.has(Modes::CLING), holds, "{said:?}");
        // The others stay.
        assert!(derived.can.has(Modes::WALK) && derived.can.has(Modes::GLIDE));
        assert_eq!(
            (derived.cling.speed, derived.cling.sprint),
            (per_tick(3000), 2 * per_tick(3000))
        );
    }
}

/// The two halves of the flight's rule: the slowest level still flies, for the engine's body too.
#[test]
fn the_slowest_flight_builds_up() {
    let slowest = |value| mul_q16(mul_q16(value, fly_speed_factor(FLY_SPEED_MIN)), INV_SQRT_2);
    let speed = settled(FLY_ACCEL, FLY_MOMENTUM);
    assert!(builds_up(slowest(speed), slowest(FLY_ACCEL), FLY_MOMENTUM));
}
