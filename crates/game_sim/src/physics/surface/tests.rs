//! ADR 0051's surfaces under a walker. The registry is content's, so the surfaces are the ones a
//! client derives from the snapshot.

use std::sync::LazyLock;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::MoveInput;
use game_voxel::{
    BlockId, ChunkPos, ChunkStorage,
    surface::{MAX_SLIP, MAX_SURFACE_FACTOR},
};

use super::*;
use crate::physics::player::{
    COYOTE_TICKS, JUMP_VELOCITY, MoveState, PlayerState, SNEAK_ACCEL, SPRINT_ACCEL, WALK_ACCEL,
    step_player,
};
use crate::physics::swim::retention;

const U: i32 = SUB_BLOCK_UNITS;
const BODY: BodyMotion = BodyMotion::DEFAULT;
/// The ordinary climb's speeds, units per tick: 2.35 and 3 blocks per second.
const CLIMB_UP: i32 = 321;
const CLIMB_SPEED: i32 = 410;
/// The ordinary walking and sprinting top speeds, units per tick.
const WALK: i32 = 588;
const SPRINT: i32 = 763;

static REGISTRY: LazyLock<BlockRegistry> =
    LazyLock::new(|| {
        let slab = |surface: &str| {
            format!(
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, \
             8, 16)])), {surface}])"
            )
        };
        let files = [
        (
            "air.ron".to_owned(),
            "(solid: false, opaque: false, color: (0, 0, 0))".to_owned(),
        ),
        (
            "cover.ron".to_owned(),
            "(color: (1, 1, 1), opaque: false, components: [shape(collision: boxes([(0, 0, 0, \
             16, 1, 16)]))])"
                .to_owned(),
        ),
        (
            "high.ron".to_owned(),
            "(color: (1, 1, 1), components: [surface(jump: 2000)])".to_owned(),
        ),
        ("ice.ron".to_owned(), "(color: (1, 1, 1), components: [surface(slip: 980)])".to_owned()),
        ("ice_slab.ron".to_owned(), slab("surface(slip: 980)")),
        (
            "drum.ron".to_owned(),
            "(color: (1, 1, 1), components: [surface(bounce: 100)])".to_owned(),
        ),
        (
            "cushion.ron".to_owned(),
            "(color: (1, 1, 1), components: [surface(bounce: 50)])".to_owned(),
        ),
        (
            "capped.ron".to_owned(),
            "(color: (1, 1, 1), components: [surface(bounce: 100, sneak_bounce: 50, \
             bounce_max: 1.5)])"
                .to_owned(),
        ),
        (
            "calm.ron".to_owned(),
            "(color: (1, 1, 1), components: [surface(sprint: false)])".to_owned(),
        ),
        (
            "ladder.ron".to_owned(),
            "(color: (1, 1, 1), opaque: false, components: [climbable(), shape(collision: \
             boxes([(0, 0, 0, 16, 16, 3)]))])"
                .to_owned(),
        ),
        (
            "rope.ron".to_owned(),
            "(color: (1, 1, 1), solid: false, opaque: false, components: [climbable(up: 6, down: \
             0, sideways: 1, sneak_down: 5, push: false)])"
                .to_owned(),
        ),
        (
            "net.ron".to_owned(),
            "(color: (1, 1, 1), solid: false, opaque: false, components: [climbable(jump: \
             false)])"
                .to_owned(),
        ),
        (
            "vine.ron".to_owned(),
            "(color: (1, 1, 1), solid: false, opaque: false, components: [climbable()])".to_owned(),
        ),
        (
            "mud.ron".to_owned(),
            "(color: (1, 1, 1), components: [surface(speed: 400, jump: 0)])".to_owned(),
        ),
        ("mud_slab.ron".to_owned(), slab("surface(speed: 400)")),
        (
            "reeds.ron".to_owned(),
            "(color: (1, 1, 1), solid: false, opaque: false, components: [surface(speed: 500)])"
                .to_owned(),
        ),
        ("stone.ron".to_owned(), "(color: (1, 1, 1))".to_owned()),
    ];
        let mut files = files;
        files.sort();
        game_content::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
    });

