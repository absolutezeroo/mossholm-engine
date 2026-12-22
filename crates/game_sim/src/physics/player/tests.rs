use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

use super::*;
use crate::test_app::{STONE, test_registry};

const U: i32 = SUB_BLOCK_UNITS;
const NONE: u8 = 0;

/// `step_player` with the test registry.
fn step_player(state: &mut PlayerState, input: MoveInput, world: &VoxelWorld) {
    super::step_player(state, input, world, test_registry());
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
    }
}

/// `input` requesting the fly speed `level`.
pub(crate) fn input_at(yaw: u16, buttons: u8, level: i8) -> MoveInput {
    MoveInput {
        fly_speed: level,
        ..input(yaw, buttons)
    }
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

#[test]
fn frozen_in_unloaded_chunk_changes_nothing() {
    let mut world = floor_world();
    world.remove_chunk(ChunkPos::new(0, -1, 0));
    let mut s = standing();
    s.pos = SubBlockPos::new(U / 2, 0, U / 2);
    let before = s;
    // Gravity always probes the row below the feet, which is unknown here.
    for _ in 0..10 {
        step_player(&mut s, input(0, MoveInput::FORWARD), &world);
    }
    assert_eq!(s, before);
    // A jump neither, though it only sweeps upwards through loaded cells: how high it goes is
    // the unknown floor's to say (ADR 0051).
    step_player(&mut s, input(0, MoveInput::JUMP), &world);
    assert_eq!(s, before);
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

#[test]
fn flying_has_no_gravity() {
    let world = floor_world();
    let mut s = can_fly(standing());
    s.pos.y = 5 * U;
    s.movement = MoveState::default();
    for _ in 0..60 {
        step_player(&mut s, FLY, &world);
        assert_eq!(s.pos.y, 5 * U, "hovers");
        assert_eq!(s.vel, SubBlockPos::default());
        assert!(s.movement.flying());
    }
    // The same hover without the ability falls.
    let mut t = s;
    t.abilities = MoveAbilities::default();
    step_player(&mut t, FLY, &world);
    assert!(t.vel.y < 0 && !t.movement.flying());
}

#[test]
fn jump_flies_up_sneak_flies_down_and_the_floor_stops_the_descent() {
    let world = floor_world();
    let up = run_buttons(
        can_fly(standing()),
        MoveInput::FLY | MoveInput::JUMP,
        30,
        &world,
    );
    assert!(
        (1020..=1030).contains(&up.vel.y),
        "vertical top {}",
        up.vel.y
    );
    assert!(
        up.pos.y > 6 * U,
        "about 7.5 blocks in one second: {}",
        up.pos.y
    );
    assert!(!up.movement.on_ground);
    assert_eq!(up.movement.jump_buffer_ticks, 0);

    // Both cancel: the upward speed decays to a hover.
    let both = run_buttons(
        up,
        MoveInput::FLY | MoveInput::JUMP | MoveInput::SNEAK,
        60,
        &world,
    );
    assert_eq!(both.vel.y, 0);

    let down = run_buttons(both, MoveInput::FLY | MoveInput::SNEAK, 120, &world);
    assert_eq!(down.pos.y, 0, "stopped by the floor");
    assert!(down.movement.on_ground, "pressing down into the floor");
    assert!(down.movement.flying(), "landing does not leave flight");
    assert_eq!(down.vel.y, 0);
}

#[test]
fn fly_is_faster_than_sprint_and_sprint_flight_faster_still() {
    let world = floor_world();
    let top = |buttons: u8| {
        // From the +Z end of the loaded area: 60 ticks of sprint flight cover about 40
        // blocks towards -Z, all inside it (a frozen player has no velocity to measure).
        let mut s = can_fly(standing());
        s.pos = SubBlockPos::new(0, 2 * U, 28 * U);
        -run_buttons(s, buttons, 60, &world).vel.z
    };
    let fly = top(MoveInput::FLY | MoveInput::FORWARD);
    let fly_sprint = top(MoveInput::FLY | MoveInput::FORWARD | MoveInput::SPRINT);
    assert!((1485..=1495).contains(&fly), "fly {fly} ≈ 10.9 m/s");
    assert!(
        (2975..=2985).contains(&fly_sprint),
        "sprint flight {fly_sprint} ≈ 21.8 m/s"
    );
    let sprint = -run_buttons(
        standing(),
        MoveInput::FORWARD | MoveInput::SPRINT,
        60,
        &world,
    )
    .vel
    .z;
    assert!(fly > sprint && fly_sprint > fly);
    // While flying, SNEAK means down: it does not slow the horizontal motion (here it
    // pushes into the floor).
    let on_floor = |buttons: u8| -run_buttons(can_fly(standing()), buttons, 60, &world).vel.z;
    assert_eq!(
        on_floor(MoveInput::FLY | MoveInput::FORWARD | MoveInput::SNEAK),
        on_floor(MoveInput::FLY | MoveInput::FORWARD)
    );
}

#[test]
fn flying_collides_with_ceilings_and_walls() {
    let mut world = floor_world();
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, 4, z), STONE); // ceiling, bottom face at y = 4
        }
    }
    for y in 0..4 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, y, -4), STONE); // wall, face at z = -3
        }
    }
    let up = run_buttons(
        can_fly(standing()),
        MoveInput::FLY | MoveInput::JUMP,
        60,
        &world,
    );
    assert_eq!(up.pos.y, 4 * U - PLAYER_HEIGHT, "head against the ceiling");
    assert_eq!(up.vel.y, 0);

    let ahead = run_buttons(
        can_fly(standing()),
        MoveInput::FLY | MoveInput::FORWARD | MoveInput::SPRINT,
        60,
        &world,
    );
    assert_eq!(ahead.pos.z, -3 * U + PLAYER_HALF_WIDTH, "against the wall");
    assert_eq!(ahead.vel.z, 0);
}

