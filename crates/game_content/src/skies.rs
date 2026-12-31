//! Skies (ADR 0080, ADR 0081): how long a day is and how its hours pass, which biomes vary, which
//! weather may follow which.
//!
//! A sky is two files of the same name. `world/skies/<name>.ron` holds its **rules** ([`SkyRules`]): in
//! the content hash and the registry snapshot, since the server and its clients compute the hour
//! from them. `assets/skies/<name>.ron` holds its **looks**, which only a client reads
//! ([`looks`]).
//!
//! One entry of the rules' file is neither: how much light falls by the hour ([`Daylight`]), by which the
//! server alone goes.
//!
//! A file of either kind that says what it `extends` is no sky of its own: it adds to a sky of its
//! pack, or of one it depends on. What a file writes fills *slots* (`slots`): a biome, a weather, the
//! day. Two packs that fill the same one are refused, unless one depends on the other: then it
//! replaces the whole entry. The order packs are loaded in never decides.

mod draw;
mod load;
pub mod looks;
mod rules;
mod slots;

#[cfg(test)]
mod tests;

pub use draw::secret_draw;
pub use load::{Daylight, LoadedSkies, load_skies};
pub use rules::{
    BiomeSky, NamedPart, PackSkies, PackSkiesError, Precipitation, SkyRules, WeatherRules,
};
pub use slots::SkyPack;

/// The most skies of a set of packs.
pub const MAX_SKIES: usize = 64;
/// The most bytes one sky file may have, checked before it is parsed.
pub const MAX_SKY_FILE_BYTES: usize = 64 * 1024;
/// The most parts a day is cut into.
pub const MAX_SKY_PARTS: usize = 8;
/// The most bytes of the name of a part of the day.
pub const MAX_PART_NAME_BYTES: usize = 32;
/// The most biomes a sky lists: their numbers travel as one byte, 0 being a biome not listed.
pub const MAX_SKY_BIOMES: usize = 255;
/// The most weathers of a sky.
pub const MAX_WEATHERS: usize = 64;
