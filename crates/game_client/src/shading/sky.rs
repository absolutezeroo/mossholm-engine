//! What the sky is at this moment ([`SkyNow`], ADR 0080): the light of an open sky and the
//! colours of the sky itself, which the fog takes too. `skies::now` writes it each frame from the
//! hour and the packs, unless `game/sky` (the debug channel) holds it ([`SkyHeld`]).
//!
//! [`DrawnSky`] is what a frame draws of it, chosen by `scene_light::fog`: the menus keep the constant
//! sky they are written over, and an eye in a fluid sees that fluid's fog all around.
//! [`frame_light`](super::frame_light) takes it to the shaders, and [`triangle`] draws it, with what
//! hangs in it ([`objects`]).

pub mod clouds;
pub mod falling;
pub mod limit;
pub mod objects;
pub mod options;
pub mod triangle;

use bevy::prelude::*;

use crate::SKY;

/// The sky of this moment. Out-of-range values are clamped where they are used
/// ([`FrameLight::new`](super::frame_light::FrameLight::new)).
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct SkyNow {
    /// What the light of an open sky is worth, a factor in linear light: 1 is full day; at 0
    /// only the blocks light, over `ShadingSettings::darkness`.
    pub level: f32,
    /// The colour of that light.
    pub tint: Color,
    /// The colour of the sky from [`Self::horizon_degrees`] up.
    pub zenith: Color,
    /// Its colour at the horizon, and below.
    pub horizon: Color,
    /// The horizon's colour on one side, the one light comes from at dawn and dusk.
    pub lit: Color,
    /// Which side: 0 is north (-Z), 90 west (-X), as the debug channel's cameras.
    pub lit_yaw: f32,
    /// How high above the horizon the zenith's colour is reached, in degrees (5 to 90).
    pub horizon_degrees: f32,
    /// How near the fog is.
    pub fog: SkyFog,
    /// How much is seen of what hangs in it, 0 to 1.
    pub clear: f32,
    /// Whether what is far under it is seen, its clouds first: not from inside a fluid.
    pub open: bool,
}

/// Where a sky's fog is, as shares of the distance drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyFog {
    /// Where it starts; `None`: where the player's settings say.
    pub start: Option<f32>,
    /// Where it hides everything.
    pub end: f32,
}

impl Default for SkyFog {
    fn default() -> Self {
        Self {
            start: None,
            end: 1.0,
        }
    }
}

/// Whether [`SkyNow`] stays as `game/sky` set it, whatever the hour.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkyHeld(pub bool);

impl Default for SkyNow {
    /// Full day, white, one colour all around: what was drawn before the sky had an hour.
    fn default() -> Self {
        Self {
            level: 1.0,
            tint: Color::WHITE,
            zenith: SKY,
            horizon: SKY,
            lit: SKY,
            lit_yaw: 270.0,
            horizon_degrees: 35.0,
            fog: SkyFog::default(),
            clear: 1.0,
            open: true,
        }
    }
}

impl SkyNow {
    /// The same light, `color` wherever one looks and nothing else.
    #[must_use]
    pub fn all_around(self, color: Color) -> Self {
        Self {
            zenith: color,
            horizon: color,
            lit: color,
            clear: 0.0,
            open: false,
            ..self
        }
    }
}

/// The sky this frame draws, no faster than [`limit`] lets it change. Written by `scene_light::fog` alone.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawnSky(pub SkyNow);