#[test]
fn leaving_flight_falls_and_lands_without_a_stale_jump() {
    let world = floor_world();
    // Jump, then start flying in the air with JUMP held: the buffered press is dropped.
    let mut s = can_fly(standing());
    step_player(&mut s, input(0, MoveInput::JUMP), &world);
    let s = run_buttons(s, MoveInput::FLY | MoveInput::JUMP, 20, &world);
    assert!(s.pos.y > 3 * U);
    assert_eq!(
        (s.movement.jump_buffer_ticks, s.movement.coyote_ticks),
        (0, 0)
    );
    // FLY released: gravity is back, the player lands and does not jump again.
    let landed = run_buttons(s, MoveInput::JUMP, 120, &world);
    assert_eq!(landed.pos.y, 0);
    assert!(landed.movement.on_ground && !landed.movement.flying());
    assert_eq!(landed.vel, SubBlockPos::default());
}

#[test]
fn flying_into_an_unloaded_chunk_freezes() {
    let mut world = floor_world();
    world.remove_chunk(ChunkPos::new(0, 0, -1));
    let mut s = can_fly(standing());
    s.pos = SubBlockPos::new(U / 2, U, U / 2);
    let s = run_buttons(s, MoveInput::FLY | MoveInput::FORWARD, 30, &world);
    assert!(s.pos.z >= 0, "stopped before the unloaded chunk");
    assert_eq!(
        run_buttons(s, MoveInput::FLY | MoveInput::FORWARD, 5, &world),
        s
    );
}

/// The scripted walk with FLY toggled on and off, flying up then down.
fn scripted_flight(tick: u32) -> MoveInput {
    let mut input = scripted_input(tick);
    if tick % 100 >= 30 {
        input.buttons |= MoveInput::FLY;
    }
    if tick % 100 >= 70 {
        input.buttons = (input.buttons & !MoveInput::JUMP) | MoveInput::SNEAK;
    }
    input
}

