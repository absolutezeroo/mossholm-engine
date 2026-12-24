//! Flying: no gravity, up and down, its speeds and their levels, what it collides with, and that
//! only the ability gives it.

use game_voxel::{BlockPos, ChunkPos};

use super::{
    FLY, U, can_fly, can_fly_up_to, floor_world, horizontal_speed_sq, input, input_at, run_buttons,
    scripted_input, standing, step_player,
};
use crate::physics::player::*;
use crate::test_app::STONE;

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
