//! The local player: control and simulation glue, third-person camera, block aiming.

pub mod aim;
pub mod camera;
pub mod control;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    app.add_plugins((camera::plugin, aim::plugin, control::plugin));
}