fn id(name: &str) -> BlockId {
    let name = format!("mossholm:{name}");
    REGISTRY
        .resolve_name(&name)
        .and_then(|key| REGISTRY.id_of(&key))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Chunks `-1..=0` loaded on every axis, a floor of `block` whose cells are at y = -1.
fn floor_of(block: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    fill(&mut world, -1, block);
    world
}

fn fill(world: &mut VoxelWorld, y: i32, block: &str) {
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, y, z), id(block));
        }
    }
}

/// Standing still at the south edge of the floor, facing north (yaw 0): room to run.
fn standing(y: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(U / 2, y, 30 * U),
        movement: MoveState {
            on_ground: true,
            coyote_ticks: COYOTE_TICKS,
            ..MoveState::default()
        },
        ..PlayerState::default()
    }
}

fn input(buttons: u8) -> MoveInput {
    MoveInput {
        buttons,
        ..MoveInput::default()
    }
}

/// The forward speed after `ticks` of `buttons`.
fn speed_after(world: &VoxelWorld, y: i32, buttons: u8, ticks: usize) -> i32 {
    let mut state = standing(y);
    for _ in 0..ticks {
        step_player(&mut state, &BODY, input(buttons), world, &REGISTRY);
    }
    -state.vel.z
}

fn close(speed: i32, expected: i32, tolerance: i32) {
    assert!(
        (speed - expected).abs() <= tolerance,
        "{speed}, not {expected} ± {tolerance}"
    );
}

/// How high the engine's body rises from `velocity`.
fn rise(velocity: i32) -> i32 {
    apex(velocity, &BODY.fall)
}

/// Ordinary ground gives today's constants through the derivation itself, not only through its
/// short cuts.
#[test]
fn ordinary_ground_gives_the_constants_of_the_player() {
    assert_eq!(momentum(MIN_SLIP), GROUND_MOMENTUM);
    let ground = GroundMotion::on(&BODY.walk, Surface::DEFAULT);
    assert_eq!(ground.momentum, GROUND_MOMENTUM);
    for accel in [WALK_ACCEL, SPRINT_ACCEL, SNEAK_ACCEL] {
        assert_eq!(ground.accel(accel), accel);
    }
    assert_eq!(jump_velocity(&BODY, Surface::DEFAULT.jump), JUMP_VELOCITY);
}

/// The momentum is the nearest Q16 value to `(0.91 · S)^(2/3)`: its cube brackets
/// `(0.91 · S)²`, checked without the cube root (`powf` is not allowed here). It only grows with
/// the slip, and always leaves some drag.
#[test]
fn the_momentum_is_exact_for_every_slip() {
    let mut last = 0;
    for slip in MIN_SLIP..=MAX_SLIP {
        let q16 = momentum(slip);
        let exact = (0.91 * f64::from(slip) / 1000.0) * (0.91 * f64::from(slip) / 1000.0);
        let cube = |q16: f64| (q16 / 65_536.0) * (q16 / 65_536.0) * (q16 / 65_536.0);
        assert!(cube(f64::from(q16) - 0.501) < exact, "{slip}");
        assert!(cube(f64::from(q16) + 0.501) > exact, "{slip}");
        assert!(q16 >= last && q16 < Q16_ONE, "{slip}");
        last = q16;
    }
}

/// The logarithm behind a body's own slip: `half_lives` and `kept_after` undo each other.
#[test]
fn half_lives_and_what_they_keep_undo_each_other() {
    assert_eq!(half_lives(Q16_ONE), 0);
    assert_eq!(half_lives(Q16_ONE / 2), 1 << 32);
    assert_eq!(half_lives(1), 16 << 32);
    for kept in (100..Q16_ONE).step_by(97) {
        let back = kept_after((half_lives(kept) + (1 << 15)) >> 16);
        assert!((back - kept).abs() <= 1, "{kept}: {back}");
    }
}

/// The composition gives the engine's body what its own path gives it, on every floor, so a body
/// a hair away from it does not jump to another movement.
#[test]
fn a_body_like_the_engines_slips_like_it() {
    for slip in MIN_SLIP..=MAX_SLIP {
        let engine = momentum(slip);
        let composed = slipping(GROUND_MOMENTUM, engine);
        assert!(
            (composed - engine).abs() <= 1,
            "{slip}: {composed}, {engine}"
        );
    }
}

