//! Fields: the land as data (ADR 0015 amendment of 2026-12-23, `docs/specs/worldgen.md` step
//! M1). A pack names 2D functions of the block column, built from a closed set of nodes, and
//! gives some of them to the slots the generator reads: the climate and the terrain's shape.
//!
//! [`FieldGraph`] is their checked, resolved form: names replaced by node indices, equal nodes
//! merged, every node after those it reads. Each node's bounds are known without evaluating it,
//! which is what lets the generator prove whole chunks uniform whatever a pack writes, and what
//! rules out infinities and NaN. The cost is known too: the octaves of the distinct noises.
//!
//! Left out on purpose: caches and interpolation (the generator's own business), nodes that
//! evaluate a field at another place (the cost would multiply; only a noise takes a `warp`),
//! division (no bound near 0), and the functions ADR 0007 forbids.

mod graph;
mod shape;

use std::collections::BTreeMap;

use game_voxel::WORLD_HALF_EXTENT;
use serde::Deserialize;
use serde::de::{Deserializer, Error, MapAccess, Visitor};

use super::SplinePoint;

pub use graph::{AxesBox, FieldGraph, GraphNode, KnownCourses, MOUTH_FAR, Slots};
pub(super) use shape::apply_changes;
pub use shape::{
    OverhangSettings, ShapeChange, ShapeName, ShapeOperation, ShapeRanges, ShapeSettings, ShapeSlot,
};

/// At most this many nodes once names are resolved and equal nodes merged.
pub const MAX_FIELD_NODES: usize = 512;
/// At most this many noise octaves over the distinct noises of the fields the slots read: they
/// are nearly all the cost of a block column.
pub const MAX_FIELD_OCTAVES: u32 = 48;
/// At most this many nodes inside one another, followed through names not resolved yet: what
/// bounds the recursion of the resolution.
pub const MAX_FIELD_DEPTH: usize = 32;
/// No node may reach beyond this, either side of 0: a sum or a product of any of them is then
/// finite.
pub const MAX_FIELD_VALUE: f32 = 1_000_000.0;
/// Block coordinates are clamped to this, either side of 0, before a field reads them: twice
/// the world's half extent, so never inside it.
pub const FIELD_COORDINATE_LIMIT: i32 = 2 * WORLD_HALF_EXTENT;
/// At most this many points in a spline.
pub(super) const MAX_SPLINE_POINTS: usize = 64;
// The messages below spell these out.
const _: () = assert!(
    MAX_FIELD_NODES == 512
        && MAX_FIELD_OCTAVES == 48
        && MAX_FIELD_DEPTH == 32
        && MAX_SPLINE_POINTS == 64
);

/// A 2D function of the block column, as written in a pack.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FieldNode {
    /// The same value everywhere.
    Const(f32),
    /// The field of this name.
    Field(String),
    /// The column's x, in blocks.
    X,
    /// The column's z, in blocks.
    Z,
    /// The distance to a column, in blocks.
    Distance { x: f32, z: f32 },
    /// A fractal noise, from -1 to 1.
    Noise {
        /// Name hashed into the world seed; left out, the field's own name (only a noise that
        /// is the whole of its field may leave it out).
        #[serde(default)]
        salt: Option<String>,
        /// Wavelength of the first octave, in blocks.
        period: f32,
        /// 1 to 16.
        octaves: u32,
        /// How much each octave counts against the one before, 0 to 2.
        #[serde(default = "half")]
        gain: f32,
        /// How much finer each octave is than the one before, 1 to 4.
        #[serde(default = "two")]
        lacunarity: f32,
        /// How each octave is folded.
        #[serde(default)]
        fractal: Fractal,
        /// The noise under the octaves.
        #[serde(default)]
        basis: NoiseBasis,
        /// Blocks added to the column's x and z before the noise is read.
        #[serde(default)]
        warp: Option<Warp>,
    },
    /// All of them added, from the first to the last.
    Sum(Vec<FieldNode>),
    /// All of them multiplied, from the first to the last. Where the first is 0, what only the others
    /// read is not computed: a relief that stands in few places costs nothing elsewhere when what says
    /// where comes first.
    Product(Vec<FieldNode>),
    /// The smallest.
    Min(Vec<FieldNode>),
    /// The largest.
    Max(Vec<FieldNode>),
    /// Without its sign: a noise becomes ridges, sharp where it crosses 0.
    Abs(Box<FieldNode>),
    /// Kept between two values.
    Clamp {
        of: Box<FieldNode>,
        low: f32,
        high: f32,
    },
    /// A monotone cubic curve through points of increasing `x`, flat beyond the ends.
    Spline {
        of: Box<FieldNode>,
        points: Vec<SplinePoint>,
    },
    /// 1 where the climate is this biome's (inside its box, or at its point), falling to 0 at a
    /// climate distance of `fade` from it: what a biome adds to the land, without a seam. The
    /// climate itself may not read it.
    Biome {
        /// The biome's full name.
        name: String,
        /// 0.01 to 4, in climate units.
        fade: f32,
    },
    /// How far inside a province of the `geology` a place is, by its full name: above 0 in it, 0 on its border,
    /// under 0 outside, and everywhere in a world without a `geology`. In the units of the axes that choose it: how much farther the nearest other is.
    Province(String),
    /// What the nearest fluid is like: a course, a hollow that fills up or a pool, as far as
    /// `courses.near`. Nothing that decides where the fluid goes may read it: not the climate, the
    /// shape nor the fields of `courses`.
    Course(CourseValue),
    /// `from` where `by` is 0 or less, `to` where it is 1 or more, in between in proportion.
    Mix {
        from: Box<FieldNode>,
        to: Box<FieldNode>,
        by: Box<FieldNode>,
    },
}

