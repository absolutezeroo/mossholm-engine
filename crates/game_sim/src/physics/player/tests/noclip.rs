//! Noclip (ADR 0031): honoured only while flying and with the ability; blocks stop nothing,
//! the border and unloaded chunks still do; never entombed by releasing a key.

use super::*;

/// Flies with the given buttons and noclip modes.
fn fly_input(buttons: u8, modes: u8) -> MoveInput {
    MoveInput {
        modes,
        ..input(0, MoveInput::FLY | buttons)
    }
}

/// `s` allowed to fly and to noclip.
fn can_noclip(s: PlayerState) -> PlayerState {
    let mut s = can_fly(s);
    s.abilities.noclip = true;
    s
}

/// Runs `ticks` ticks of `input` and returns the final state.
fn run(mut s: PlayerState, input: MoveInput, ticks: u32, world: &VoxelWorld) -> PlayerState {
    for _ in 0..ticks {
        step_player(&mut s, input, world);
    }
    s
}

/// The floor world with a stone block from `x0` to `x1` (inclusive), `y` 0 to 3, every `z`.
fn walled(x0: i32, x1: i32) -> VoxelWorld {
    let mut world = floor_world();
    for x in x0..=x1 {
        for y in 0..=3 {
            for z in -32..32 {
                world.set_block(BlockPos::new(x, y, z), STONE);
            }
        }
    }
    world
}

/// Hovering at x = 0.5, one block above the floor.
fn hovering() -> PlayerState {
    let mut s = standing();
    s.pos = SubBlockPos::new(U / 2, U, U / 2);
    s.movement = MoveState::default();
    s
}

#[test]
fn noclip_flies_through_blocks_and_flight_alone_does_not() {
    let world = walled(2, 3);
    // Yaw 0 looks towards -Z, so RIGHT is +X.
    let through = run(
        can_noclip(hovering()),
        fly_input(MoveInput::RIGHT, MoveInput::NOCLIP),
        40,
        &world,
    );
    assert!(
        through.pos.x > 4 * U + PLAYER_HALF_WIDTH,
        "beyond the wall: {}",
        through.pos.x
    );
    assert!(through.movement.noclipping() && through.movement.flying());

    let stopped = run(
        can_fly(hovering()),
        fly_input(MoveInput::RIGHT, MoveInput::NOCLIP),
        40,
        &world,
    );
    assert_eq!(
        stopped.pos.x,
        2 * U - PLAYER_HALF_WIDTH,
        "the ability is needed"
    );
    assert!(!stopped.movement.noclipping());
}

#[test]
fn noclip_without_flying_changes_nothing() {
    let world = walled(2, 3);
    let mut walker = can_noclip(standing());
    walker.abilities.fly = false;
    let with_bit = MoveInput {
        modes: MoveInput::NOCLIP,
        ..input(0, MoveInput::RIGHT)
    };
    let a = run(walker, with_bit, 40, &world);
    let b = run(walker, input(0, MoveInput::RIGHT), 40, &world);
    assert_eq!(a, b);
    assert_eq!(a.pos.x, 2 * U - PLAYER_HALF_WIDTH);
    // Allowed to fly but walking: the floor still holds (Luanti's rule).
    let c = run(can_noclip(standing()), with_bit, 40, &world);
    assert_eq!(c.pos.y, 0, "on the floor");
    assert_eq!(c.pos.x, 2 * U - PLAYER_HALF_WIDTH);
    assert!(!c.movement.noclipping());
}

#[test]
fn noclip_still_stops_at_the_border_and_freezes_at_an_unloaded_chunk() {
    use game_voxel::WORLD_HALF_EXTENT;
    let last = WORLD_HALF_EXTENT / 32 - 1;
    let world = chunks_world(&[last - 1, last], &[-1, 0], Some(-1));
    let mut s = can_noclip(hovering());
    s.pos = SubBlockPos::new((WORLD_HALF_EXTENT - 4) * U, 2 * U, U / 2);
    let s = run(
        s,
        fly_input(MoveInput::RIGHT | MoveInput::SPRINT, MoveInput::NOCLIP),
        60,
        &world,
    );
    assert_eq!(
        s.pos.x,
        WORLD_HALF_EXTENT * U - PLAYER_HALF_WIDTH,
        "the border is a wall"
    );

    let mut world = floor_world();
    world.remove_chunk(ChunkPos::new(0, 0, -1));
    let frozen = run(
        can_noclip(hovering()),
        fly_input(MoveInput::FORWARD, MoveInput::NOCLIP),
        30,
        &world,
    );
    assert!(
        frozen.pos.z >= 0,
        "never into an unloaded chunk: {}",
        frozen.pos.z
    );
    assert_eq!(frozen.vel, SubBlockPos::default());
}