/// A slippery floor multiplies every body's half-life by the same number, and leaves it the same
/// share of its speed, whatever its own half-life.
#[test]
fn a_floor_slips_alike_for_every_body() {
    let engine = GroundMotion::on(&BODY.walk, Surface::DEFAULT);
    for half_life in [15, 57, 200, 1000] {
        let walk = WalkMotion {
            momentum: retention(half_life),
            ..BODY.walk
        };
        let mut last = walk.momentum;
        for slip in (MIN_SLIP..=MAX_SLIP).step_by(10) {
            let surface = Surface {
                slip,
                ..Surface::DEFAULT
            };
            let own = GroundMotion::on(&walk, surface);
            let ordinary = GroundMotion::on(&BODY.walk, surface);
            assert!(
                own.momentum >= last && own.momentum < Q16_ONE,
                "{half_life} {slip}"
            );
            last = own.momentum;
            let longer =
                |momentum, on_ground| half_lives(on_ground) as f64 / half_lives(momentum) as f64;
            let (own_longer, engine_longer) = (
                longer(own.momentum, walk.momentum),
                longer(ordinary.momentum, engine.momentum),
            );
            assert!(
                (own_longer / engine_longer - 1.0).abs() < 0.01,
                "{half_life} {slip}: {own_longer}, {engine_longer}"
            );
            // A large acceleration, so that its rounding does not hide the share.
            let share = |motion: &GroundMotion, on_ground: i32| {
                let speed = |accel: i32, momentum| f64::from(accel) / f64::from(Q16_ONE - momentum);
                speed(motion.accel(1 << 20), motion.momentum) / speed(1 << 20, on_ground)
            };
            let (own_share, engine_share) = (
                share(&own, walk.momentum),
                share(&ordinary, engine.momentum),
            );
            assert!(
                (own_share / engine_share - 1.0).abs() < 0.001,
                "{half_life} {slip}: {own_share}, {engine_share}"
            );
        }
    }
}

/// `jump` is a share of the ordinary height, 0 being no jump at all.
#[test]
fn a_jump_reaches_its_share_of_the_height() {
    assert_eq!(jump_velocity(&BODY, 0), 0);
    let ordinary = rise(JUMP_VELOCITY);
    for jump in (50..=MAX_SURFACE_FACTOR).step_by(50) {
        let target = ordinary * i32::from(jump) / 1000;
        let reached = rise(jump_velocity(&BODY, jump));
        assert!(reached <= target, "{jump}");
        assert!(rise(jump_velocity(&BODY, jump) + 1) > target, "{jump}");
        close(reached, target, U / 200);
    }
}

/// On a slippery floor the speed comes about five times slower and stays about as long, for
/// nearly the same top speed.
#[test]
fn a_slippery_floor_is_slow_to_start_and_to_stop() {
    let (stone, ice) = (floor_of("stone"), floor_of("ice"));
    let walk = MoveInput::FORWARD;
    close(speed_after(&stone, 0, walk, 60), WALK, 1);
    // 0.963 of the ordinary speed, less what the rounding of small drags takes.
    close(speed_after(&ice, 0, walk, 150), WALK * 95 / 100, 6);
    assert!(speed_after(&stone, 0, walk, 6) > WALK * 9 / 10);
    assert!(speed_after(&ice, 0, walk, 6) < WALK * 4 / 10);
    let stop = |world: &VoxelWorld| {
        let mut state = standing(0);
        state.vel.z = -WALK;
        (1..200)
            .find(|_| {
                step_player(&mut state, &BODY, input(0), world, &REGISTRY);
                state.vel.z == 0
            })
            .unwrap()
    };
    assert!(stop(&ice) > 4 * stop(&stone));
}

/// `speed` is the share of the ordinary top speed, walking and sprinting.
#[test]
fn a_slowing_floor_scales_the_top_speed() {
    let mud = floor_of("mud");
    close(
        speed_after(&mud, 0, MoveInput::FORWARD, 60),
        WALK * 4 / 10,
        4,
    );
    let sprint = MoveInput::FORWARD | MoveInput::SPRINT;
    close(speed_after(&mud, 0, sprint, 60), SPRINT * 4 / 10, 4);
}

