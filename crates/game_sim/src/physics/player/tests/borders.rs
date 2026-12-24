//! The edges of what a player may reach: chunks not loaded, the world's ceiling and its
//! horizontal border.

use game_voxel::ChunkPos;

use super::{
    NONE, U, can_fly, chunks_world, floor_world, input, run_buttons, standing, step_player,
};
use crate::physics::player::*;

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

// World border and loaded-area edge (ADR 0026 amendment).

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
