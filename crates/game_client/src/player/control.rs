//! Local player: keyboard + camera yaw sampled into the networked input at each tick, which
//! game_net hands to `game_sim` (prediction) and sends to the server; drawn interpolated
//! between ticks; block editing.
//!
//! The local player entity comes from the server (`net::players` attaches [`LocalPlayer`]).
//! System order follows Bevy's `physics_in_fixed_timestep` example: camera yaw before the
//! fixed main loop, interpolation and camera after it.

use bevy::{
    camera_controller::free_camera::FreeCameraState,
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use game_net::{IntentChannel, LocalInputMarker, MoveAction, MoveActionState, WriteMoveInput};
use game_protocol::{ClientIntent, MoveInput};
use game_sim::{
    Blocks, Edit, EditCooldown, PrevSimPos, SimPos, Tick, VoxelWorld, player_aabb, try_edit,
};
use game_voxel::{BlockFlags, BlockId, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageSender, is_in_rollback};

use crate::debug::free_camera::camera_attached;
use crate::net::edits::PredictedEdits;
use crate::player::aim::TargetedBlock;
use crate::player::camera::{self, OrbitCamera};
use crate::terrain::chunks::ChunkMeshes;

/// The locally controlled player.
#[derive(Component)]
pub struct LocalPlayer;

/// A jump pressed in a frame, kept until a tick has read it. Without it, a tap shorter than
/// a tick (33 ms) could fall in a frame that runs no tick and be missed.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct JumpLatch {
    pending: bool,
}

impl JumpLatch {
    pub fn press(&mut self) {
        self.pending = true;
    }

    /// Called by each tick's input sampling: whether a press is waiting, which this tick
    /// consumes.
    pub fn take(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }
}

/// Block placed by right click, chosen with keys 1 to 4.
/// Slot of the block placed by right click, among the placeable blocks of the loaded content
/// in registry order; keys 1 to 9 pick it.
#[derive(Resource, Default)]
pub struct SelectedBlock(pub usize);

#[derive(Resource, Default)]
pub struct LocalEditCooldown(EditCooldown);