/// `jump: 0` keeps the feet on the ground, 2000 doubles the
/// height.
#[test]
fn a_floor_sets_the_height_of_a_jump() {
    let highest = |world: &VoxelWorld| {
        let mut state = standing(0);
        let mut top = 0;
        for _ in 0..40 {
            step_player(&mut state, &BODY, input(MoveInput::JUMP), world, &REGISTRY);
            top = top.max(state.pos.y);
        }
        top
    };
    let ordinary = highest(&floor_of("stone"));
    assert_eq!(ordinary, rise(JUMP_VELOCITY));
    assert_eq!(highest(&floor_of("mud")), 0);
    close(highest(&floor_of("high")), 2 * ordinary, U / 100);
}

/// Which cell is read: the floor half a block below the feet, through a thinner cover; a
/// half-height block's own; the cell at the feet for what it sets itself.
#[test]
fn the_surface_comes_from_the_floor_through_a_thin_cover() {
    let at = |world: &VoxelWorld, y: i32| {
        surface_at(world, &REGISTRY, SubBlockPos::new(U / 2, y, U / 2)).unwrap()
    };
    let mut world = floor_of("ice");
    assert_eq!(at(&world, 0).slip, 980);
    // In the air above it: ordinary.
    assert_eq!(at(&world, U).slip, MIN_SLIP);
    fill(&mut world, 0, "cover");
    assert_eq!(at(&world, U / 16).slip, 980);
    // Walked through: its speed, the floor's slip.
    fill(&mut world, 0, "reeds");
    assert_eq!((at(&world, 0).slip, at(&world, 0).speed), (980, 500));

    let mut world = floor_of("stone");
    fill(&mut world, 0, "ice_slab");
    assert_eq!(at(&world, U / 2).slip, 980);
    let mut world = floor_of("ice");
    fill(&mut world, 0, "mud_slab");
    let on_slab = at(&world, U / 2);
    assert_eq!((on_slab.slip, on_slab.speed), (MIN_SLIP, 400));
}

/// A cell of two halves gives the surface of the half stood on.
#[test]
fn a_cell_of_two_parts_gives_the_part_stood_on() {
    let pos = BlockPos::new(0, -1, 0);
    let top = |name: &str| id(&format!("{name}[half_cell=top]"));
    let bottom = |name: &str| id(&format!("{name}[half_cell=bottom]"));
    let read = |first: BlockId, second: BlockId| {
        let mut world = floor_of("stone");
        let cell = REGISTRY.normalize_cell(first, second).unwrap();
        assert!(cell.is_mixed());
        world.set_cell(pos, cell).unwrap();
        surface_at(&world, &REGISTRY, SubBlockPos::new(U / 2, 0, U / 2)).unwrap()
    };
    assert_eq!(read(bottom("mud_slab"), top("ice_slab")).slip, 980);
    assert_eq!(read(bottom("mud_slab"), top("ice_slab")).speed, 1000);
    assert_eq!(read(bottom("ice_slab"), top("mud_slab")).slip, MIN_SLIP);
    assert_eq!(read(bottom("ice_slab"), top("mud_slab")).speed, 400);
}

/// A floor in a chunk that is not loaded is unknown, never ordinary ground: the walker stops
/// where it is.
#[test]
fn an_unknown_floor_freezes_the_walker() {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let feet = SubBlockPos::new(U / 2, 0, U / 2);
    assert_eq!(surface_at(&world, &REGISTRY, feet), None);
    let mut state = PlayerState {
        pos: feet,
        vel: SubBlockPos::new(100, 0, 0),
        ..standing(0)
    };
    step_player(
        &mut state,
        &BODY,
        input(MoveInput::FORWARD),
        &world,
        &REGISTRY,
    );
    assert_eq!((state.pos, state.vel), (feet, SubBlockPos::default()));
}

/// Whatever the surface a pack writes, the acceleration stays within twice the ordinary top
/// speed's: no combination is a hidden boost.
#[test]
fn no_surface_goes_faster_than_its_speed_says() {
    for slip in MIN_SLIP..=MAX_SLIP {
        for speed in (0..=MAX_SURFACE_FACTOR).step_by(250) {
            let motion = GroundMotion::on(
                &BODY.walk,
                Surface {
                    slip,
                    speed,
                    ..Surface::DEFAULT
                },
            );
            let accel = i64::from(motion.accel(SPRINT_ACCEL));
            let top = accel * i64::from(Q16_ONE) / i64::from(Q16_ONE - motion.momentum);
            // 2 % for the slipperiest floors, and the rounding of a small acceleration.
            let asked = i64::from(SPRINT) * i64::from(speed) / 1000;
            assert!(top <= asked * 104 / 100 + 10, "{slip} {speed}: {top}");
        }
    }
}

