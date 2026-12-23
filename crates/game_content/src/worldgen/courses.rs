//! Watercourse settings (`docs/specs/worldgen.md` step R1, ADR 0016 amended): what the one pass
//! over the whole world reads to decide where fluid runs down to the sea, how high it stands and
//! how wide it gets. The pass itself is `game_worldgen::Courses`.

use serde::Deserialize;

use super::SplinePoint;
use super::fields::{FieldGraph, MAX_FIELD_OCTAVES, MAX_SPLINE_POINTS};
use crate::ContentError;

/// Widest course, in blocks.
pub const MAX_COURSE_WIDTH: f32 = 64.0;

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
}

fn default_grid() -> u32 {
    64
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
    let widths = &courses.width;
    if widths.is_empty() || widths.len() > MAX_SPLINE_POINTS {
        refuse("width", "1 to 64 points");
    }
    if !widths
        .iter()
        .all(|p| (0.0..=1_000_000.0).contains(&p.x) && (1.0..=MAX_COURSE_WIDTH).contains(&p.y))
    {
        refuse("width", "areas from 0 and widths from 1 to 64 blocks");
    }
    if let Some(i) = widths.windows(2).position(|w| w[0].x >= w[1].x) {
        errors.push(ContentError::SplineNotIncreasing {
            at: "courses.width".into(),
            index: i + 1,
        });
    }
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

#[cfg(test)]
mod tests;
