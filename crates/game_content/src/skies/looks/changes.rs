//! What a biome changes in the look of a sky ([`LookChange`]).

use super::{ByHour, Rgb, SkyColors};

/// One way of changing a colour into another.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mix {
    /// Multiplied by a colour, in linear light.
    Tint(Rgb),
    /// A share of the way to a colour, as the eye judges it.
    Toward(Rgb, f32),
    /// A share of the way to its own grey, `level` as light.
    Gray { level: f32, share: f32 },
}

/// What becomes of a colour, or of several that go together.
#[derive(Clone, PartialEq, Debug)]
pub enum ColorChange<T> {
    Mixed(Mix),
    /// Others in their place, by hour.
    Keys(ByHour<T>),
}

/// What becomes of the light of an open sky.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LightChange {
    /// Its level is multiplied by it.
    pub times: f32,
    /// Its colour is multiplied by it.
    pub tint: Rgb,
}

/// Fog brought nearer, never farther.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FogChange {
    /// Where it starts, a share of the distance drawn.
    pub start: Option<f32>,
    /// Where it hides everything, a share of the distance drawn.
    pub end: Option<f32>,
    /// The blocks that [`Self::end`] leaves in sight, however short the distance drawn.
    pub end_least: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct CloudChange {
    /// The share of the sky they cover instead.
    pub cover: Option<f32>,
    pub color: Option<ColorChange<Rgb>>,
}

/// What a biome changes. What it leaves out stays as it is.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct LookChange {
    pub sky: Option<ColorChange<SkyColors>>,
    pub light: Option<LightChange>,
    pub fog: Option<FogChange>,
    pub clouds: Option<CloudChange>,
}

/// How a biome's look gives way to the next one's.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Blend {
    /// How far around the player the biomes count, in blocks.
    pub blocks: f32,
    /// How long most of a change takes.
    pub seconds: f32,
}

impl Default for Blend {
    fn default() -> Self {
        Self {
            blocks: 24.0,
            seconds: 1.5,
        }
    }
}
