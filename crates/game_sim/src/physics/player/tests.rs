mod borders;
mod branching;
mod cling;
mod flight;
mod glide;
mod modes;
mod noclip;
mod posture;
mod rules;
mod slopes;
mod step;

use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

use super::*;
use crate::test_app::{STONE, test_registry};

const U: i32 = SUB_BLOCK_UNITS;
const NONE: u8 = 0;

/// `step_player` with the test registry.
fn step_player(state: &mut PlayerState, input: MoveInput, world: &VoxelWorld) {
    super::step_player(state, &BodyMotion::DEFAULT, input, world, test_registry());
}

/// Chunks `-1..=0` on every axis loaded, stone floor with its top face at `y = 0`.
pub(crate) fn floor_world() -> VoxelWorld {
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
            world.set_block(BlockPos::new(x, -1, z), STONE);
        }
    }
    world
}

pub(crate) fn input(yaw: u16, buttons: u8) -> MoveInput {
    MoveInput {
        yaw,
        buttons,
        fly_speed: 0,
        modes: 0,
        pitch: 0,
    }
}

/// `input` requesting the fly speed `level`.
pub(crate) fn input_at(yaw: u16, buttons: u8, level: i8) -> MoveInput {
    MoveInput {
        fly_speed: level,
        ..input(yaw, buttons)
    }
}

/// Empty chunks at `chunk_x × chunk_y × (-1..=0)` in chunk units, with a stone floor at
/// `floor_y` (block units) under every column, if any.
fn chunks_world(chunk_xs: &[i32], chunk_ys: &[i32], floor_y: Option<i32>) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for &cy in chunk_ys {
        for cz in -1..=0 {
            for &cx in chunk_xs {
                world.insert_chunk(ChunkPos::new(cx, cy, cz), ChunkStorage::default());
            }
        }
    }
    if let Some(y) = floor_y {
        for &cx in chunk_xs {
            for z in -32..32 {
                for x in cx * 32..cx * 32 + 32 {
                    world.set_block(BlockPos::new(x, y, z), STONE);
                }
            }
        }
    }
    world
}

/// A player standing still on the floor at the origin, already settled.
pub(crate) fn standing() -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(0, 0, 0),
        vel: SubBlockPos::default(),
        movement: MoveState {
            on_ground: true,
            coyote_ticks: COYOTE_TICKS,
            ..MoveState::default()
        },
        abilities: MoveAbilities::default(),
        posture: Posture::Standing,
    }
}

fn horizontal_speed_sq(s: &PlayerState) -> i64 {
    i64::from(s.vel.x).pow(2) + i64::from(s.vel.z).pow(2)
}

#[test]
fn standing_player_stays_on_ground() {
    let world = floor_world();
    let mut s = standing();
    for _ in 0..30 {
        step_player(&mut s, input(0, NONE), &world);
        assert_eq!(s, standing());
    }
}

#[test]
fn reaches_walk_top_speed_in_about_a_sixth_of_a_second() {
    let world = floor_world();
    let mut s = standing();
    let mut speeds = Vec::new();
    for _ in 0..20 {
        step_player(&mut s, input(0, MoveInput::FORWARD), &world);
        speeds.push(-s.vel.z);
    }
    assert_eq!(s.vel.x, 0, "yaw 0 walks along -Z only");
    let top = speeds[19];
    assert!((585..=592).contains(&top), "top speed {top} ≈ 4.32 m/s");
    // 5 ticks = 0.167 s: at least 85 % of the top speed (time constant ≈ 1/12 s).
    assert!(speeds[4] * 100 >= top * 85, "{speeds:?}");
    assert!(s.movement.on_ground);
}

#[test]
fn sprint_is_faster_and_sneak_wins_over_sprint() {
    let world = floor_world();
    let run = |buttons: u8| {
        let mut s = standing();
        for _ in 0..30 {
            step_player(&mut s, input(0, buttons), &world);
        }
        -s.vel.z
    };
    let walk = run(MoveInput::FORWARD);
    let sprint = run(MoveInput::FORWARD | MoveInput::SPRINT);
    let sneak = run(MoveInput::FORWARD | MoveInput::SNEAK);
    let both = run(MoveInput::FORWARD | MoveInput::SPRINT | MoveInput::SNEAK);
    assert!((760..=766).contains(&sprint), "sprint {sprint}");
    assert!(sneak < walk / 3 + 5, "sneak {sneak}");
    assert_eq!(both, sneak);
}

