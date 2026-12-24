//! Climate: the values a biome is chosen from, each a field of the pack (`fields`), read per
//! block column.

/// Climate of one block column. In the shipped packs every value is a noise, in `[-1, 1]` and
/// rarely beyond about ±0.7, so biome points put their transitions well inside that range.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Climate {
    /// Rough (low) to flat (high) in the shipped packs.
    pub erosion: f32,
    pub temperature: f32,
    pub humidity: f32,
}

impl Climate {
    /// From the axes in the order of the biome points ([`Self::axes`]).
    pub(crate) fn new([temperature, humidity, erosion]: [f32; 3]) -> Self {
        Self {
            erosion,
            temperature,
            humidity,
        }
    }

    /// Temperature, humidity, erosion: the order of the biome points.
    pub(crate) fn axes(&self) -> [f32; 3] {
        [self.temperature, self.humidity, self.erosion]
    }
}
