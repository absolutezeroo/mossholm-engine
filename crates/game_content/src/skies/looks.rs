//! What a sky looks like ([`SkyLook`], ADR 0080): its colours and its light by hour. Data alone, which
//! only a client reads and which a server never judges: changing it changes no content hash.

pub mod changes;
mod load;

#[cfg(test)]
mod tests;

pub use load::load_sky_looks;

use std::collections::BTreeSet;

use self::changes::{Blend, LookChange, WeatherLook};
use super::SkyRules;

/// A colour, in sRGB bytes.
pub type Rgb = [u8; 3];

/// The most keys of a list by hour.
pub const MAX_HOUR_KEYS: usize = 32;

/// A value that follows the hour: from each key to the next, around midnight.
#[derive(Clone, PartialEq, Debug)]
pub struct ByHour<T> {
    /// By hour, each from 0 to under 24 and after the one before it.
    keys: Vec<(f32, T)>,
}

impl<T> Default for ByHour<T> {
    fn default() -> Self {
        Self { keys: Vec::new() }
    }
}

impl<T> ByHour<T> {
    /// The same `value` at every hour.
    #[must_use]
    pub fn constant(value: T) -> Self {
        Self {
            keys: vec![(0.0, value)],
        }
    }

    /// The keys before and after `hour` (0 to under 24) and how far it is from the first to the
    /// second, 0 to 1; `None` without a key. With one key, it is both.
    #[must_use]
    pub fn around(&self, hour: f32) -> Option<(&T, &T, f32)> {
        let next = self.keys.partition_point(|(from, _)| *from <= hour);
        let after = self.keys.get(next).or(self.keys.first())?;
        let before = next
            .checked_sub(1)
            .map_or(self.keys.last(), |place| self.keys.get(place))?;
        let hours = |from: f32, to: f32| (to - from).rem_euclid(24.0);
        let whole = hours(before.0, after.0);
        let share = if whole > 0.0 {
            (hours(before.0, hour) / whole).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some((&before.1, &after.1, share))
    }

    /// Every value, in the keys' order.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.keys.iter().map(|(_, value)| value)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// The colours of the sky itself, which what is far fades to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkyColors {
    /// High up.
    pub zenith: Rgb,
    /// At the horizon, and below.
    pub horizon: Rgb,
    /// At the horizon, on the side the light comes from.
    pub lit: Rgb,
}

/// The light an open sky gives.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OpenLight {
    /// A factor in linear light, 0 to 1: 1 is full day.
    pub level: f32,
    /// The same when the disc with phases shows none of itself.
    pub at_new: f32,
    /// Its colour.
    pub tint: Rgb,
}

/// The fog, as shares of the distance drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FogLook {
    /// Where it starts, 0 to 1; `None`: the client's own.
    pub start: Option<f32>,
    /// Where it hides everything, 0.1 to 1.
    pub end: f32,
}

/// The most discs in a sky.
pub const MAX_DISCS: usize = 8;
/// The most images of a disc.
pub const MAX_PHASES: u16 = 64;
/// The most pixels a side of an image the sky shows.
pub const MAX_IMAGE_SIDE: u32 = 256;
/// Most bytes the pictures of every look hold together once decoded, each counted once.
pub const MAX_PICTURE_BYTES: u64 = 64 * 1024 * 1024;
/// The most stars in a sky; [`Stars::room`] says how many of a size.
pub const MAX_STARS: u16 = 4096;

/// A picture that goes round the sky once a day, rising in the east (+X).
#[derive(Clone, PartialEq, Debug)]
pub struct Disc {
    /// `pack:name`, a file of the pack's [`IMAGES`]: square, or [`Self::phases`] squares side by side.
    pub texture: String,
    pub size_degrees: f32,
    /// The hour at which it is highest, 0 to 24.
    pub noon: f32,
    /// How far its path leans to the south (+Z) from the vertical one.
    pub tilt_degrees: f32,
    /// How many images, one after the other over the cycle of the sky's days: the first is full.
    pub phases: u16,
    /// Whether the horizon is lit on its side.
    pub leads: bool,
}

/// The folder of the images a sky shows, in a pack.
pub const IMAGES: &str = "assets/textures/sky";

/// Points of light behind everything, which turn with the discs.
#[derive(Clone, PartialEq, Debug)]
pub struct Stars {
    pub count: u16,
    pub size_degrees: f32,
    /// Where they are.
    pub seed: u32,
    pub color: Rgb,
    /// How much of them is seen, 0 to 1.
    pub shown: ByHour<f32>,
}

impl Stars {
    /// The cells a side of each of the six faces the sky is cut into, for stars of `size_degrees`:
    /// one star a cell at most, with room around it.
    #[must_use]
    pub fn cells(size_degrees: f32) -> u16 {
        // Within 4 to 32, and a NaN is 0.
        (90.0 / (size_degrees * 3.0)).clamp(4.0, 32.0) as u16
    }

