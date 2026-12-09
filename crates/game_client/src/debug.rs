//! Developer tools: the F3 debug overlay, the F4 free camera.

pub mod free_camera;
pub mod overlay;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    app.add_plugins((overlay::plugin, free_camera::plugin));
}
