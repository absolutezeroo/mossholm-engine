//! Cave entrances (`docs/specs/caves.md`): the optional `entrances` of the `caves`
//! section. Caves are sealed from above; an entrance is a winding descent from a surface
//! column down into the caves, sited sparsely on a grid and kept only where it ends in cave
//! air (the generator checks that). It stays inside one chunk column, so no chunk ever needs
//! its neighbours' entrances, and it lowers the top of the columns whose top block it carves
//! (the "breached" columns: no feature and no spawn there).

use serde::Deserialize;

use super::CaveLength;
use crate::ContentError;

/// The grid cells an entrance site may use, in blocks: whole chunk columns.
pub const ENTRANCE_CELLS: [i32; 4] = [32, 64, 128, 256];
/// The widest radius of a descent, in blocks (its mouth or its throat).
pub const MAX_ENTRANCE_RADIUS: i32 = 4;
/// The most blocks a descent aims below the top of the cave band at its mouth.
pub const MAX_ENTRANCE_DEPTH: i32 = 32;
/// The most blocks a descent looks for cave air below its aim.
pub const MAX_ENTRANCE_SEARCH: i32 = 64;
// The validation messages spell these bounds out (`&'static str`).
const _: () =
    assert!(MAX_ENTRANCE_RADIUS == 4 && MAX_ENTRANCE_DEPTH == 32 && MAX_ENTRANCE_SEARCH == 64);

/// `entrances: Some((cell: 64, chance: 0.5, mouth: .., throat: .., slope: 0.8, depth: ..,
/// search: 48, above_sea: 4, max_slope: 3, salt: ".."))`.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveEntrances {
    /// At most one entrance per square of this side (32, 64, 128 or 256 blocks), in one of its
    /// chunk columns chosen by a hash.
    pub cell: i32,
    /// The chance a cell's site is tried, 0 to 1.
    pub chance: f32,
    /// The descent's radius at the surface, 1 to 4 blocks.
    pub mouth: CaveLength,
    /// The descent's radius at its bottom, 1 to 4 blocks.
    pub throat: CaveLength,
    /// Blocks down per block across along each leg of the descent: 0.25 to 2 (1 is a 45°
    /// slope).
    pub slope: f32,
    /// A leg shorter than this across turns to the other side of the chunk column, 0 to 16
    /// blocks: 0 leaves the descent some steep turns on the spot.
    #[serde(default = "default_min_run")]
    pub min_run: i32,
    /// How far below the cave band's top at the mouth the descent aims: 0 to 32 blocks.
    pub depth: CaveLength,
    /// How far below its aim the descent looks for cave air, 1 to 64 blocks: it goes on down
    /// to the first it finds, else the site is dropped.
    pub search: i32,
    /// The mouth's column top at least this many blocks above `sea_level` (-256 to 256).
    pub above_sea: i32,
    /// The most a mouth's column top differs from each of its four neighbours': 0 to 16.
    pub max_slope: i32,
    /// Name hashed into the seed: unique among every salt of the file.
    pub salt: String,
}

fn default_min_run() -> i32 {
    6
}

/// Pushes every violation of the entrances' rules onto `errors`.
pub(super) fn validate(entrances: &CaveEntrances, errors: &mut Vec<ContentError>) {
    let at = |what: &str| format!("caves.entrances.{what}");
    let mut push = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if !ENTRANCE_CELLS.contains(&entrances.cell) {
        push(at("cell"), "32, 64, 128 or 256");
    }
    if !(entrances.chance.is_finite() && (0.0..=1.0).contains(&entrances.chance)) {
        push(at("chance"), "a number from 0 to 1");
    }
    let span = |s: CaveLength, low: i32, high: i32| low <= s.min && s.min <= s.max && s.max <= high;
    if !span(entrances.mouth, 1, MAX_ENTRANCE_RADIUS) {
        push(at("mouth"), "1 <= min <= max <= 4 blocks");
    }
    if !span(entrances.throat, 1, MAX_ENTRANCE_RADIUS) {
        push(at("throat"), "1 <= min <= max <= 4 blocks");
    }
    if !(entrances.slope.is_finite() && (0.25..=2.0).contains(&entrances.slope)) {
        push(at("slope"), "a number from 0.25 to 2");
    }
    if !(0..=16).contains(&entrances.min_run) {
        push(at("min_run"), "0 to 16 blocks");
    }
    if !span(entrances.depth, 0, MAX_ENTRANCE_DEPTH) {
        push(at("depth"), "0 <= min <= max <= 32 blocks");
    }
    if !(1..=MAX_ENTRANCE_SEARCH).contains(&entrances.search) {
        push(at("search"), "1 to 64 blocks");
    }
    if !(-256..=256).contains(&entrances.above_sea) {
        push(at("above_sea"), "-256 to 256");
    }
    if !(0..=16).contains(&entrances.max_slope) {
        push(at("max_slope"), "0 to 16");
    }
}

#[cfg(test)]
mod tests;