    /// How many stars of `size_degrees` the sky holds.
    #[must_use]
    pub fn room(size_degrees: f32) -> u16 {
        let cells = Self::cells(size_degrees);
        (6 * cells * cells).min(MAX_STARS)
    }
}

/// Clouds: one layer of flat boxes on a grid, which drifts with the world's clock.
#[derive(Clone, PartialEq, Debug)]
pub struct CloudLook {
    /// Where its underside is, in blocks.
    pub height: i16,
    /// In blocks; 0 is a sheet.
    pub thickness: f32,
    /// The side of a cell of the grid, in blocks.
    pub cell: u8,
    /// The share of the cells that hold one, 0 to 1.
    pub cover: f32,
    /// How much it stands out from the sky behind it, 0 to 1.
    pub opacity: f32,
    /// In blocks a second.
    pub speed: f32,
    /// Where it goes: 0 is north (-Z), 90 west (-X).
    pub toward_degrees: f32,
    /// Where the clouds are.
    pub seed: u32,
    /// Its colour from above; empty: white, lit by the sky.
    pub color: ByHour<Rgb>,
    /// How bright it is from below, 0 to 1 of that.
    pub underside: f32,
}

/// What a sky looks like. What it leaves out is `None` or empty: the client's own.
#[derive(Clone, PartialEq, Debug)]
pub struct SkyLook {
    pub colors: ByHour<SkyColors>,
    /// The height, in degrees, where the colour high up is reached.
    pub horizon_degrees: f32,
    pub light: ByHour<OpenLight>,
    /// The level below which nothing but the hour takes the light.
    pub light_least: f32,
    /// The light left where neither the sky nor a block lights.
    pub darkness: Option<f32>,
    pub fog: FogLook,
    /// By name.
    pub discs: Vec<(String, Disc)>,
    pub stars: Option<Stars>,
    pub clouds: Option<CloudLook>,
    /// What the biomes change, by name.
    pub biomes: Vec<(String, LookChange)>,
    pub blend: Blend,
    /// What the weathers look like, by name.
    pub weathers: Vec<(String, WeatherLook)>,
}

impl SkyLook {
    /// The images it shows, `pack:name` each, and how many squares side by side each holds: the
    /// discs', then [those of what falls](Self::falling_images).
    pub fn images(&self) -> impl Iterator<Item = (&str, u16)> {
        let discs = self.discs.iter();
        discs
            .map(|(_, disc)| (disc.texture.as_str(), disc.phases))
            .chain(self.falling_images().into_iter().map(|image| (image, 1)))
    }

    /// The images of what falls, each once, by name.
    #[must_use]
    pub fn falling_images(&self) -> Vec<&str> {
        let weathers = self.weathers.iter();
        let found: BTreeSet<&str> = weathers
            .flat_map(|(_, look)| look.falling())
            .map(|falling| falling.texture.as_str())
            .collect();
        found.into_iter().collect()
    }

    /// What it changes for nothing: the biomes and the weathers that `rules` do not list, which no
    /// client is told of.
    pub fn unlisted<'a>(&'a self, rules: &SkyRules) -> impl Iterator<Item = &'a str> {
        (self.biomes.iter())
            .map(|(name, _)| name.as_str())
            .filter(move |name| rules.biome_number(name) == 0)
            .chain(
                (self.weathers.iter())
                    .map(|(name, _)| name.as_str())
                    .filter(move |name| {
                        let mut listed = rules.weathers.iter();
                        listed.all(|(other, _)| other.as_str() != *name)
                    }),
            )
    }
}

/// What is wrong with an image of `width` by `height` pixels that should hold `squares` squares side
/// by side.
#[must_use]
pub fn image_problem(width: u32, height: u32, squares: u16) -> Option<String> {
    let squares = u32::from(squares);
    let fits = (1..=MAX_IMAGE_SIDE).contains(&height) && height.checked_mul(squares) == Some(width);
    (!fits).then(|| {
        format!(
            "{width} x {height} pixels, expected {squares} square(s) side by side of at most \
             {MAX_IMAGE_SIDE} a side"
        )
    })
}

impl Default for SkyLook {
    fn default() -> Self {
        Self {
            colors: ByHour::default(),
            horizon_degrees: 35.0,
            light: ByHour::default(),
            light_least: 0.1,
            darkness: None,
            fog: FogLook {
                start: None,
                end: 1.0,
            },
            discs: Vec::new(),
            stars: None,
            clouds: None,
            biomes: Vec::new(),
            blend: Blend::default(),
            weathers: Vec::new(),
        }
    }
}