#[test]
fn same_flight_inputs_give_the_same_trajectory() {
    let world = floor_world();
    let run = |abilities: MoveAbilities| {
        let mut s = standing();
        s.abilities = abilities;
        (0..300)
            .map(|tick| {
                step_player(&mut s, scripted_flight(tick), &world);
                s
            })
            .collect::<Vec<_>>()
    };
    let can_fly = MoveAbilities {
        fly: true,
        ..MoveAbilities::default()
    };
    let flying = run(can_fly);
    assert_eq!(flying, run(can_fly));
    assert!(flying.iter().any(|s| s.movement.flying()));
    assert!(
        flying.iter().any(|s| s.pos.y > 2 * U),
        "flies higher than a jump"
    );
    // Without the ability, the very same inputs are the walk with FLY cleared.
    let walking = run(MoveAbilities::default());
    assert_ne!(walking, flying);
    let mut s = standing();
    for (tick, expected) in (0..300).zip(&walking) {
        let mut input = scripted_flight(tick);
        input.buttons &= !MoveInput::FLY;
        step_player(&mut s, input, &world);
        assert_eq!(&s, expected, "tick {tick}");
    }
}

proptest::proptest! {
    /// Without the ability, a client setting the bit or a speed level gains nothing,
    /// whatever maximum level the abilities hold: any input sequence gives exactly the
    /// trajectory of the same sequence with FLY cleared and the base level.
    #[test]
    fn fly_bit_without_the_ability_changes_nothing(
        inputs in proptest::collection::vec(
            (
                proptest::num::u16::ANY,
                proptest::num::u8::ANY,
                proptest::num::i8::ANY,
            ),
            1..120,
        ),
        start_y in 0..(8 * U),
        max_fly_speed in proptest::num::i8::ANY,
    ) {
        let world = floor_world();
        let mut with_bit = standing();
        with_bit.pos.y = start_y;
        with_bit.movement = MoveState::default();
        with_bit.abilities.max_fly_speed = max_fly_speed;
        let mut without = with_bit;
        for (yaw, buttons, level) in inputs {
            step_player(
                &mut with_bit,
                input_at(yaw, buttons | MoveInput::FLY, level),
                &world,
            );
            step_player(&mut without, input(yaw, buttons & !MoveInput::FLY), &world);
            proptest::prop_assert_eq!(with_bit, without);
        }
    }

    /// With the ability, flight speeds stay bounded by the top speeds of the granted
    /// maximum level, whatever the inputs and the requested levels: nothing builds up past
    /// the table, and a request above the grant is worth nothing. At [`FLY_SPEED_MAX`]
    /// this is the per-tick displacement `move_aabb` must sweep.
    #[test]
    fn flight_speed_is_bounded(
        inputs in proptest::collection::vec(
            (
                proptest::num::u16::ANY,
                proptest::num::u8::ANY,
                proptest::num::i8::ANY,
            ),
            1..120,
        ),
        max_fly_speed in proptest::num::i8::ANY,
    ) {
        let world = floor_world();
        let mut s = can_fly_up_to(standing(), max_fly_speed);
        s.pos.y = 4 * U;
        let factor = i64::from(fly_speed_factor(max_fly_speed));
        // Top speed `a / (1 − momentum)`, plus 1 % and a few units for the rounding of
        // the diagonal wish direction.
        let top = |accel: i32| {
            let accel = i64::from(accel) * factor / i64::from(Q16_ONE);
            let top = accel * i64::from(Q16_ONE) / i64::from(Q16_ONE - FLY_MOMENTUM);
            top + top / 100 + 10
        };
        let (horizontal, vertical) = (top(FLY_SPRINT_ACCEL), top(FLY_VERTICAL_ACCEL));
        for (yaw, buttons, level) in inputs {
            step_player(&mut s, input_at(yaw, buttons | MoveInput::FLY, level), &world);
            proptest::prop_assert!(
                horizontal_speed_sq(&s) <= horizontal * horizontal,
                "{:?} above {}",
                s.vel,
                horizontal
            );
            proptest::prop_assert!(
                i64::from(s.vel.y.abs()) <= vertical,
                "{:?} above {}",
                s.vel,
                vertical
            );
        }
        // The absolute bounds, at the fastest level: under 6 blocks per tick sprinting
        // and about 2 vertically (the doc of `FLY_SPEED_FACTORS`).
        proptest::prop_assert!(horizontal <= 6 * i64::from(U));
        proptest::prop_assert!(vertical <= 2 * i64::from(U) + i64::from(U) / 10);
    }

    /// The requested level is capped by the granted maximum: any input sequence flies
    /// exactly like the same sequence requesting `fly_speed_level(requested, max)`.
    #[test]
    fn a_requested_level_above_the_grant_is_capped(
        inputs in proptest::collection::vec(
            (
                proptest::num::u16::ANY,
                proptest::num::u8::ANY,
                proptest::num::i8::ANY,
            ),
            1..90,
        ),
        max_fly_speed in FLY_SPEED_MIN..=FLY_SPEED_MAX,
    ) {
        let world = floor_world();
        let mut requested = can_fly_up_to(standing(), max_fly_speed);
        requested.pos.y = 4 * U;
        let mut capped = requested;
        for (yaw, buttons, level) in inputs {
            let buttons = buttons | MoveInput::FLY;
            step_player(&mut requested, input_at(yaw, buttons, level), &world);
            let level = fly_speed_level(level, max_fly_speed);
            proptest::prop_assert!(level <= max_fly_speed);
            step_player(&mut capped, input_at(yaw, buttons, level), &world);
            proptest::prop_assert_eq!(requested, capped);
        }
    }
}

