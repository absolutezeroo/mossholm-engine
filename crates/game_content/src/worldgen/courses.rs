//! Watercourse settings (`docs/specs/worldgen.md` step R1, ADR 0016 amended): what the one pass
//! over the whole world reads to decide where fluid runs down to the sea, how high it stands and
//! how wide it gets (`game_worldgen::Courses`), then how each course shapes the land it crosses
//! (step R3). Its fluid is the sea's; in a world without a sea the beds are dry.

use game_voxel::MAX_FLUID_LEVEL;
use serde::Deserialize;

use super::SplinePoint;
use super::fields::{FieldGraph, MAX_FIELD_OCTAVES, MAX_SPLINE_POINTS};
use crate::ContentError;

/// Widest course, in blocks.
pub const MAX_COURSE_WIDTH: f32 = 64.0;
/// Deepest course, in blocks.
pub const MAX_COURSE_DEPTH: f32 = 16.0;

/// Lengths are in blocks, areas in square kilometres (a million block columns).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseSettings {
    /// Name hashed into the world seed, unique in the file.
    pub salt: String,
    /// Distance between the pass's nodes: a power of two, 32 to 512. Halving it takes four
    /// times as long.
    #[serde(default = "default_grid")]
    pub grid: u32,
    /// The field deciding where fluid goes: it runs around what is high in it.
    pub order: String,
    /// The field giving the height a course runs at, where it need not cut or fill.
    pub level: String,
    /// A field: how much fluid each place gives, 0 to 4, 1 where left out. A dry land feeds
    /// fewer courses.
    #[serde(default)]
    pub supply: Option<String>,
    /// Fluid under the sea level is sea where it covers at least this area, or meets the world's
    /// edge. Courses end only there.
    pub outlet_area: f32,
    /// Blocks of chance added to `order`, 0 to 64: without it courses run straight over smooth
    /// land.
    pub wander: f32,
    /// How deep a course may cut under `level` to leave a hollow, 0 to 64: what is deeper fills
    /// up instead.
    pub max_cut: f32,
    /// The area feeding a course where it begins.
    pub catchment: f32,
    /// Shorter courses, and shorter branches of a course, are left out.
    pub min_length: u32,
    /// Width by the area feeding the course: a curve through these points (`x` the area, `y` the
    /// width, 1 to 64).
    pub width: Vec<SplinePoint>,
    /// Depth in the middle, 1 to 16, by the area feeding the course, as `width`. It comes down to
    /// one block along the edges.
    pub depth: Vec<SplinePoint>,
    /// How many blocks the land stands over the fluid right beside it, 0 to 8. A ramp stands one
    /// block over its lower side: with less than 1 it shows over the bank.
    #[serde(default = "default_bank")]
    pub bank: f32,
    /// How far from its edges a course shapes the land, 4 to 64 blocks: cut where it is higher,
    /// raised where it is lower. Short, and it runs in a trench.
    #[serde(default = "default_blend")]
    pub blend: f32,
    /// The longest a step of one block is drawn out into sloping fluid, 1 to 7 cells, as far as
    /// the fluid's own `drop_off` goes. 1 keeps every step short.
    #[serde(default = "default_ramp")]
    pub ramp: u32,
    /// Where the land drops at least so many blocks over 8, the course falls at once, 2 to 64;
    /// below, a block at a time.
    #[serde(default = "default_fall_from")]
    pub fall_from: u32,
}

fn default_grid() -> u32 {
    64
}

fn default_bank() -> f32 {
    1.0
}

fn default_blend() -> f32 {
    24.0
}

fn default_ramp() -> u32 {
    7
}

fn default_fall_from() -> u32 {
    4
}

/// Pushes every violation; `graph` is the settings' own, `None` when it is refused (its errors
/// are already listed).
pub(super) fn validate(
    courses: &CourseSettings,
    graph: Option<&FieldGraph>,
    errors: &mut Vec<ContentError>,
) {
    let mut refuse = |what: &str, expected: &'static str| {
        errors.push(ContentError::OutOfRange {
            at: format!("courses.{what}"),
            expected,
        });
    };
    if !(courses.grid.is_power_of_two() && (32..=512).contains(&courses.grid)) {
        refuse("grid", "32, 64, 128, 256 or 512");
    }
    // Ranges refuse a number that is none.
    if !(0.0..=1000.0).contains(&courses.outlet_area) {
        refuse("outlet_area", "0 to 1000 square kilometres");
    }
    if !(0.0..=64.0).contains(&courses.wander) {
        refuse("wander", "0 to 64 blocks");
    }
    if !(0.0..=64.0).contains(&courses.max_cut) {
        refuse("max_cut", "0 to 64 blocks");
    }
    if !(0.01..=1000.0).contains(&courses.catchment) {
        refuse("catchment", "0.01 to 1000 square kilometres");
    }
    if courses.min_length > 65_536 {
        refuse("min_length", "at most 65536 blocks");
    }
    if !(0.0..=8.0).contains(&courses.bank) {
        refuse("bank", "0 to 8 blocks");
    }
    if !(4.0..=64.0).contains(&courses.blend) {
        refuse("blend", "4 to 64 blocks");
    }
    if !(1..=u32::from(MAX_FLUID_LEVEL)).contains(&courses.ramp) {
        refuse("ramp", "1 to 7 cells");
    }
    if !(2..=64).contains(&courses.fall_from) {
        refuse("fall_from", "2 to 64 blocks");
    }
    by_area(
        &courses.width,
        MAX_COURSE_WIDTH,
        "width",
        "areas from 0 and widths from 1 to 64 blocks",
        errors,
    );
    by_area(
        &courses.depth,
        MAX_COURSE_DEPTH,
        "depth",
        "areas from 0 and depths from 1 to 16 blocks",
        errors,
    );
    let Some(graph) = graph else {
        return;
    };
    let mut read = Vec::new();
    for (what, field) in [
        ("order", Some(&courses.order)),
        ("level", Some(&courses.level)),
        ("supply", courses.supply.as_ref()),
    ] {
        let Some(field) = field else {
            continue;
        };
        match graph.field(field) {
            Some(node) => read.push(node),
            None => errors.push(ContentError::UnknownName {
                at: format!("courses.{what}"),
                kind: "field",
                name: field.clone(),
            }),
        }
    }
    if graph.octaves_behind(&read) > MAX_FIELD_OCTAVES {
        errors.push(ContentError::OutOfRange {
            at: "courses".into(),
            expected: "at most 48 noise octaves behind its fields",
        });
    }
}

/// A curve of sizes, 1 to `largest`, by the area feeding a course.
fn by_area(
    points: &[SplinePoint],
    largest: f32,
    what: &str,
    expected: &'static str,
    errors: &mut Vec<ContentError>,
) {
    let at = || format!("courses.{what}");
    if points.is_empty() || points.len() > MAX_SPLINE_POINTS {
        errors.push(ContentError::OutOfRange {
            at: at(),
            expected: "1 to 64 points",
        });
    }
    if !points
        .iter()
        .all(|p| (0.0..=1_000_000.0).contains(&p.x) && (1.0..=largest).contains(&p.y))
    {
        errors.push(ContentError::OutOfRange { at: at(), expected });
    }
    if let Some(i) = points.windows(2).position(|w| w[0].x >= w[1].x) {
        errors.push(ContentError::SplineNotIncreasing {
            at: at(),
            index: i + 1,
        });
    }
}

#[cfg(test)]
mod tests;
