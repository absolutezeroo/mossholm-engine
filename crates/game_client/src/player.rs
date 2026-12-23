//! The local player: control and simulation glue, third-person camera, block aiming and its
//! crosshair, and when the controls read the keys and the mouse (`input_gate`).

pub mod aim;
pub mod camera;
pub mod control;
pub mod correction;
pub mod crosshair;
pub mod input_gate;

use bevy::prelude::*;

/// What the player's keys and mouse do before the fixed loop (`RunFixedMainLoop`): block edits,
/// toggles, the camera's look and the cursor's grab. The debug free camera runs after it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PlayerControlSystems;

pub fn plugin(app: &mut App) {
    app.add_plugins((
        camera::plugin,
        aim::plugin,
        control::plugin,
        correction::plugin,
        crosshair::plugin,
    ));
}
