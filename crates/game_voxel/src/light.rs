//! Light (ADR 0042): what a block state emits, and the light of a region of cells
//! (`region.rs`, step L3). Light is derived from blocks, never stored on disk nor sent (only
//! the open sky is, from the server).

mod hood;
mod region;
mod sky;
mod world;

pub use hood::LightHood;
pub use region::{
    Light, LightCell, LightRegion, MAX_REGION_CELLS, SKY, flood_light, reference_light,
};
pub use sky::{blocker_columns, is_sky_blocker};
pub use world::{
    CellSource, ChunkCells, ChunkLight, ChunkLightCells, ChunkSource, LightWorld, light_cell,
};

/// The highest light level of a channel (ADR 0042: four bits, 0 dark to 15).
pub const MAX_LIGHT_LEVEL: u8 = 15;

/// The light a block state emits (ADR 0042): a level from 0 to [`MAX_LIGHT_LEVEL`] per
/// channel, red, green and blue, each spreading on its own. Its fields are private, so an
/// emission past the levels cannot exist.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct Emission {
    red: u8,
    green: u8,
    blue: u8,
}

impl Emission {
    /// No light: what air, an unknown id and a placeholder emit.
    pub const NONE: Self = Self {
        red: 0,
        green: 0,
        blue: 0,
    };

    /// An emission of these channel levels, `None` when one is past [`MAX_LIGHT_LEVEL`].
    #[must_use]
    pub const fn new(red: u8, green: u8, blue: u8) -> Option<Self> {
        if red > MAX_LIGHT_LEVEL || green > MAX_LIGHT_LEVEL || blue > MAX_LIGHT_LEVEL {
            return None;
        }
        Some(Self { red, green, blue })
    }

    /// The emission of a light of `level` and colour `color` (sRGB bytes, white for a plain
    /// light): each channel is `level × channel / 255`, rounded to the nearest level (half up),
    /// so a white light keeps its level on every channel and a channel of 0 emits nothing.
    /// `None` when `level` is past [`MAX_LIGHT_LEVEL`].
    #[must_use]
    pub const fn of_level(level: u8, color: [u8; 3]) -> Option<Self> {
        if level > MAX_LIGHT_LEVEL {
            return None;
        }
        let [red, green, blue] = color;
        Self::new(
            scaled(level, red),
            scaled(level, green),
            scaled(level, blue),
        )
    }

    /// The red channel's level.
    #[must_use]
    pub const fn red(self) -> u8 {
        self.red
    }

    /// The green channel's level.
    #[must_use]
    pub const fn green(self) -> u8 {
        self.green
    }

    /// The blue channel's level.
    #[must_use]
    pub const fn blue(self) -> u8 {
        self.blue
    }

    /// The three levels, red, green, blue.
    #[must_use]
    pub const fn channels(self) -> [u8; 3] {
        [self.red, self.green, self.blue]
    }

    /// Whether every channel is dark.
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.red == 0 && self.green == 0 && self.blue == 0
    }

    /// The brighter of the two in each channel.
    #[must_use]
    pub fn brightest(self, other: Self) -> Self {
        Self {
            red: self.red.max(other.red),
            green: self.green.max(other.green),
            blue: self.blue.max(other.blue),
        }
    }
}

/// What a block state takes from the block light entering its cell (ADR 0042 amendment of
/// 2026-12-23), in levels per channel, red, green and blue, on top of the one level light loses
/// from any cell to the next. At most [`MAX_LIGHT_LEVEL`], which lets nothing in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Dampening(Emission);

impl Dampening {
    /// Nothing taken: air, an unknown id, a placeholder.
    pub const NONE: Self = Self(Emission::NONE);

    /// These levels, `None` when one is past [`MAX_LIGHT_LEVEL`].
    #[must_use]
    pub const fn new(red: u8, green: u8, blue: u8) -> Option<Self> {
        match Emission::new(red, green, blue) {
            Some(levels) => Some(Self(levels)),
            None => None,
        }
    }

    /// The three levels taken, red, green, blue.
    #[must_use]
    pub const fn channels(self) -> [u8; 3] {
        self.0.channels()
    }

    /// The three levels as one value.
    const fn levels(self) -> Emission {
        self.0
    }

    /// Whether it takes nothing.
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.0.is_none()
    }

    /// The more of the two in each channel: what one cell holding both takes.
    #[must_use]
    pub fn most(self, other: Self) -> Self {
        Self(self.0.brightest(other.0))
    }
}

/// `level × byte / 255`, rounded half up: at most 15 × 255 + 127 = 3,952 before the division,
/// no overflow in `u16`, and a quotient of at most `level`.
const fn scaled(level: u8, byte: u8) -> u8 {
    let rounded = (level as u16 * byte as u16 + 127) / 255;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the quotient is at most `level`, itself at most 15"
    )]
    let channel = rounded as u8;
    channel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_past_fifteen_are_refused() {
        assert_eq!(
            Emission::new(15, 15, 15).map(Emission::channels),
            Some([15; 3])
        );
        assert_eq!(Emission::new(16, 0, 0), None);
        assert_eq!(Emission::new(0, 16, 0), None);
        assert_eq!(Emission::new(0, 0, 16), None);
        assert_eq!(Emission::of_level(16, [255; 3]), None);
    }

    #[test]
    fn a_colour_scales_each_channel_of_the_level() {
        // White keeps the level on every channel, black emits nothing.
        for level in 0..=MAX_LIGHT_LEVEL {
            assert_eq!(
                Emission::of_level(level, [255; 3]).map(Emission::channels),
                Some([level; 3])
            );
            assert_eq!(Emission::of_level(level, [0; 3]), Some(Emission::NONE));
        }
        // A warm torch: 14 × 255 / 255, 14 × 170 / 255 = 9.33, 14 × 90 / 255 = 4.94.
        assert_eq!(
            Emission::of_level(14, [255, 170, 90]).map(Emission::channels),
            Some([14, 9, 5])
        );
        // Half up: 15 × 17 / 255 = 1 exactly, 1 × 128 / 255 = 0.502 rounds up, 127 down.
        assert_eq!(
            Emission::of_level(15, [17, 0, 0]).map(Emission::red),
            Some(1)
        );
        assert_eq!(
            Emission::of_level(1, [128, 127, 0]).map(Emission::channels),
            Some([1, 0, 0])
        );
    }

    #[test]
    fn every_level_and_colour_is_within_the_levels() {
        for level in 0..=MAX_LIGHT_LEVEL {
            for byte in 0..=u8::MAX {
                let emission = Emission::of_level(level, [byte, 255 - byte, byte / 2]);
                assert!(emission.is_some_and(|e| e.channels().iter().all(|c| *c <= level)));
            }
        }
    }
}
