//! Climate: four 2D noise fields sampled per block column (report "Network server and
//! procedural generation", Minecraft 1.18 reduced). Continentalness and erosion shape the
//! terrain through splines; temperature, humidity and erosion pick the biome.

use game_content::{ClimateInput, Noises};

use crate::noise::Noise2d;

/// Climate of one block column. Every value is in `[-1, 1]`; fBm noise rarely goes beyond
/// about ±0.7, so spline and biome points put their transitions well inside that range.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Climate {
    /// Sea (low) to inland (high): drives the base height.
    pub continentalness: f32,
    /// Rough (low) to flat (high): drives the height of the detail relief.
    pub erosion: f32,
    pub temperature: f32,
    pub humidity: f32,
}

impl Climate {
    /// One value, by name (a spline's input).
    pub fn get(&self, input: ClimateInput) -> f32 {
        match input {
            ClimateInput::Continentalness => self.continentalness,
            ClimateInput::Erosion => self.erosion,
            ClimateInput::Temperature => self.temperature,
            ClimateInput::Humidity => self.humidity,
        }
    }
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
    pub(crate) fn new(seed: u64, noises: &Noises) -> Self {
        Self {
            continentalness: Noise2d::new(seed, &noises.continentalness),
            erosion: Noise2d::new(seed, &noises.erosion),
            temperature: Noise2d::new(seed, &noises.temperature),
            humidity: Noise2d::new(seed, &noises.humidity),
        }
    }

    /// The values a biome is chosen from alone (`biome::nearest_to`'s order: temperature,
    /// humidity, erosion), bit for bit those of [`Self::sample`].
    pub(crate) fn sample_biome_inputs(&self, x: i32, z: i32) -> [f32; 3] {
        [
            self.temperature.sample(x, z),
            self.humidity.sample(x, z),
            self.erosion.sample(x, z),
        ]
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