#[test]
fn opposite_buttons_cancel_and_fly_without_the_ability_is_ignored() {
    let world = floor_world();
    let all_dirs = MoveInput::FORWARD | MoveInput::BACK | MoveInput::LEFT | MoveInput::RIGHT;
    for buttons in [
        all_dirs,
        MoveInput::FORWARD | MoveInput::BACK,
        MoveInput::FLY,
    ] {
        let mut s = standing();
        step_player(&mut s, input(1234, buttons), &world);
        assert_eq!(s.vel, SubBlockPos::default(), "buttons {buttons:#010b}");
    }
    // Toggling FLY without the ability must not create a jump edge either.
    let mut s = standing();
    step_player(&mut s, input(0, MoveInput::JUMP), &world);
    let mut t = s;
    step_player(&mut s, input(0, MoveInput::JUMP), &world);
    step_player(&mut t, input(0, MoveInput::JUMP | MoveInput::FLY), &world);
    assert_eq!(s, t);
    assert!(!t.movement.flying());
}

#[test]
fn yaw_turns_the_wish_direction() {
    // A quarter turn faces −X; right of −X is −Z.
    assert_eq!(wish_direction(0x4000, MoveInput::FORWARD), (-Q16_ONE, 0));
    assert_eq!(wish_direction(0x4000, MoveInput::RIGHT), (0, -Q16_ONE));
    assert_eq!(wish_direction(0, MoveInput::RIGHT), (Q16_ONE, 0));
    assert_eq!(wish_direction(0x8000, MoveInput::FORWARD), (0, Q16_ONE));
}

#[test]
fn diagonal_is_not_faster() {
    let world = floor_world();
    let run = |yaw: u16, buttons: u8| {
        let mut s = standing();
        for _ in 0..30 {
            step_player(&mut s, input(yaw, buttons), &world);
        }
        horizontal_speed_sq(&s)
    };
    let straight = run(0, MoveInput::FORWARD);
    for yaw in [0, 3000, 0x4000, 50_000] {
        let diagonal = run(yaw, MoveInput::FORWARD | MoveInput::RIGHT);
        assert!(diagonal <= straight, "yaw {yaw}: {diagonal} > {straight}");
        assert!(diagonal * 100 >= straight * 98, "yaw {yaw}: too slow");
    }
}

/// Jumps from the floor and returns the highest feet height reached, in units.
fn jump_apex(world: &VoxelWorld) -> i32 {
    let mut s = standing();
    let mut apex = 0;
    step_player(&mut s, input(0, MoveInput::JUMP), world);
    for _ in 0..60 {
        apex = apex.max(s.pos.y);
        step_player(&mut s, input(0, MoveInput::JUMP), world);
    }
    assert!(s.movement.on_ground && s.pos.y == 0, "landed back");
    apex
}

#[test]
fn discrete_jump_apex_is_between_one_and_two_blocks() {
    let apex = jump_apex(&floor_world());
    // Not the continuous 1.25: semi-implicit Euler with drag gives ≈ 1.29 block.
    assert!(apex > U + U / 10 && apex < 2 * U, "apex {apex}");
}

#[test]
fn jump_clears_a_one_block_step() {
    let mut world = floor_world();
    for z in -32..-2 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, 0, z), STONE); // step face at z = -2
        }
    }
    let mut s = standing();
    let mut jumped = false;
    for _ in 0..60 {
        // Walk forward (−Z); jump once the wall stops the player.
        let buttons = if s.vel.z == 0 && s.pos.z < 0 && !jumped {
            jumped = true;
            MoveInput::FORWARD | MoveInput::JUMP
        } else {
            MoveInput::FORWARD
        };
        step_player(&mut s, input(0, buttons), &world);
    }
    assert!(jumped);
    assert_eq!(s.pos.y, U, "standing on top of the step");
    assert!(s.pos.z < -2 * U - PLAYER_HALF_WIDTH);
}

#[test]
fn negative_velocity_decays_to_exactly_zero() {
    let world = floor_world();
    let mut s = standing();
    s.vel = SubBlockPos::new(-700, 0, -1);
    for _ in 0..30 {
        step_player(&mut s, input(0, NONE), &world);
    }
    assert_eq!(s.vel, SubBlockPos::default());
    // And the helper itself is symmetric.
    for v in 1..2000 {
        assert_eq!(damp(-v, GROUND_MOMENTUM), -damp(v, GROUND_MOMENTUM));
    }
    assert_eq!(damp(-1, GROUND_MOMENTUM), 0);
}

#[test]
fn held_jump_does_not_jump_again() {
    let world = floor_world();
    let mut s = standing();
    let mut jumps = 0;
    for _ in 0..120 {
        let before = s.vel.y;
        step_player(&mut s, input(0, MoveInput::JUMP), &world);
        if s.vel.y > before.max(0) {
            jumps += 1;
        }
    }
    assert_eq!(jumps, 1);
    assert!(s.movement.on_ground);
}

