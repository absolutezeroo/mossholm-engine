//! F4 free camera: detaches the camera from the player to look around, with Bevy's own
//! controller (`bevy::camera_controller::free_camera`, feature `bevy/free_camera`).
//!
//! Client only: the player stands still because the client keeps sending its input with no
//! movement button (`player::control::write_move_input`), so the server and prediction keep
//! ticking. While free, the orbit camera, our cursor grab, block editing and the block bar
//! pause ([`camera_attached`]): only one of {player input, free camera} reads the movement
//! keys. Keys are physical (`KeyCode`), like the rest of the client: on AZERTY, forward /
//! left / down are Z / Q / A.
//!
//! Controls: mouse looks, W/A/S/D move, E/Q up/down, Left Shift faster, scroll changes the
//! speed, Escape or F4 re-attaches the camera to the player.
//!
//! Known limit: the camera only sees the chunks the server streams around the player (the
//! client never asks for a chunk, INV-18).

use bevy::{
    camera_controller::free_camera::{
        FreeCamera, FreeCameraPlugin, FreeCameraState, run_freecamera_controller,
    },
    prelude::*,
};

use crate::player::aim::TargetedBlock;
use crate::player::camera::{CameraTarget, OrbitCamera};

/// Toggles the free camera.
pub const TOGGLE: KeyCode = KeyCode::F4;

/// Free camera tunables. Not loaded from a file yet: the client settings layer
/// (`settings.ron`, step C5 of `docs/specs/0020-configuration.md`) will load it (INV-22).
/// Applied each time the free camera is switched on.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct FreeCameraSettings {
    /// Speed in blocks per second, before the scroll scale.
    pub walk_speed: f32,
    /// Speed with Left Shift held, blocks per second, before the scroll scale.
    pub run_speed: f32,
    /// Range of the scroll speed scale (a multiplier of both speeds).
    pub min_speed_scale: f32,
    pub max_speed_scale: f32,
    /// Each scroll line multiplies the speed by `e^scroll_factor`.
    pub scroll_factor: f32,
    /// Bevy's controller turns `sensitivity / 180` radians per mouse count.
    pub sensitivity: f32,
}

impl Default for FreeCameraSettings {
    fn default() -> Self {
        Self {
            // Bevy's 5 / 15 are slow for a voxel world.
            walk_speed: 10.0,
            run_speed: 30.0,
            min_speed_scale: 0.1,
            max_speed_scale: 20.0,
            // About x1.22 per scroll line.
            scroll_factor: 0.2,
            // 0.003 radians per count, the orbit camera's sensitivity.
            sensitivity: 0.54,
        }
    }
}

impl FreeCameraSettings {
    fn controller(&self) -> FreeCamera {
        FreeCamera {
            walk_speed: self.walk_speed,
            run_speed: self.run_speed,
            scroll_factor: self.scroll_factor,
            sensitivity: self.sensitivity,
            // The F4 that switches the controller on also grabs the cursor in the same
            // frame (`toggle` runs first), so the mouse looks around at once; switching it
            // off releases the cursor (Bevy's disabled branch).
            keyboard_key_toggle_cursor_grab: TOGGLE,
            ..default()
        }
    }
}

pub fn plugin(app: &mut App) {
    if !app.is_plugin_added::<FreeCameraPlugin>() {
        app.add_plugins(FreeCameraPlugin);
    }
    app.init_resource::<FreeCameraSettings>()
        .add_observer(attach_controller)
        .add_systems(
            RunFixedMainLoop,
            (
                toggle.before(run_freecamera_controller),
                clamp_speed.after(run_freecamera_controller),
            )
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        );
}

/// Run condition: the camera follows the player (the free camera is off).
pub fn camera_attached(cameras: Query<'_, '_, &FreeCameraState>) -> bool {
    !cameras.iter().any(|state| state.enabled)
}

/// Gives the orbit camera a switched-off free camera controller.
fn attach_controller(
    add: On<'_, '_, Add<OrbitCamera>>,
    settings: Res<'_, FreeCameraSettings>,
    mut commands: Commands<'_, '_>,
) {
    // Inserted explicitly: the required default is enabled.
    let mut state = FreeCameraState::default();
    state.enabled = false;
    commands
        .entity(add.entity)
        .insert((settings.controller(), state));
}

/// F4 switches the free camera on or off, Escape off. Switched on, it starts where the orbit
/// camera is, looking the same way.
fn toggle(
    keys: Res<'_, ButtonInput<KeyCode>>,
    settings: Res<'_, FreeCameraSettings>,
    mut cameras: Query<'_, '_, (&Transform, &mut FreeCamera, &mut FreeCameraState)>,
    mut targets: Query<'_, '_, &mut Visibility, With<CameraTarget>>,
    targeted: Option<ResMut<'_, TargetedBlock>>,
) {
    let Ok((transform, mut controller, mut state)) = cameras.single_mut() else {
        return;
    };
    if !(keys.just_pressed(TOGGLE) || (state.enabled && keys.just_pressed(KeyCode::Escape))) {
        return;
    }
    state.enabled = !state.enabled;
    if !state.enabled {
        // The orbit camera takes over again where it was (`follow_target`).
        return;
    }
    // Bevy reads yaw/pitch from the transform only once (its `initialized` is private).
    let (yaw, pitch, _roll) = transform.rotation.to_euler(EulerRot::YXZ);
    state.yaw = yaw;
    state.pitch = pitch;
    state.velocity = Vec3::ZERO;
    state.rotation_curve = None;
    *controller = settings.controller();
    // The orbit camera hides the player when zoomed in on it: show it to the free camera.
    for mut visibility in &mut targets {
        *visibility = Visibility::Inherited;
    }
    // No aiming while free: no stale highlighted block.
    if let Some(mut targeted) = targeted {
        targeted.0 = None;
    }
}

fn clamp_speed(
    settings: Res<'_, FreeCameraSettings>,
    mut cameras: Query<'_, '_, &mut FreeCameraState>,
) {
    for mut state in &mut cameras {
        // Not `clamp`, which panics on an inverted range (settings are not validated yet).
        state.speed_multiplier = state
            .speed_multiplier
            .max(settings.min_speed_scale)
            .min(settings.max_speed_scale);
    }
}

/// The F3 overlay line while the free camera is on.
pub fn overlay_line(position: Vec3) -> String {
    format!(
        "FREE CAMERA  XYZ: {:.2} / {:.2} / {:.2}",
        position.x, position.y, position.z
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_line_shows_the_camera_position() {
        assert_eq!(
            overlay_line(Vec3::new(1.0, -2.5, 30.126)),
            "FREE CAMERA  XYZ: 1.00 / -2.50 / 30.13"
        );
    }
}
