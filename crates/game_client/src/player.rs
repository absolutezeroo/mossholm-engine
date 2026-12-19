//! The local player: control and simulation glue, third-person camera, block aiming and its
//! crosshair, and when the controls read the keys and the mouse (`input_gate`).

pub mod aim;
pub mod camera;
pub mod control;
pub mod crosshair;
pub mod input_gate;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    app.add_plugins((
        camera::plugin,
        aim::plugin,
        control::plugin,
        crosshair::plugin,
    ));
}