#[test]
fn releasing_the_keys_inside_blocks_keeps_noclip_until_out() {
    let world = walled(2, 6);
    // Into the middle of the stone.
    let inside = run(
        can_noclip(hovering()),
        fly_input(MoveInput::RIGHT, MoveInput::NOCLIP),
        12,
        &world,
    );
    assert!(overlaps_solid(
        &world,
        test_registry(),
        player_aabb(inside.pos)
    ));
    // Every key released: still flying and noclipping, no fall.
    let still = run(inside, input(0, NONE), 10, &world);
    assert!(still.movement.flying() && still.movement.noclipping());
    assert_eq!(still.pos.y, inside.pos.y, "no gravity inside");
    // Walking on without any mode crosses the rest of the stone, then falls once out.
    let mut s = still;
    let mut out_at = None;
    for tick in 0..120 {
        step_player(&mut s, input(0, MoveInput::RIGHT), &world);
        if !overlaps_solid(&world, test_registry(), player_aabb(s.pos)) {
            out_at = Some(tick);
            break;
        }
    }
    assert!(out_at.is_some(), "it comes out of the stone");
    assert!(s.pos.x > 7 * U);
    let fallen = run(s, input(0, NONE), 60, &world);
    assert!(!fallen.movement.flying() && !fallen.movement.noclipping());
    assert_eq!(fallen.pos.y, 0, "landed on the floor");
}

#[test]
fn a_revoked_noclip_inside_blocks_no_longer_holds() {
    let world = walled(2, 6);
    let mut inside = run(
        can_noclip(hovering()),
        fly_input(MoveInput::RIGHT, MoveInput::NOCLIP),
        12,
        &world,
    );
    inside.abilities.noclip = false;
    let after = run(inside, fly_input(NONE, MoveInput::NOCLIP), 1, &world);
    assert!(
        !after.movement.noclipping(),
        "the server rescues it (ADR 0031)"
    );
    inside.abilities.fly = false;
    inside.abilities.noclip = true;
    let after = run(inside, input(0, NONE), 1, &world);
    assert!(!after.movement.noclipping() && !after.movement.flying());
}

/// The "stay inside" rule keeps only a player that noclipped: one put inside blocks while
/// flying without noclip (a teleport, a spawn) is not switched to noclip, and one that never
/// flew is not made to fly.
#[test]
fn only_a_noclipping_player_is_kept_noclipping_inside_blocks() {
    let world = walled(2, 6);
    let mut flier = can_noclip(hovering());
    flier.pos.x = 4 * U;
    flier.movement.prev_buttons = MoveInput::FLY;
    let after = run(flier, fly_input(MoveInput::RIGHT, 0), 1, &world);
    assert!(!after.movement.noclipping(), "noclip only when asked");
    let mut walker = flier;
    walker.movement = MoveState::default();
    let after = run(walker, input(0, NONE), 1, &world);
    assert!(!after.movement.flying() && !after.movement.noclipping());
}

/// Touching a face is not inside: a noclipper hovering against a wall leaves noclip at once.
#[test]
fn a_noclipper_touching_a_wall_leaves_noclip_when_released() {
    let world = walled(2, 3);
    let mut s = can_noclip(hovering());
    s.pos.x = 2 * U - PLAYER_HALF_WIDTH;
    s.movement.prev_buttons = MoveInput::FLY;
    s.movement.prev_modes = MoveInput::NOCLIP;
    let after = run(s, fly_input(NONE, 0), 1, &world);
    assert!(after.movement.flying() && !after.movement.noclipping());
}

proptest::proptest! {
    /// Without the noclip ability, or without flight, the noclip bit (and every other mode
    /// bit) changes nothing: any input sequence gives exactly the trajectory of the same
    /// sequence with no mode bit.
    #[test]
    fn the_noclip_bit_without_its_ability_or_flight_changes_nothing(
        inputs in proptest::collection::vec(
            (proptest::num::u16::ANY, proptest::num::u8::ANY, proptest::num::u8::ANY),
            1..120,
        ),
        start_y in 0..(8 * U),
        fly_ability in proptest::bool::ANY,
    ) {
        let world = walled(2, 3);
        let mut with_bits = standing();
        with_bits.pos.y = start_y;
        with_bits.movement = MoveState::default();
        // Either no noclip ability, or noclip without the flight it needs.
        with_bits.abilities.fly = fly_ability;
        with_bits.abilities.noclip = !fly_ability;
        let mut without = with_bits;
        for (yaw, buttons, modes) in inputs {
            step_player(
                &mut with_bits,
                MoveInput { modes, ..input(yaw, buttons) },
                &world,
            );
            step_player(&mut without, input(yaw, buttons), &world);
            proptest::prop_assert_eq!(with_bits, without);
        }
    }
}