/// The heights reached after each landing of a body dropped from `height` on `world`, holding
/// `buttons`, until it stands still (at most 40 s).
fn rebounds(world: &VoxelWorld, height: i32, buttons: u8) -> Vec<i32> {
    let mut state = standing(height);
    state.movement = MoveState::default();
    let mut heights = Vec::new();
    let (mut top, mut falling) = (0, true);
    for _ in 0..1200 {
        step_player(&mut state, &BODY, input(buttons), world, &REGISTRY);
        if falling && (state.vel.y > 0 || state.movement.on_ground) {
            falling = false;
            top = 0;
        }
        top = top.max(state.pos.y);
        if !falling && state.vel.y < 0 {
            falling = true;
            heights.push(top);
        }
        if state.movement.on_ground && state.vel.y == 0 {
            return heights;
        }
    }
    panic!("still bouncing: {heights:?}");
}

/// Each rebound is lower than the fall before it, even keeping the whole landing speed, and
/// the body ends standing; half the speed gives about a quarter of the height.
#[test]
fn a_rebound_is_lower_each_time_and_ends() {
    for height in [U / 2, 2 * U, 5 * U, 20 * U] {
        let heights = rebounds(&floor_of("drum"), height, 0);
        assert!(!heights.is_empty(), "{height}");
        let mut last = height;
        for &reached in &heights {
            assert!(reached < last, "{height}: {heights:?}");
            last = reached;
        }
    }
    let first = rebounds(&floor_of("cushion"), 5 * U, 0)[0];
    assert!((U / 2..5 * U / 4).contains(&first), "{first}");
    assert!(rebounds(&floor_of("stone"), 5 * U, 0).is_empty());
}

/// Sneaking lands; so does a fall too low to bounce, and a walker is never lifted.
#[test]
fn sneaking_and_walking_do_not_bounce() {
    let drum = floor_of("drum");
    assert!(rebounds(&drum, 5 * U, MoveInput::SNEAK).is_empty());
    assert!(rebounds(&drum, 4, 0).is_empty());
    let mut state = standing(0);
    for _ in 0..60 {
        step_player(
            &mut state,
            &BODY,
            input(MoveInput::FORWARD),
            &drum,
            &REGISTRY,
        );
        assert!(state.movement.on_ground && state.pos.y == 0);
    }
    let bounces = |bounce| Surface {
        bounce,
        ..Surface::DEFAULT
    };
    assert_eq!(rebound(10_000, bounces(0), false, &BODY.fall), None);
    assert_eq!(
        rebound(BODY.fall.min_rebound() - 1, bounces(100), false, &BODY.fall),
        None
    );
    assert_eq!(
        rebound(BODY.fall.min_rebound(), bounces(100), false, &BODY.fall),
        Some(BODY.fall.min_rebound())
    );
    assert_eq!(rebound(10_000, bounces(100), true, &BODY.fall), None);
}

/// A surface may cap how high it sends a body, from any fall, and bounce a sneaking one its own
/// way; a fall that would not reach the cap rebounds as without it.
#[test]
fn a_surface_caps_its_rebound_and_sets_the_sneaking_one() {
    let capped = floor_of("capped");
    let cap = 3 * U / 2;
    // The highest still under the top of the loaded world.
    for height in [3 * U, 10 * U, 28 * U] {
        let first = rebounds(&capped, height, 0)[0];
        assert!((cap - U / 16..=cap).contains(&first), "{height}: {first}");
    }
    assert_eq!(
        rebounds(&capped, U, 0),
        rebounds(&floor_of("drum"), U, 0),
        "under the cap"
    );
    assert_eq!(
        rebounds(&capped, 2 * U, MoveInput::SNEAK),
        rebounds(&floor_of("cushion"), 2 * U, 0),
        "half the speed is under the cap too"
    );
    let none = Surface {
        bounce: 100,
        bounce_max: 0,
        ..Surface::DEFAULT
    };
    assert_eq!(
        rebound(10_000, none, false, &BODY.fall),
        None,
        "a cap of 0 never lifts"
    );
}

