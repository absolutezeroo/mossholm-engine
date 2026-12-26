//! What the sky is at this moment ([`SkyNow`], ADR 0080): what the light of an open sky is
//! worth, read by [`frame_light`](super::frame_light) each frame. Nothing moves it by itself
//! yet: it is full day until `game/sky` (the debug channel) says otherwise.

use bevy::prelude::*;

/// The sky of this frame. Out-of-range values are clamped where they are used
/// ([`FrameLight::new`](super::frame_light::FrameLight::new)).
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct SkyNow {
    /// What the light of an open sky is worth, a factor in linear light: 1 is full day; at 0
    /// only the blocks light, over `ShadingSettings::darkness`.
    pub level: f32,
    /// The colour of that light.
    pub tint: Color,
}

impl Default for SkyNow {
    /// Full day, white: the light that was drawn before the sky had an hour.
    fn default() -> Self {
        Self {
            level: 1.0,
            tint: Color::WHITE,
        }
    }
}