// Fly speed levels (ADR 0026 amendment of 2026-12-09).

#[test]
fn fly_speed_levels_follow_the_table_and_the_grant() {
    assert_eq!(
        FLY_SPEED_FACTORS.len(),
        usize::try_from(FLY_SPEED_MAX - FLY_SPEED_MIN + 1).unwrap()
    );
    assert_eq!(fly_speed_factor(0), Q16_ONE, "level 0 is the base speed");
    assert_eq!(fly_speed_factor(FLY_SPEED_MIN), Q16_ONE / 4);
    assert_eq!(fly_speed_factor(FLY_SPEED_MAX), 8 * Q16_ONE);
    // Geometric steps of √2: each factor squared is twice the previous one squared.
    for pair in FLY_SPEED_FACTORS.windows(2) {
        let (low, high) = (i64::from(pair[0]), i64::from(pair[1]));
        assert!(high > low);
        let error = (high * high - 2 * low * low).abs();
        assert!(error * 10_000 <= 2 * low * low, "{low} -> {high}");
    }
    // Out-of-table levels are clamped, never an index out of bounds.
    assert_eq!(fly_speed_factor(i8::MIN), FLY_SPEED_FACTORS[0]);
    assert_eq!(fly_speed_factor(i8::MAX), FLY_SPEED_FACTORS[10]);
    for level in i8::MIN..=i8::MAX {
        assert!(FLY_SPEED_FACTORS.contains(&fly_speed_factor(level)));
    }
    // The grant caps the request; both are clamped to the table.
    assert_eq!(fly_speed_level(0, 0), 0);
    assert_eq!(fly_speed_level(6, 2), 2);
    assert_eq!(fly_speed_level(2, 6), 2);
    assert_eq!(fly_speed_level(-4, 2), -4);
    assert_eq!(fly_speed_level(-100, 2), FLY_SPEED_MIN);
    assert_eq!(fly_speed_level(i8::MAX, i8::MAX), FLY_SPEED_MAX);
    assert_eq!(fly_speed_level(3, i8::MIN), FLY_SPEED_MIN);
    assert_eq!(fly_speed_level(i8::MIN, i8::MIN), FLY_SPEED_MIN);
}

/// Velocity after `ticks` ticks of `buttons` flying from rest at the speed `level`, with
/// `max` granted. Few enough ticks to stay inside `floor_world` at the fastest level.
fn fly_velocity(buttons: u8, level: i8, max: i8, ticks: u32) -> SubBlockPos {
    let world = floor_world();
    let mut s = can_fly_up_to(standing(), max);
    s.pos = SubBlockPos::new(0, 2 * U, 28 * U);
    for _ in 0..ticks {
        step_player(&mut s, input_at(0, buttons | MoveInput::FLY, level), &world);
    }
    assert!(
        s.pos.z > -31 * U && s.pos.y < 30 * U,
        "left the loaded area: {:?}",
        s.pos
    );
    s.vel
}

