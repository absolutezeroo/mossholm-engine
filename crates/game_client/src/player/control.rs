//! Local player: keyboard + camera yaw sampled into `MoveInput` before the fixed loop,
//! simulated by `game_sim` at 30 Hz, drawn interpolated between ticks; block editing.
//!
//! System order follows Bevy's `physics_in_fixed_timestep` example: input before the fixed
//! main loop, interpolation and camera after it.

use bevy::{
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use game_protocol::MoveInput;
use game_sim::{
    Blocks, Edit, EditCooldown, PlayerInput, PrevSimPos, SimPos, Tick, VoxelWorld, player_aabb,
    player_bundle, try_edit,
};
use game_voxel::{BlockFlags, BlockId, BlockPos, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use crate::player::aim::TargetedBlock;
use crate::player::camera::{self, CameraTarget, OrbitCamera};
use crate::terrain::chunks::{self, ChunkEntities, ChunkMaterial};

/// The locally controlled player.
#[derive(Component)]
pub struct LocalPlayer;

/// A jump pressed between two ticks, kept until a tick has read it. Without it, a tap
/// shorter than a tick (33 ms) could be missed.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct JumpLatch {
    pressed_at: Option<Tick>,
}

impl JumpLatch {
    pub fn press(&mut self, now: Tick) {
        self.pressed_at = Some(now);
    }

    pub fn is_pending(&self) -> bool {
        self.pressed_at.is_some()
    }

    /// Called after the fixed loop: clears the latch once a tick has run since the press.
    pub fn after_fixed_loop(&mut self, now: Tick) {
        if self.pressed_at.is_some_and(|at| at != now) {
            self.pressed_at = None;
        }
    }
}

/// Block placed by right click, chosen with keys 1 to 4.
/// Slot of the block placed by right click, among the placeable blocks of the loaded content
/// in registry order; keys 1 to 9 pick it.
#[derive(Resource, Default)]
pub struct SelectedBlock(pub usize);

#[derive(Resource, Default)]
struct LocalEditCooldown(EditCooldown);

pub fn plugin(app: &mut App) {
    app.init_resource::<JumpLatch>()
        .init_resource::<LocalEditCooldown>()
        .init_resource::<SelectedBlock>()
        .add_systems(Startup, spawn_player)
        .add_systems(
            RunFixedMainLoop,
            (
                // Before `grab_cursor`, so the click that grabs the cursor edits nothing.
                (select_block, edit_blocks).before(camera::grab_cursor),
                sample_input.after(camera::mouse_look),
            )
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        .add_systems(
            RunFixedMainLoop,
            (clear_jump_latch, interpolate_player)
                .before(camera::follow_target)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
}

fn spawn_player(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
) {
    let ground = (-64..64)
        .rev()
        .find(|&y| chunks::is_solid(&world, &blocks, BlockPos::new(0, y, 0)) == Some(true))
        .unwrap_or(0);
    // Middle of the column, feet on top of the ground block.
    let top = SubBlockPos::from_block(BlockPos::new(0, ground + 1, 0));
    let feet = SubBlockPos::new(SUB_BLOCK_UNITS / 2, top.y, SUB_BLOCK_UNITS / 2);
    commands.spawn((
        LocalPlayer,
        CameraTarget,
        player_bundle(feet),
        Transform::from_translation(to_vec3(feet)),
        Visibility::default(),
        children![(
            // 0.6 wide, 1.8 tall: the player AABB of ADR 0008.
            Mesh3d(meshes.add(Capsule3d::new(0.3, 1.2))),
            MeshMaterial3d(materials.add(Color::srgb(0.95, 0.45, 0.3))),
            Transform::from_xyz(0.0, 0.9, 0.0),
        )],
    ));
}

/// Keys are physical positions: W/A/S/D is Z/Q/S/D on an AZERTY keyboard.
fn sample_input(
    keys: Res<'_, ButtonInput<KeyCode>>,
    tick: Res<'_, Tick>,
    cameras: Query<'_, '_, &OrbitCamera>,
    mut latch: ResMut<'_, JumpLatch>,
    mut players: Query<'_, '_, &mut PlayerInput, With<LocalPlayer>>,
) {
    let (Ok(orbit), Ok(mut input)) = (cameras.single(), players.single_mut()) else {
        return;
    };
    if keys.just_pressed(KeyCode::Space) {
        latch.press(*tick);
    }
    let bit = |held: bool, button: u8| if held { button } else { 0 };
    let buttons = bit(keys.pressed(KeyCode::KeyW), MoveInput::FORWARD)
        | bit(keys.pressed(KeyCode::KeyS), MoveInput::BACK)
        | bit(keys.pressed(KeyCode::KeyA), MoveInput::LEFT)
        | bit(keys.pressed(KeyCode::KeyD), MoveInput::RIGHT)
        | bit(
            keys.pressed(KeyCode::Space) || latch.is_pending(),
            MoveInput::JUMP,
        )
        | bit(keys.pressed(KeyCode::ShiftLeft), MoveInput::SPRINT)
        | bit(keys.pressed(KeyCode::ControlLeft), MoveInput::SNEAK);
    input.0 = MoveInput {
        yaw: orbit.move_yaw(),
        buttons,
    };
}

fn clear_jump_latch(tick: Res<'_, Tick>, mut latch: ResMut<'_, JumpLatch>) {
    latch.after_fixed_loop(*tick);
}

/// Draws the player between its last two simulated positions, so motion is smooth at any
/// frame rate while the simulation runs at 30 Hz.
fn interpolate_player(
    time: Res<'_, Time<Fixed>>,
    mut players: Query<'_, '_, (&PrevSimPos, &SimPos, &mut Transform), With<LocalPlayer>>,
) {
    let t = time.overstep_fraction();
    for (prev, current, mut transform) in &mut players {
        transform.translation = to_vec3(prev.0).lerp(to_vec3(current.0), t);
    }
}

/// Fixed-point position to world units (blocks), for rendering only.
pub fn to_vec3(pos: SubBlockPos) -> Vec3 {
    Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) / SUB_BLOCK_UNITS as f32
}

fn select_block(
    keys: Res<'_, ButtonInput<KeyCode>>,
    blocks: Res<'_, Blocks>,
    mut selected: ResMut<'_, SelectedBlock>,
) {
    const SLOTS: [KeyCode; 9] = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    if let Some(slot) = SLOTS.iter().position(|&key| keys.just_pressed(key)) {
        selected.0 = slot;
        if let Some(block) = placeable_blocks(&blocks).nth(slot) {
            info!("Selected block: {}", blocks.name(block).unwrap_or("?"));
        }
    }
}

/// Blocks the player may place, in registry order: the hotbar until there is an inventory.
pub fn placeable_blocks(registry: &BlockRegistry) -> impl Iterator<Item = BlockId> + '_ {
    (0..registry.len())
        .filter_map(|i| u16::try_from(i).ok().map(BlockId))
        .filter(|&id| registry.is(id, BlockFlags::PLACEABLE))
}

/// Left click breaks the targeted block, right click places the selected block against the
/// targeted face. The rules (support, free cell, players, cooldown) are `game_sim::try_edit`,
/// the same function the server will run; reach was already checked by the aiming.
// ponytail: edits apply locally only; the network step sends them as intents to the server.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it reads"
)]
fn edit_blocks(
    mouse: Res<'_, ButtonInput<MouseButton>>,
    windows: Query<'_, '_, &CursorOptions, With<PrimaryWindow>>,
    targeted: Res<'_, TargetedBlock>,
    selected: Res<'_, SelectedBlock>,
    tick: Res<'_, Tick>,
    players: Query<'_, '_, &SimPos>,
    mut cooldown: ResMut<'_, LocalEditCooldown>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    material: Option<Res<'_, ChunkMaterial>>,
    mut entities: ResMut<'_, ChunkEntities>,
) {
    let grabbed = windows
        .single()
        .is_ok_and(|cursor| cursor.grab_mode != CursorGrabMode::None);
    let (Some(hit), Some(material), true) = (targeted.0, material, grabbed) else {
        return;
    };
    let edit = if mouse.just_pressed(MouseButton::Left) {
        Edit::Break { block: hit.block }
    } else if mouse.just_pressed(MouseButton::Right) {
        // No face when the ray starts inside a block: nothing to place against.
        let Some(face) = hit.face else { return };
        let Some(block) = placeable_blocks(&blocks).nth(selected.0) else {
            return;
        };
        Edit::Place {
            against: hit.block,
            face,
            block,
        }
    } else {
        return;
    };
    let bodies: Vec<_> = players.iter().map(|pos| player_aabb(pos.0)).collect();
    let Ok(applied) = try_edit(&mut world, &blocks, edit, &bodies, &mut cooldown.0, *tick) else {
        // ponytail: a refused edit is silent until there is UI feedback.
        return;
    };
    for chunk in applied.pos.chunks_to_remesh() {
        chunks::remesh(
            chunk,
            &world,
            &blocks,
            &mut commands,
            &mut meshes,
            &material,
            &mut entities,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_tap_survives_until_a_tick_reads_it() {
        let mut latch = JumpLatch::default();
        latch.press(Tick(5));
        // Frame without a tick: still pending.
        latch.after_fixed_loop(Tick(5));
        assert!(latch.is_pending());
        // A tick ran: consumed.
        latch.after_fixed_loop(Tick(6));
        assert!(!latch.is_pending());
    }

    #[test]
    fn latch_survives_tick_wrap_around() {
        let mut latch = JumpLatch::default();
        latch.press(Tick(u32::MAX));
        latch.after_fixed_loop(Tick(u32::MAX));
        assert!(latch.is_pending());
        latch.after_fixed_loop(Tick(0));
        assert!(!latch.is_pending());
    }

    #[test]
    fn fixed_point_converts_to_blocks() {
        assert_eq!(
            to_vec3(SubBlockPos::new(4096, -2048, 6144)),
            Vec3::new(1.0, -0.5, 1.5)
        );
    }
}
