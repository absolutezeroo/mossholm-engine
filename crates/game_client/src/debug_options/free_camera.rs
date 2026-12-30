//! The free camera's key and settings, and whether it is on. What it does is in `debug::free_camera`.

use bevy::{
    camera_controller::free_camera::{FreeCamera, FreeCameraState},
    prelude::*,
};

/// Toggles the free camera.
pub const TOGGLE: KeyCode = KeyCode::F4;

/// Free camera tunables (INV-22): `Default` is the code default, the `free_camera` section of
/// the client's `client.ron` (`crate::settings`) overrides it. Applied each time the free
/// camera is switched on.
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
    pub fn controller(&self) -> FreeCamera {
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

/// Run condition: the camera follows the player (the free camera is off).
pub fn camera_attached(cameras: Query<'_, '_, &FreeCameraState>) -> bool {
    !cameras.iter().any(|state| state.enabled)
}