/// Walks off a ledge (floor only on z >= 0, player walking towards −Z) and presses jump on
/// the `airborne`-th tick that starts in the air. Returns whether it jumped.
fn ledge_jump(airborne: u32) -> bool {
    let mut world = floor_world();
    for z in -32..0 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), BlockId::AIR);
        }
    }
    let mut s = standing();
    s.pos.z = -PLAYER_HALF_WIDTH + 1; // back edge of the box just on the ledge
    while s.movement.on_ground {
        step_player(&mut s, input(0, MoveInput::FORWARD), &world);
    }
    for _ in 1..airborne {
        step_player(&mut s, input(0, MoveInput::FORWARD), &world);
    }
    step_player(
        &mut s,
        input(0, MoveInput::FORWARD | MoveInput::JUMP),
        &world,
    );
    s.vel.y == JUMP_VELOCITY
}

#[test]
fn coyote_time_allows_a_late_jump_for_three_ticks() {
    for airborne in 1..=u32::from(COYOTE_TICKS) {
        assert!(
            ledge_jump(airborne),
            "jump {airborne} ticks after the ledge"
        );
    }
    assert!(!ledge_jump(u32::from(COYOTE_TICKS) + 1));
}

/// Drops the player from 3 blocks and presses jump `early` ticks before the tick at which
/// a jump becomes possible (the first tick after landing). Returns whether it jumped.
fn buffered_jump(early: u32) -> bool {
    let world = floor_world();
    let mut s = standing();
    s.pos.y = 3 * U;
    s.movement = MoveState::default();
    // Find the landing tick without pressing anything.
    let mut probe = s;
    let mut fall_ticks = 0;
    while !probe.movement.on_ground {
        step_player(&mut probe, input(0, NONE), &world);
        fall_ticks += 1;
    }
    // Tick index `fall_ticks` (0-based) is the first one starting on the ground.
    let press_at = fall_ticks - early;
    for tick in 0..=fall_ticks + 1 {
        let buttons = if tick == press_at {
            MoveInput::JUMP
        } else {
            NONE
        };
        step_player(&mut s, input(0, buttons), &world);
        if s.vel.y == JUMP_VELOCITY {
            return true;
        }
    }
    false
}

#[test]
fn jump_buffer_remembers_a_press_for_four_ticks() {
    for early in 0..u32::from(JUMP_BUFFER_TICKS) {
        assert!(buffered_jump(early), "pressed {early} ticks early");
    }
    assert!(!buffered_jump(u32::from(JUMP_BUFFER_TICKS)));
}

/// A scripted input sequence: walks a square (a quarter turn every 2 s), jumps, sprints
/// and strafes, sneaks.
pub(crate) fn scripted_input(tick: u32) -> MoveInput {
    let yaw = ((tick / 60) % 4) as u16 * 0x4000;
    let mut buttons = MoveInput::FORWARD;
    if tick % 40 < 10 {
        buttons |= MoveInput::JUMP;
    }
    if tick % 70 > 50 {
        buttons |= MoveInput::SPRINT | MoveInput::LEFT;
    }
    if tick % 90 > 80 {
        buttons |= MoveInput::SNEAK;
    }
    input(yaw, buttons)
}

#[test]
fn same_inputs_give_the_same_trajectory() {
    let world = floor_world();
    let run = || {
        let mut s = standing();
        let mut trajectory = Vec::new();
        for tick in 0..300 {
            step_player(&mut s, scripted_input(tick), &world);
            trajectory.push(s);
        }
        trajectory
    };
    let first = run();
    assert_eq!(first, run());
    // The script really moves and jumps.
    assert!(first.iter().any(|s| s.pos.y > U));
    assert!(first.iter().any(|s| s.pos.x.abs() > 4 * U));
}
// Fly mode (ADR 0026).

const FLY: MoveInput = MoveInput {
    yaw: 0,
    buttons: MoveInput::FLY,
    fly_speed: 0,
    modes: 0,
    pitch: 0,
};

/// `s` with the fly ability, at the base speed level at most (the default maximum).
fn can_fly(s: PlayerState) -> PlayerState {
    can_fly_up_to(s, 0)
}

/// `s` with the fly ability, up to the speed level `max`.
fn can_fly_up_to(mut s: PlayerState, max: i8) -> PlayerState {
    s.abilities = MoveAbilities {
        fly: true,
        max_fly_speed: max,
        noclip: false,
        inert: false,
        aloft: false,
    };
    s
}

/// Runs `ticks` ticks of `buttons` (yaw 0) and returns the final state.
fn run_buttons(mut s: PlayerState, buttons: u8, ticks: u32, world: &VoxelWorld) -> PlayerState {
    for _ in 0..ticks {
        step_player(&mut s, input(0, buttons), world);
    }
    s
}