/// A floor may refuse the sprint: one walks on it at the ordinary speed.
#[test]
fn a_floor_may_refuse_the_sprint() {
    let run = MoveInput::FORWARD | MoveInput::SPRINT;
    let calm = floor_of("calm");
    let stone = floor_of("stone");
    assert_eq!(
        speed_after(&calm, 0, run, 60),
        speed_after(&stone, 0, MoveInput::FORWARD, 60)
    );
    assert!(speed_after(&stone, 0, run, 60) > speed_after(&calm, 0, run, 60));
}

/// A jump pressed on landing never lowers a rebound, and lifts a weak one to a full jump.
#[test]
fn a_jump_never_lowers_a_rebound() {
    let first = |world: &VoxelWorld, height: i32| {
        let mut state = standing(height);
        state.movement = MoveState::default();
        let mut speed = 0;
        for _ in 0..200 {
            let falling = state.vel.y <= 0;
            // Pressed anew every other tick, so one is always buffered at the landing.
            let press = if state.movement.prev_buttons == 0 {
                MoveInput::JUMP
            } else {
                0
            };
            step_player(&mut state, &BODY, input(press), world, &REGISTRY);
            if falling && state.vel.y > 0 {
                // The landing's rebound, then the tick that may jump.
                let rebound = state.vel.y;
                step_player(&mut state, &BODY, input(0), world, &REGISTRY);
                speed = rebound.max(state.vel.y);
                break;
            }
        }
        speed
    };
    let drum = floor_of("drum");
    let high = first(&drum, 20 * U);
    assert!(high > JUMP_VELOCITY, "{high}");
    assert_eq!(first(&floor_of("cushion"), U), JUMP_VELOCITY);
}

/// The same inputs from the same state give the same trajectory, bouncing and sliding: what
/// the client's replay relies on.
#[test]
fn a_replay_gives_the_same_trajectory() {
    for block in ["drum", "ice", "mud"] {
        let world = floor_of(block);
        let run = |mut state: PlayerState, from: u16| {
            (from..240)
                .map(|tick| {
                    let buttons = if tick % 50 < 30 {
                        MoveInput::FORWARD
                    } else {
                        MoveInput::BACK
                    };
                    let jump = if tick % 17 == 0 { MoveInput::JUMP } else { 0 };
                    step_player(&mut state, &BODY, input(buttons | jump), &world, &REGISTRY);
                    state
                })
                .collect::<Vec<_>>()
        };
        let whole = run(standing(3 * U), 0);
        assert_eq!(run(whole[99], 100), whole[100..], "{block}");
    }
}

/// A stone wall five blocks high at z = 9, a ladder on its south side (z = 10), its plate
/// against the wall; every one of its cells climbable.
fn ladder_world() -> VoxelWorld {
    let mut world = floor_of("stone");
    for y in 0..5 {
        for x in -2..3 {
            world.set_block(BlockPos::new(x, y, 9), id("stone"));
        }
        world.set_block(BlockPos::new(0, y, 10), id("ladder"));
    }
    world
}

/// In the ladder's cell, feet at `y`, in the air.
fn on_ladder(y: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(U / 2, y, 10 * U + U * 6 / 10),
        ..PlayerState::default()
    }
}

/// Walking into the wall climbs, and so does holding jump, at the climbing speed and at once.
#[test]
fn a_climber_goes_up_by_pushing_or_jumping() {
    let world = ladder_world();
    for buttons in [MoveInput::FORWARD, MoveInput::JUMP] {
        let mut state = on_ladder(0);
        for _ in 0..12 {
            step_player(&mut state, &BODY, input(buttons), &world, &REGISTRY);
        }
        let before = state.pos.y;
        step_player(&mut state, &BODY, input(buttons), &world, &REGISTRY);
        assert_eq!(state.pos.y - before, CLIMB_UP, "{buttons}");
        assert!(!state.movement.on_ground);
    }
}