#[test]
fn the_speed_level_scales_every_fly_speed() {
    let forward = |level: i8, ticks: u32| -fly_velocity(MoveInput::FORWARD, level, 6, ticks).z;
    let up = |level: i8, ticks: u32| fly_velocity(MoveInput::JUMP, level, 6, ticks).y;
    // Level 0 is the flight of protocol v5; the default input requests it.
    assert!((1485..=1495).contains(&forward(0, 60)));
    assert_eq!(MoveInput::default().fly_speed, 0);
    // Velocity after the same number of ticks against the base level's, in eighths, within
    // 2 % (integer rounding weighs most on the smallest accelerations).
    for (level, eighths) in [(-4, 2), (-2, 4), (2, 16), (4, 32), (6, 64)] {
        let (base, scaled) = (forward(0, 20), forward(level, 20));
        let expected = base * eighths / 8;
        assert!(
            (scaled - expected).abs() * 50 <= expected,
            "level {level}: {scaled} vs {expected}"
        );
        let (base, scaled) = (up(0, 12), up(level, 12));
        let expected = base * eighths / 8;
        assert!(
            (scaled - expected).abs() * 50 <= expected,
            "level {level} up: {scaled} vs {expected}"
        );
    }
    // Sprinting doubles the horizontal speed: worth exactly two levels.
    assert_eq!(
        fly_velocity(MoveInput::FORWARD | MoveInput::SPRINT, 0, 6, 20),
        fly_velocity(MoveInput::FORWARD, 2, 6, 20)
    );
    assert_eq!(
        fly_velocity(MoveInput::FORWARD | MoveInput::SPRINT, 2, 6, 15),
        fly_velocity(MoveInput::FORWARD, 4, 6, 15)
    );
}

#[test]
fn the_server_grant_caps_the_requested_speed() {
    let buttons = MoveInput::FORWARD | MoveInput::JUMP;
    // Asking for 6 with 2 granted is exactly flying at 2.
    assert_eq!(
        fly_velocity(buttons, 6, 2, 12),
        fly_velocity(buttons, 2, 2, 12)
    );
    assert_eq!(
        fly_velocity(buttons, i8::MAX, 2, 12),
        fly_velocity(buttons, 2, 6, 12)
    );
    assert!(-fly_velocity(buttons, 6, 6, 12).z > -fly_velocity(buttons, 6, 2, 12).z);
    // The default abilities grant the base level only.
    assert_eq!(
        fly_velocity(buttons, 6, MoveAbilities::default().max_fly_speed, 12),
        fly_velocity(buttons, 0, 6, 12)
    );
    // Below the grant, the request is honoured: slower is always allowed.
    assert!(-fly_velocity(buttons, -4, 0, 12).z < -fly_velocity(buttons, 0, 0, 12).z);
    // A level is not a walking speed: without FLY it changes nothing.
    let world = floor_world();
    let walk = |level: i8| {
        let mut s = can_fly_up_to(standing(), FLY_SPEED_MAX);
        for _ in 0..30 {
            step_player(&mut s, input_at(0, MoveInput::FORWARD, level), &world);
        }
        s
    };
    assert_eq!(walk(FLY_SPEED_MAX), walk(0));
}

/// The scripted flight, turning the wheel: the requested level steps through the whole
/// table and beyond it (clamped), every 9 ticks.
fn scripted_speed_flight(tick: u32) -> MoveInput {
    let mut input = scripted_flight(tick);
    input.fly_speed = ((tick / 9) % 15) as i8 - 6;
    input
}

#[test]
fn same_flight_inputs_with_speed_levels_give_the_same_trajectory() {
    let world = floor_world();
    let run = |max: i8| {
        let mut s = can_fly_up_to(standing(), max);
        (0..300)
            .map(|tick| {
                step_player(&mut s, scripted_speed_flight(tick), &world);
                s
            })
            .collect::<Vec<_>>()
    };
    let fast = run(FLY_SPEED_MAX);
    assert_eq!(fast, run(FLY_SPEED_MAX));
    assert_ne!(fast, run(0), "the grant changes the flight");
    assert!(fast.iter().any(|s| s.movement.flying()));
}

