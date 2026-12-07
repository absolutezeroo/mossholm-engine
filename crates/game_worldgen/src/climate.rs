//! Climate: four 2D noise fields sampled per block column (report "Serveur réseau et
//! génération procédurale", Minecraft 1.18 reduced). Continentalness and erosion shape the
//! terrain through splines; temperature, humidity and erosion pick the biome.

use crate::hash;
use crate::noise::Noise2d;

/// Climate of one block column. Every value is in `[-1, 1]`; fBm noise rarely goes beyond
/// about ±0.7, so spline and biome points put their transitions well inside that range.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Climate {
    /// Ocean (low) to inland (high): drives the base height.
    pub continentalness: f32,
    /// Rough (low) to flat (high): drives the height of the detail relief.
    pub erosion: f32,
    pub temperature: f32,
    pub humidity: f32,
}

/// One salted noise per climate value. Low frequencies: climate changes over hundreds of
/// blocks, so biomes and continents are large.
pub(crate) struct ClimateNoise {
    continentalness: Noise2d,
    erosion: Noise2d,
    temperature: Noise2d,
    humidity: Noise2d,
}

impl ClimateNoise {
    pub(crate) fn new(seed: u64) -> Self {
        let noise = |salt: u64, frequency: f32, octaves: i32| {
            Noise2d::fbm(hash::splitmix64(seed ^ salt), frequency, octaves)
        };
        Self {
            continentalness: noise(hash::salt("core:continentalness"), 1.0 / 1024.0, 3),
            erosion: noise(hash::salt("core:erosion"), 1.0 / 512.0, 3),
            temperature: noise(hash::salt("core:temperature"), 1.0 / 1024.0, 2),
            humidity: noise(hash::salt("core:humidity"), 1.0 / 1024.0, 2),
        }
    }

    pub(crate) fn sample(&self, x: i32, z: i32) -> Climate {
        Climate {
            continentalness: self.continentalness.sample(x, z),
            erosion: self.erosion.sample(x, z),
            temperature: self.temperature.sample(x, z),
            humidity: self.humidity.sample(x, z),
        }
    }
}