pub fn plugin(app: &mut App) {
    app.init_resource::<JumpLatch>()
        .init_resource::<LocalEditCooldown>()
        .init_resource::<SelectedBlock>()
        .add_systems(
            RunFixedMainLoop,
            (
                // Before `grab_cursor`, so the click that grabs the cursor edits nothing.
                (select_block, edit_from_mouse.pipe(predict_edit)).before(camera::grab_cursor),
                latch_jump,
            )
                // The F4 free camera owns the keys and the mouse while it is on.
                .run_if(camera_attached)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        // Each tick, after this frame's camera yaw (`mouse_look`, before the fixed loop). Not
        // during a rollback: lightyear replays the recorded input there, and sampling would
        // consume the jump latch for a tick that is not sent.
        .add_systems(
            FixedPreUpdate,
            write_move_input
                .in_set(WriteMoveInput)
                .run_if(not(is_in_rollback)),
        )
        .add_systems(
            RunFixedMainLoop,
            interpolate_player
                .before(camera::follow_target)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
}

fn latch_jump(keys: Res<'_, ButtonInput<KeyCode>>, mut latch: ResMut<'_, JumpLatch>) {
    if keys.just_pressed(KeyCode::Space) {
        latch.press();
    }
}

/// This tick's input into the local player's networked input state: game_net copies it into
/// `PlayerInput` for prediction, lightyear sends it to the server. A held jump is sent held
/// at every tick; a tap at the first tick after it.
///
/// Keys are physical positions: W/A/S/D is Z/Q/S/D on an AZERTY keyboard.
///
/// While the F4 free camera is on, the keys are its own: the input is still sent every tick
/// (the server and prediction keep ticking), with no button, so the player stands still.
fn write_move_input(
    keys: Res<'_, ButtonInput<KeyCode>>,
    cameras: Query<'_, '_, (&OrbitCamera, Option<&FreeCameraState>)>,
    mut latch: ResMut<'_, JumpLatch>,
    mut players: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>,
) {
    let (Ok((orbit, free)), Ok(mut action)) = (cameras.single(), players.single_mut()) else {
        return;
    };
    let attached = !free.is_some_and(|state| state.enabled);
    // Consumed either way: a tap from before F4 must not jump after it.
    let jump = latch.take() || keys.pressed(KeyCode::Space);
    let bit = |held: bool, button: u8| if held && attached { button } else { 0 };
    let buttons = bit(keys.pressed(KeyCode::KeyW), MoveInput::FORWARD)
        | bit(keys.pressed(KeyCode::KeyS), MoveInput::BACK)
        | bit(keys.pressed(KeyCode::KeyA), MoveInput::LEFT)
        | bit(keys.pressed(KeyCode::KeyD), MoveInput::RIGHT)
        | bit(jump, MoveInput::JUMP)
        | bit(keys.pressed(KeyCode::ShiftLeft), MoveInput::SPRINT)
        | bit(keys.pressed(KeyCode::ControlLeft), MoveInput::SNEAK);
    action.0 = MoveAction(MoveInput {
        yaw: orbit.move_yaw(),
        buttons,
    });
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
/// targeted face: the edit for [`predict_edit`]. Reach was already checked by the aiming.
fn edit_from_mouse(
    mouse: Res<'_, ButtonInput<MouseButton>>,
    windows: Query<'_, '_, &CursorOptions, With<PrimaryWindow>>,
    targeted: Res<'_, TargetedBlock>,
    selected: Res<'_, SelectedBlock>,
    blocks: Res<'_, Blocks>,
) -> Option<Edit> {
    let grabbed = windows
        .single()
        .is_ok_and(|cursor| cursor.grab_mode != CursorGrabMode::None);
    let hit = targeted.0.filter(|_| grabbed)?;
    if mouse.just_pressed(MouseButton::Left) {
        Some(Edit::Break { block: hit.block })
    } else if mouse.just_pressed(MouseButton::Right) {
        Some(Edit::Place {
            against: hit.block,
            // No face when the ray starts inside a block: nothing to place against.
            face: hit.face?,
            block: placeable_blocks(&blocks).nth(selected.0)?,
        })
    } else {
        None
    }
}

/// Predicts `edit`: applies it now if the shared rules (`game_sim::try_edit`, the function
/// the server runs) accept it, remeshes, sends it as an `EditRequest`, and lets the server's
/// ack settle it (`net::edits`). Without a connection, or with too many unanswered edits,
/// nothing is edited.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it uses"
)]
pub fn predict_edit(
    In(edit): In<Option<Edit>>,
    tick: Res<'_, Tick>,
    players: Query<'_, '_, &SimPos>,
    mut cooldown: ResMut<'_, LocalEditCooldown>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut chunks: ChunkMeshes<'_, '_>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
) {
    let (Some(edit), Ok(mut sender)) = (edit, senders.single_mut()) else {
        return;
    };
    if predicted.is_full() {
        return;
    }
    let bodies: Vec<_> = players.iter().map(|pos| player_aabb(pos.0)).collect();
    let Ok(applied) = try_edit(&mut world, &blocks, edit, &bodies, &mut cooldown.0, *tick) else {
        // ponytail: a refused edit is silent until there is UI feedback.
        return;
    };
    let seq = predicted.predict(applied);
    sender.send::<IntentChannel>(ClientIntent::EditRequest { seq, edit });
    // Synchronous, so the edit shows in this frame on every chunk it touches.
    for chunk in applied.pos.chunks_to_remesh() {
        chunks.remesh_now(chunk, &world, &blocks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_is_read_by_exactly_one_tick() {
        let mut latch = JumpLatch::default();
        latch.press();
        // Frames without a tick read nothing: the press waits.
        assert!(latch.take(), "the next tick jumps");
        assert!(!latch.take(), "the tick after does not");
    }

    /// During a rollback lightyear replays recorded inputs: sampling there would consume a
    /// tap for a replayed tick that is never sent.
    #[test]
    fn rollback_ticks_neither_sample_nor_consume_the_jump() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<TargetedBlock>()
            .add_plugins(plugin);
        app.world_mut().spawn(OrbitCamera::default());
        let player = app
            .world_mut()
            .spawn((MoveActionState::default(), LocalInputMarker::default()))
            .id();
        let jump = |app: &App| {
            app.world()
                .get::<MoveActionState>(player)
                .unwrap()
                .0
                .0
                .buttons
                & MoveInput::JUMP
        };
        app.world_mut().resource_mut::<JumpLatch>().press();

        app.insert_resource(lightyear::prelude::Rollback::FromState);
        app.world_mut().run_schedule(FixedPreUpdate);
        assert_eq!(jump(&app), 0, "not sampled during a rollback");
        assert!(
            app.world_mut().resource_mut::<JumpLatch>().take(),
            "tap kept"
        );

        app.world_mut().resource_mut::<JumpLatch>().press();
        app.world_mut()
            .remove_resource::<lightyear::prelude::Rollback>();
        app.world_mut().run_schedule(FixedPreUpdate);
        assert_eq!(jump(&app), MoveInput::JUMP);
    }

    #[test]
    fn fixed_point_converts_to_blocks() {
        assert_eq!(
            to_vec3(SubBlockPos::new(4096, -2048, 6144)),
            Vec3::new(1.0, -0.5, 1.5)
        );
    }
}
