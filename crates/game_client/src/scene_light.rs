//! What the light of the scene follows, each frame: what the player holds ([`held_light`]), the view
//! the server grants and the fluid the eye is in ([`fog`]), and the materials the look goes into
//! ([`materials`]). How a pixel is lit is `shading`'s, below.
//!
//! Windowed app only ([`build_app`](crate::build_app)).

pub(crate) mod fog;
mod held_light;
pub(crate) mod materials;

use bevy::prelude::*;

pub(crate) fn plugin(app: &mut App) {
    app.add_plugins((materials::plugin, held_light::plugin, fog::plugin));
}
