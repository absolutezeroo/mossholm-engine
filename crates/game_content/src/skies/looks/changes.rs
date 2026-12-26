//! What a biome or a weather changes in the look of a sky ([`LookChange`], [`WeatherLook`]).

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

/// What a biome or a weather changes. What it leaves out stays as it is.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct LookChange {
    pub sky: Option<ColorChange<SkyColors>>,
    pub light: Option<LightChange>,
    pub fog: Option<FogChange>,
    pub clouds: Option<CloudChange>,
    /// How much is still seen of the discs and the stars, 0 to 1.
    pub clear: Option<f32>,
}

/// When a part of a weather comes, as shares of the time the whole takes: where it begins, where it is
/// all there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Comes(pub f32, pub f32);

impl Comes {
    /// How much of it is there once `share` of the time has passed, 0 to 1, slow at both ends.
    #[must_use]
    pub fn at(self, share: f32) -> f32 {
        let whole = (self.1 - self.0).max(f32::EPSILON);
        let there = ((share - self.0) / whole).clamp(0.0, 1.0);
        there * there * (3.0 - 2.0 * there)
    }
}

impl Default for Comes {
    fn default() -> Self {
        Self(0.0, 1.0)
    }
}

/// How something falls from the sky.
#[derive(Clone, PartialEq, Debug)]
pub struct Falling {
    /// Its picture, `pack:name`: [`Self::BLOCKS`] blocks a side, repeated.
    pub texture: String,
    /// In blocks a second.
    pub speed: f32,
    /// How far it goes aside, in blocks for each it falls, the way the clouds go.
    pub slant: f32,
    /// How far it sways to each side, in blocks.
    pub sway: f32,
    /// Whether it is seen to land.
    pub splash: bool,
}

impl Falling {
    /// The blocks a side of its picture.
    pub const BLOCKS: u8 = 4;
}

/// The strikes seen in a weather.
#[derive(Clone, PartialEq, Debug)]
pub struct Strikes {
    /// How many are seen from one place, on average.
    pub per_minute: f32,
    pub color: Rgb,
    /// The light each asks for over the whole sky, a share of full day: the client gives less.
    pub flash: f32,
    /// The sound each makes, `pack:name`.
    pub sound: Option<String>,
}

/// What a weather looks like.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct WeatherLook {
    /// Over the world's look and the biomes'.
    pub change: LookChange,
    /// When the colours of the sky, its light and its fog come.
    pub sky_comes: Comes,
    /// When its clouds come.
    pub clouds_come: Comes,
    /// When what falls comes.
    pub falling_comes: Comes,
    /// What falls where the rules say warm, and where they say cold.
    pub warm: Option<Falling>,
    pub cold: Option<Falling>,
    pub strikes: Option<Strikes>,
}

impl WeatherLook {
    /// What falls: warm, then cold.
    pub fn falling(&self) -> impl Iterator<Item = &Falling> {
        self.warm.iter().chain(&self.cold)
    }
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
