//! Developer tools: the F3 debug overlay.

pub mod overlay;

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    app.add_plugins(overlay::plugin);
}