// World border and loaded-area edge (ADR 0026 amendment).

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

#[test]
fn flying_up_stops_at_the_world_ceiling_and_comes_back_down() {
    use game_voxel::WORLD_MAX_Y;
    // The highest chunk layer of the world; the one above is outside it, never loaded.
    let top = WORLD_MAX_Y / 32 - 1;
    let world = chunks_world(&[-1, 0], &[top], None);
    let mut s = can_fly(standing());
    s.pos = SubBlockPos::new(U / 2, (WORLD_MAX_Y - 6) * U, U / 2);
    s.movement = MoveState::default();
    let up = run_buttons(s, MoveInput::FLY | MoveInput::JUMP, 30, &world);
    assert_eq!(
        up.pos.y,
        WORLD_MAX_Y * U - PLAYER_HEIGHT,
        "head against the ceiling"
    );
    assert_eq!(up.vel.y, 0, "stopped, not frozen with its upward speed");
    let down = run_buttons(up, MoveInput::FLY | MoveInput::SNEAK, 10, &world);
    assert!(down.pos.y < up.pos.y - U, "flies back down: {}", down.pos.y);
    // Releasing FLY there falls instead of hanging in the air.
    let mut fall = up;
    step_player(&mut fall, input(0, NONE), &world);
    assert!(fall.vel.y < 0 && fall.pos.y < up.pos.y);
}

#[test]
fn the_horizontal_world_border_is_a_wall_walking_and_flying() {
    use game_voxel::WORLD_HALF_EXTENT;
    // The last chunk column before +X's border; the next one is outside the world.
    let last = WORLD_HALF_EXTENT / 32 - 1;
    let world = chunks_world(&[last - 1, last], &[-1, 0], Some(-1));
    let start = SubBlockPos::new((WORLD_HALF_EXTENT - 4) * U, 0, U / 2);
    let wall = WORLD_HALF_EXTENT * U - PLAYER_HALF_WIDTH;
    // Yaw 0 looks towards -Z, so RIGHT is +X.
    let mut walker = standing();
    walker.pos = start;
    let walker = run_buttons(walker, MoveInput::RIGHT | MoveInput::SPRINT, 60, &world);
    assert_eq!(walker.pos.x, wall, "against the border");
    assert_eq!(walker.vel.x, 0);
    assert!(walker.movement.on_ground);

    let mut flyer = can_fly(standing());
    flyer.pos = SubBlockPos::new(start.x, 2 * U, start.z);
    let flyer = run_buttons(
        flyer,
        MoveInput::FLY | MoveInput::RIGHT | MoveInput::SPRINT,
        60,
        &world,
    );
    assert_eq!(flyer.pos.x, wall);
    assert_eq!(flyer.vel.x, 0);
    // And back the other way at once.
    let back = run_buttons(flyer, MoveInput::FLY | MoveInput::LEFT, 5, &world);
    assert!(back.pos.x < wall);
}

#[test]
fn a_frozen_player_can_turn_back_at_once() {
    let mut world = floor_world();
    world.remove_chunk(ChunkPos::new(0, 0, -1));
    let mut s = can_fly(standing());
    s.pos = SubBlockPos::new(U / 2, U, U / 2);
    // Flies towards -Z until the unloaded chunk stops it.
    let frozen = run_buttons(s, MoveInput::FLY | MoveInput::FORWARD, 30, &world);
    assert_eq!(
        frozen.vel,
        SubBlockPos::default(),
        "frozen: velocity zeroed"
    );
    assert!(frozen.pos.z >= 0);
    // Pushing on keeps it there; backing off moves it from the next tick.
    assert_eq!(
        run_buttons(frozen, MoveInput::FLY | MoveInput::FORWARD, 5, &world).pos,
        frozen.pos
    );
    let mut back = frozen;
    step_player(
        &mut back,
        input(0, MoveInput::FLY | MoveInput::BACK),
        &world,
    );
    assert!(back.pos.z > frozen.pos.z, "moved away: {:?}", back.pos);
}

mod noclip;

mod step;

mod branching;