/// Without a key a climber goes down no faster than the climbing speed, whatever it fell at;
/// sneaking holds it where it is; walking away is bounded too.
#[test]
fn a_climber_slides_down_slowly_and_sneaking_holds() {
    let world = ladder_world();
    let mut state = on_ladder(4 * U);
    state.vel.y = -5000;
    step_player(&mut state, &BODY, input(0), &world, &REGISTRY);
    assert_eq!(state.pos.y, 4 * U - CLIMB_SPEED);
    let held = state.pos.y;
    for _ in 0..30 {
        step_player(
            &mut state,
            &BODY,
            input(MoveInput::SNEAK),
            &world,
            &REGISTRY,
        );
        assert_eq!(state.pos.y, held);
    }
    state.vel.x = 3000;
    step_player(&mut state, &BODY, input(0), &world, &REGISTRY);
    assert!(state.vel.x <= CLIMB_SPEED);
}

/// Held forward, a climber reaches the top and walks onto the wall.
#[test]
fn a_climber_ends_on_top_of_the_wall() {
    let world = ladder_world();
    let mut state = on_ladder(0);
    for _ in 0..150 {
        step_player(
            &mut state,
            &BODY,
            input(MoveInput::FORWARD),
            &world,
            &REGISTRY,
        );
        if state.movement.on_ground && state.pos.z < 10 * U {
            assert_eq!(state.pos.y, 5 * U);
            return;
        }
    }
    panic!("never on top: {state:?}");
}

/// A climbable block without collision is climbed by holding jump; its state decides, and
/// flying ignores it.
#[test]
fn a_block_walked_through_is_climbed_and_flight_ignores_it() {
    let mut world = floor_of("stone");
    for y in 0..4 {
        world.set_block(BlockPos::new(0, y, 10), id("vine"));
    }
    let mut state = on_ladder(U);
    step_player(&mut state, &BODY, input(MoveInput::JUMP), &world, &REGISTRY);
    assert_eq!(state.pos.y, U + CLIMB_UP);
    let mut state = on_ladder(U);
    state.abilities.fly = true;
    step_player(
        &mut state,
        &BODY,
        input(MoveInput::FLY | MoveInput::JUMP),
        &world,
        &REGISTRY,
    );
    assert_ne!(state.vel.y, CLIMB_UP);
}

/// Every value of a climb is the block's: fast up by jumping only, still without a key, down by
/// sneaking, slow sideways.
#[test]
fn a_block_sets_how_it_is_climbed() {
    let mut world = ladder_world();
    for y in 0..5 {
        world.set_block(BlockPos::new(0, y, 10), id("rope"));
    }
    let after = |buttons: u8| {
        let mut state = on_ladder(2 * U);
        // Against the wall, whose face is at z = 10.
        state.pos.z = 10 * U + crate::PLAYER_HALF_WIDTH;
        step_player(&mut state, &BODY, input(buttons), &world, &REGISTRY);
        state
    };
    assert_eq!(after(MoveInput::JUMP).pos.y, 2 * U + per_tick(6000));
    assert_eq!(after(0).pos.y, 2 * U);
    assert_eq!(
        after(MoveInput::FORWARD).pos.y,
        2 * U,
        "pushing does nothing"
    );
    assert_eq!(after(MoveInput::SNEAK).pos.y, 2 * U - per_tick(5000));
    let mut state = on_ladder(2 * U);
    state.vel.x = 3000;
    step_player(&mut state, &BODY, input(0), &world, &REGISTRY);
    assert_eq!(state.vel.x, per_tick(1000));
}

/// A block that leaves jump alone keeps the ordinary jump, from the ground.
#[test]
fn a_block_may_leave_jump_to_the_ordinary_one() {
    let mut world = floor_of("stone");
    world.set_block(BlockPos::new(0, 0, 10), id("net"));
    let mut state = on_ladder(0);
    state.movement.on_ground = true;
    step_player(&mut state, &BODY, input(MoveInput::JUMP), &world, &REGISTRY);
    assert_eq!(state.pos.y, JUMP_VELOCITY);
    // In the air it does nothing.
    let mut state = on_ladder(U / 2);
    step_player(&mut state, &BODY, input(MoveInput::JUMP), &world, &REGISTRY);
    assert!(state.pos.y < U / 2);
}

#[test]
fn climbing_speeds_are_converted_to_the_nearest() {
    assert_eq!(per_tick(2350), CLIMB_UP);
    assert_eq!(per_tick(3000), CLIMB_SPEED);
    assert_eq!(per_tick(0), 0);
    assert_eq!(per_tick(game_voxel::surface::MAX_CLIMB_SPEED), 2731);
}