/// What a field may ask of the nearest fluid. Known on a grid of 64 blocks and straight between: for
/// places and valleys; a surface rule has the exact distance to a course (`course`). All but the
/// distance jump half way from one course to another: what reads them comes to nothing before.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CourseValue {
    /// Blocks to its edge, 0 over it, give or take half a square of the grid; `courses.near` where there
    /// is none.
    Distance,
    /// The height it stands at; the sea level where there is none.
    Level,
    /// How wide that course is there, in blocks; 0 for a hollow, a pool, and where there is none.
    Width,
    /// Blocks along that course to where it ends, at most 65,535: what there is for a hollow, a pool, and
    /// where there is none. Beside a course that ends nearer, at most 1,024 more than that one's.
    Mouth,
}

impl CourseValue {
    /// Every one, in the order the generator keeps them.
    pub const ALL: [Self; 4] = [Self::Distance, Self::Level, Self::Width, Self::Mouth];
}

/// How a noise's octaves are folded together.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fractal {
    /// Added as they are: rolling ground.
    #[default]
    Fbm,
    /// Each turned into a crest: branching ridges.
    Ridged,
}

/// The noise each octave samples.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseBasis {
    #[default]
    OpenSimplex2,
    /// Smoother, at a higher cost.
    OpenSimplex2s,
    Perlin,
}

/// How far a noise is read from the column, in blocks along each axis.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warp {
    pub x: Box<FieldNode>,
    pub z: Box<FieldNode>,
}

fn half() -> f32 {
    0.5
}

fn two() -> f32 {
    2.0
}

/// The values a biome is chosen from, each a field.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimateFields {
    /// Compared to the biomes' own `temperature`.
    pub temperature: FieldNode,
    /// Compared to the biomes' own `humidity`.
    pub humidity: FieldNode,
    /// Rough (low) to flat (high) in the shipped pack.
    pub erosion: FieldNode,
}

/// Reads the named fields; one written twice is an error, where a map would keep the last.
pub(super) fn named_fields<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, FieldNode>, D::Error> {
    struct Named;
    impl<'de> Visitor<'de> for Named {
        type Value = BTreeMap<String, FieldNode>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of field names to fields")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut fields = BTreeMap::new();
            while let Some((name, node)) = map.next_entry::<String, FieldNode>()? {
                if fields.contains_key(&name) {
                    return Err(A::Error::custom(format!("field `{name}` is written twice")));
                }
                fields.insert(name, node);
            }
            Ok(fields)
        }
    }
    deserializer.deserialize_map(Named)
}

/// Every noise salt of the fields, the climate and the shape, with where it is; a noise that
/// leaves its salt out takes its field's name, which is a salt like the others.
pub(super) fn salts<'a>(
    fields: &'a BTreeMap<String, FieldNode>,
    climate: &'a ClimateFields,
    shape: &'a ShapeSettings,
) -> Vec<(String, &'a String)> {
    let mut found = Vec::new();
    for (name, node) in fields {
        let at = format!("fields.\"{name}\"");
        if let FieldNode::Noise { salt: None, .. } = node {
            found.push((at.clone(), name));
        }
        written_salts(node, &at, &mut found);
    }
    for (name, node) in [
        ("climate.temperature", &climate.temperature),
        ("climate.humidity", &climate.humidity),
        ("climate.erosion", &climate.erosion),
        ("shape.height.value", &shape.height.value),
        ("shape.amplitude.value", &shape.amplitude.value),
    ] {
        written_salts(node, name, &mut found);
    }
    found.push((
        "shape.overhang.noise.salt".into(),
        &shape.overhang.noise.salt,
    ));
    found
}

/// The salts written inside `node`.
pub(super) fn written_salts<'a>(
    node: &'a FieldNode,
    at: &str,
    found: &mut Vec<(String, &'a String)>,
) {
    match node {
        FieldNode::Const(_)
        | FieldNode::Field(_)
        | FieldNode::X
        | FieldNode::Z
        | FieldNode::Distance { .. }
        | FieldNode::Biome { .. }
        | FieldNode::Province(_)
        | FieldNode::Course(_) => {}
        FieldNode::Noise { salt, warp, .. } => {
            if let Some(salt) = salt {
                found.push((format!("{at}.salt"), salt));
            }
            if let Some(warp) = warp {
                written_salts(&warp.x, &format!("{at}.warp.x"), found);
                written_salts(&warp.z, &format!("{at}.warp.z"), found);
            }
        }
        FieldNode::Sum(of) | FieldNode::Product(of) | FieldNode::Min(of) | FieldNode::Max(of) => {
            for (i, node) in of.iter().enumerate() {
                written_salts(node, &format!("{at}[{i}]"), found);
            }
        }
        FieldNode::Abs(of) => written_salts(of, at, found),
        FieldNode::Clamp { of, .. } | FieldNode::Spline { of, .. } => {
            written_salts(of, &format!("{at}.of"), found);
        }
        FieldNode::Mix { from, to, by } => {
            written_salts(from, &format!("{at}.from"), found);
            written_salts(to, &format!("{at}.to"), found);
            written_salts(by, &format!("{at}.by"), found);
        }
    }
}

#[cfg(test)]
mod tests;
