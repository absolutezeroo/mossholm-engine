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

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{WORLD_HALF_EXTENT, is_valid_name};
use serde::Deserialize;
use serde::de::{Deserializer, Error, MapAccess, Visitor};

use super::{BiomeSettings, NoiseSettings, SplinePoint, check_noise};
use crate::ContentError;

/// At most this many nodes once names are resolved and equal nodes merged.
pub const MAX_FIELD_NODES: usize = 128;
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
    MAX_FIELD_NODES == 128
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
        #[serde(default = "half")]
        gain: f32,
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
    /// All of them multiplied, from the first to the last.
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
        name: String,
        /// 0.01 to 4, in climate units.
        fade: f32,
    },
    /// `from` where `by` is 0 or less, `to` where it is 1 or more, in between in proportion.
    Mix {
        from: Box<FieldNode>,
        to: Box<FieldNode>,
        by: Box<FieldNode>,
    },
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
    pub temperature: FieldNode,
    pub humidity: FieldNode,
    /// Rough (low) to flat (high) in the shipped pack.
    pub erosion: FieldNode,
}

/// The terrain's shape: a block at height `y` is solid where
/// `height - y + 0.5 + amplitude × overhang > 0`, `overhang` from -1 to 1.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeSettings {
    /// The surface, in blocks.
    pub height: ShapeSlot,
    /// How far the overhangs move the surface, in blocks; its range starts at 0 or more.
    pub amplitude: ShapeSlot,
    pub overhang: OverhangSettings,
}

/// A field and the values the generator keeps it between, whatever the packs add to it.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeSlot {
    pub value: FieldNode,
    /// Lowest and highest.
    pub range: (f32, f32),
}

/// One change a pack makes to the terrain's shape (a fragment's `shape`), by a field of its own
/// or of a pack it knows. Every pack's changes to a slot are applied together: all `scale` first,
/// then `add`, `raise` and `lower`, each kind in the fields' name order, so the packs' load order
/// never changes a world.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeChange {
    pub slot: ShapeName,
    pub how: ShapeOperation,
    /// The field it is changed by.
    pub by: String,
    /// The field saying where: nowhere at 0 or less, wholly at 1 or more, everywhere when left
    /// out. In between, a `raise` climbs from the slot's lowest value to `by` (a `lower` comes
    /// down from its highest), so it shows only once past the ground: a slope, never a step.
    #[serde(default)]
    pub mask: Option<String>,
}

/// A slot of the shape a pack may change.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeName {
    Height,
    Amplitude,
}

/// What a change does to its slot.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeOperation {
    /// Multiplied.
    Scale,
    /// Added, in blocks.
    Add,
    /// At least this.
    Raise,
    /// At most this.
    Lower,
}

/// Wider ranges a pack asks for the shape's slots: each end only ever moves outwards.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeRanges {
    #[serde(default)]
    pub height: Option<(f32, f32)>,
    #[serde(default)]
    pub amplitude: Option<(f32, f32)>,
}

impl ShapeRanges {
    /// `shape` with its ranges widened to hold these. A number that is not finite is kept, for
    /// [`FieldGraph::new`] to refuse.
    pub(super) fn widen(&self, shape: &mut ShapeSettings) {
        for (slot, asked) in [
            (&mut shape.height, self.height),
            (&mut shape.amplitude, self.amplitude),
        ] {
            if let Some((low, high)) = asked {
                let range = &mut slot.range;
                range.0 = if range.0 <= low { range.0 } else { low };
                range.1 = if range.1 >= high { range.1 } else { high };
            }
        }
    }
}

/// `shape` with every change applied ([`ShapeChange`]'s order); without any, unchanged.
pub(super) fn apply_changes(shape: &mut ShapeSettings, mut changes: Vec<ShapeChange>) {
    changes.sort();
    for name in [ShapeName::Height, ShapeName::Amplitude] {
        let slot = match name {
            ShapeName::Height => &mut shape.height,
            ShapeName::Amplitude => &mut shape.amplitude,
        };
        let (low, high) = slot.range;
        // Each kind with the value that changes nothing: what a mask at 0 gives.
        for (how, neutral) in [
            (ShapeOperation::Scale, 1.0),
            (ShapeOperation::Add, 0.0),
            (ShapeOperation::Raise, low),
            (ShapeOperation::Lower, high),
        ] {
            let mut values: Vec<FieldNode> = changes
                .iter()
                .filter(|change| change.slot == name && change.how == how)
                .map(|change| {
                    let by = FieldNode::Field(change.by.clone());
                    match &change.mask {
                        None => by,
                        Some(mask) => FieldNode::Mix {
                            from: Box::new(FieldNode::Const(neutral)),
                            to: Box::new(by),
                            by: Box::new(FieldNode::Field(mask.clone())),
                        },
                    }
                })
                .collect();
            if values.is_empty() {
                continue;
            }
            values.insert(0, slot.value.clone());
            slot.value = match how {
                ShapeOperation::Scale => FieldNode::Product(values),
                ShapeOperation::Add => FieldNode::Sum(values),
                ShapeOperation::Raise => FieldNode::Max(values),
                ShapeOperation::Lower => FieldNode::Min(values),
            };
        }
    }
}

/// The one 3D noise of the terrain: overhangs and small cliffs.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverhangSettings {
    pub noise: NoiseSettings,
    /// y is multiplied by this before the noise is read (0.5 stretches it vertically), 0.25 to 4;
    /// a power of two keeps the product exact.
    pub y_scale: f32,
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

/// A resolved node: it reads nodes of smaller index only.
#[derive(Clone, PartialEq, Debug)]
pub enum GraphNode {
    Const(f32),
    X,
    Z,
    Distance {
        x: f32,
        z: f32,
    },
    Noise {
        noise: NoiseSettings,
        fractal: Fractal,
        basis: NoiseBasis,
        warp: Option<(usize, usize)>,
    },
    Sum(Vec<usize>),
    Product(Vec<usize>),
    Min(Vec<usize>),
    Max(Vec<usize>),
    Abs(usize),
    Clamp {
        of: usize,
        low: f32,
        high: f32,
    },
    Spline {
        of: usize,
        points: Vec<SplinePoint>,
    },
    Mix {
        from: usize,
        to: usize,
        by: usize,
    },
    /// 1 inside a box of the climate, falling to 0 at a distance of `fade` from it.
    Near {
        /// Temperature, humidity, erosion.
        axes: [usize; 3],
        at: [f32; 3],
        /// The box's half widths.
        spread: [f32; 3],
        fade: f32,
    },
}

impl GraphNode {
    /// The nodes this one reads.
    pub fn inputs(&self) -> Vec<usize> {
        match self {
            Self::Const(_) | Self::X | Self::Z | Self::Distance { .. } => Vec::new(),
            Self::Noise { warp, .. } => warp.iter().flat_map(|&(x, z)| [x, z]).collect(),
            Self::Sum(of) | Self::Product(of) | Self::Min(of) | Self::Max(of) => of.clone(),
            Self::Abs(of) | Self::Clamp { of, .. } | Self::Spline { of, .. } => vec![*of],
            Self::Mix { from, to, by } => vec![*from, *to, *by],
            Self::Near { axes, .. } => axes.to_vec(),
        }
    }
}

/// The nodes the generator's slots read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slots {
    pub temperature: usize,
    pub humidity: usize,
    pub erosion: usize,
    /// Already kept within its range.
    pub height: usize,
    /// Already kept within its range.
    pub amplitude: usize,
}

/// The fields of a pack, checked and resolved. See the module doc.
#[derive(Clone, PartialEq, Debug)]
pub struct FieldGraph {
    nodes: Vec<GraphNode>,
    /// Of each node, whatever the column.
    bounds: Vec<(f32, f32)>,
    names: BTreeMap<String, usize>,
    slots: Slots,
}

impl FieldGraph {
    /// Resolves `fields` and the slots, or every rule they break. `biomes` are those a field may
    /// name.
    pub fn new(
        fields: &BTreeMap<String, FieldNode>,
        climate: &ClimateFields,
        shape: &ShapeSettings,
        biomes: &[BiomeSettings],
    ) -> Result<Self, Vec<ContentError>> {
        let mut builder = Builder {
            fields,
            biomes,
            climate: None,
            nodes: Vec::new(),
            bounds: Vec::new(),
            names: BTreeMap::new(),
            open: Vec::new(),
            broken: BTreeSet::new(),
            errors: Vec::new(),
        };
        // First: a biome is chosen from the climate, so nothing behind it may read a biome.
        let temperature = builder.node(&climate.temperature, "climate.temperature", None, 0);
        let humidity = builder.node(&climate.humidity, "climate.humidity", None, 0);
        let erosion = builder.node(&climate.erosion, "climate.erosion", None, 0);
        // An axis refused above has its error: what reads it adds none.
        builder.climate = Some([temperature, humidity, erosion]);
        for name in fields.keys() {
            if is_valid_name(name) {
                builder.named(name, &format!("fields.\"{name}\""), 0);
            } else {
                builder.errors.push(ContentError::InvalidId {
                    at: "fields".into(),
                    name: name.clone(),
                });
            }
        }
        let height = builder.slot("height", &shape.height, (-512.0, 512.0), "from -512 to 512");
        let amplitude = builder.slot("amplitude", &shape.amplitude, (0.0, 128.0), "from 0 to 128");
        let (true, Some(temperature), Some(humidity), Some(erosion), Some(height), Some(amplitude)) = (
            builder.errors.is_empty(),
            temperature,
            humidity,
            erosion,
            height,
            amplitude,
        ) else {
            return Err(builder.errors);
        };
        let graph = Self {
            nodes: builder.nodes,
            bounds: builder.bounds,
            names: builder.names,
            slots: Slots {
                temperature,
                humidity,
                erosion,
                height,
                amplitude,
            },
        };
        if graph.octaves() > MAX_FIELD_OCTAVES {
            return Err(vec![ContentError::OutOfRange {
                at: "fields".into(),
                expected: "at most 48 noise octaves in all behind the climate and the shape",
            }]);
        }
        Ok(graph)
    }

    /// Every node, each after those it reads.
    pub fn nodes(&self) -> &[GraphNode] {
        &self.nodes
    }

    pub fn slots(&self) -> Slots {
        self.slots
    }

    /// The node of the field `name`.
    pub fn field(&self, name: &str) -> Option<usize> {
        self.names.get(name).copied()
    }

    /// The values node `i` stays between, both included, in every column.
    pub fn bounds(&self, i: usize) -> Option<(f32, f32)> {
        self.bounds.get(i).copied()
    }

    /// The nodes `outputs` need, themselves included, in increasing order: each still comes
    /// after those it reads.
    pub fn needed(&self, outputs: &[usize]) -> Vec<usize> {
        let mut needed = BTreeSet::new();
        let mut waiting = outputs.to_vec();
        while let Some(i) = waiting.pop() {
            if let Some(node) = self.nodes.get(i)
                && needed.insert(i)
            {
                waiting.extend(node.inputs());
            }
        }
        needed.into_iter().collect()
    }

    /// The noise octaves a block column costs: those of the distinct noises behind the slots.
    pub fn octaves(&self) -> u32 {
        let s = self.slots;
        self.octaves_behind(&[s.temperature, s.humidity, s.erosion, s.height, s.amplitude])
    }

    /// The noise octaves the nodes `outputs` cost, each distinct noise once.
    pub fn octaves_behind(&self, outputs: &[usize]) -> u32 {
        self.needed(outputs)
            .into_iter()
            .filter_map(|i| self.nodes.get(i))
            .map(|node| match node {
                GraphNode::Noise { noise, .. } => noise.octaves,
                _ => 0,
            })
            .sum()
    }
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
        | FieldNode::Biome { .. } => {}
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

struct Builder<'a> {
    fields: &'a BTreeMap<String, FieldNode>,
    biomes: &'a [BiomeSettings],
    /// `None` while the climate itself is resolved, then its axes (`None` for a refused one).
    climate: Option<[Option<usize>; 3]>,
    nodes: Vec<GraphNode>,
    bounds: Vec<(f32, f32)>,
    names: BTreeMap<String, usize>,
    /// The named fields being resolved, outermost first: one met again is a cycle.
    open: Vec<&'a str>,
    /// Fields already refused: their users add no error of their own.
    broken: BTreeSet<&'a str>,
    errors: Vec<ContentError>,
}

impl<'a> Builder<'a> {
    fn refuse(&mut self, at: String, expected: &'static str) {
        self.errors.push(ContentError::OutOfRange { at, expected });
    }

    /// A slot's field, kept within its range, which must lie within `limits`.
    fn slot(
        &mut self,
        name: &str,
        slot: &'a ShapeSlot,
        limits: (f32, f32),
        expected: &'static str,
    ) -> Option<usize> {
        let at = format!("shape.{name}");
        let of = self.node(&slot.value, &format!("{at}.value"), None, 0);
        let (low, high) = slot.range;
        // Written so that a bound that is not a number is refused.
        if !(limits.0 <= low && low <= high && high <= limits.1) {
            self.refuse(format!("{at}.range"), expected);
            return None;
        }
        let of = of?;
        self.push(GraphNode::Clamp { of, low, high }, &at)
    }

    /// The node of the field `name`, resolved once.
    fn named(&mut self, name: &str, at: &str, depth: usize) -> Option<usize> {
        if let Some(&node) = self.names.get(name) {
            return Some(node);
        }
        let Some((name, node)) = self.fields.get_key_value(name) else {
            self.errors.push(ContentError::UnknownName {
                at: at.to_owned(),
                kind: "field",
                name: name.to_owned(),
            });
            return None;
        };
        if self.broken.contains(name.as_str()) {
            return None;
        }
        if let Some(start) = self.open.iter().position(|open| open == name) {
            let cycle = self.open.iter().skip(start).map(|&n| n.to_owned());
            self.errors
                .push(ContentError::FieldCycle(cycle.collect::<Vec<_>>()));
            return None;
        }
        self.open.push(name);
        let resolved = self.node(node, &format!("fields.\"{name}\""), Some(name), depth);
        self.open.pop();
        match resolved {
            Some(node) => {
                self.names.insert(name.clone(), node);
            }
            None => {
                self.broken.insert(name);
            }
        }
        resolved
    }

    /// The node `written` at `at`; `whole` names the field it is the whole of.
    fn node(
        &mut self,
        written: &'a FieldNode,
        at: &str,
        whole: Option<&str>,
        depth: usize,
    ) -> Option<usize> {
        if depth >= MAX_FIELD_DEPTH {
            self.refuse(at.to_owned(), "at most 32 nodes inside one another");
            return None;
        }
        let inner = depth + 1;
        let node = match written {
            FieldNode::Const(value) => {
                if !value.is_finite() {
                    self.refuse(at.to_owned(), "a finite number");
                    return None;
                }
                GraphNode::Const(*value)
            }
            FieldNode::Field(name) => return self.named(name, at, inner),
            FieldNode::X => GraphNode::X,
            FieldNode::Z => GraphNode::Z,
            FieldNode::Distance { x, z } => {
                let limit = FIELD_COORDINATE_LIMIT as f32;
                if !(x.abs() <= limit && z.abs() <= limit) {
                    self.refuse(at.to_owned(), "a column inside the world");
                    return None;
                }
                GraphNode::Distance { x: *x, z: *z }
            }
            FieldNode::Noise {
                salt,
                period,
                octaves,
                gain,
                lacunarity,
                fractal,
                basis,
                warp,
            } => {
                let salt = salt.as_deref().or(whole);
                if salt.is_none() {
                    self.refuse(
                        format!("{at}.salt"),
                        "a salt: only a noise that is a whole field may leave it out",
                    );
                }
                let noise = NoiseSettings {
                    salt: salt.unwrap_or_default().to_owned(),
                    period: *period,
                    octaves: *octaves,
                    gain: *gain,
                    lacunarity: *lacunarity,
                };
                let before = self.errors.len();
                check_noise(&mut self.errors, |what| format!("{at}.{what}"), &noise);
                let warp = match warp {
                    None => None,
                    Some(warp) => {
                        let x = self.node(&warp.x, &format!("{at}.warp.x"), None, inner);
                        let z = self.node(&warp.z, &format!("{at}.warp.z"), None, inner);
                        Some((x?, z?))
                    }
                };
                if salt.is_none() || self.errors.len() > before {
                    return None;
                }
                GraphNode::Noise {
                    noise,
                    fractal: *fractal,
                    basis: *basis,
                    warp,
                }
            }
            FieldNode::Sum(of) => GraphNode::Sum(self.list(of, at, inner)?),
            FieldNode::Product(of) => GraphNode::Product(self.list(of, at, inner)?),
            FieldNode::Min(of) => GraphNode::Min(self.list(of, at, inner)?),
            FieldNode::Max(of) => GraphNode::Max(self.list(of, at, inner)?),
            FieldNode::Abs(of) => GraphNode::Abs(self.node(of, at, None, inner)?),
            FieldNode::Clamp { of, low, high } => {
                let of = self.node(of, &format!("{at}.of"), None, inner);
                if !(low.is_finite() && high.is_finite() && low <= high) {
                    self.refuse(at.to_owned(), "finite numbers, `low` at most `high`");
                    return None;
                }
                GraphNode::Clamp {
                    of: of?,
                    low: *low,
                    high: *high,
                }
            }
            FieldNode::Spline { of, points } => {
                let of = self.node(of, &format!("{at}.of"), None, inner);
                if !self.points_hold(points, &format!("{at}.points")) {
                    return None;
                }
                GraphNode::Spline {
                    of: of?,
                    points: points.clone(),
                }
            }
            FieldNode::Biome { name, fade } => {
                // Written so that a fade that is not a number is refused.
                if !(0.01..=4.0).contains(fade) {
                    self.refuse(format!("{at}.fade"), "a number from 0.01 to 4");
                    return None;
                }
                let Some(biome) = self.biomes.iter().find(|biome| biome.name == *name) else {
                    self.errors.push(ContentError::UnknownName {
                        at: at.to_owned(),
                        kind: "biome",
                        name: name.clone(),
                    });
                    return None;
                };
                let Some([temperature, humidity, erosion]) = self.climate else {
                    self.refuse(
                        at.to_owned(),
                        "no biome behind the climate, which biomes are chosen from",
                    );
                    return None;
                };
                let climate = biome.climate;
                let spread = climate.spread.unwrap_or_default();
                GraphNode::Near {
                    axes: [temperature?, humidity?, erosion?],
                    at: [climate.temperature, climate.humidity, climate.erosion],
                    spread: [spread.temperature, spread.humidity, spread.erosion],
                    fade: *fade,
                }
            }
            FieldNode::Mix { from, to, by } => {
                let from = self.node(from, &format!("{at}.from"), None, inner);
                let to = self.node(to, &format!("{at}.to"), None, inner);
                let by = self.node(by, &format!("{at}.by"), None, inner);
                GraphNode::Mix {
                    from: from?,
                    to: to?,
                    by: by?,
                }
            }
        };
        self.push(node, at)
    }

    /// Every node of a list, all of them checked before the first refusal returns.
    fn list(&mut self, of: &'a [FieldNode], at: &str, depth: usize) -> Option<Vec<usize>> {
        if of.is_empty() {
            self.errors.push(ContentError::EmptyTable(at.to_owned()));
            return None;
        }
        let nodes: Vec<Option<usize>> = of
            .iter()
            .enumerate()
            .map(|(i, node)| self.node(node, &format!("{at}[{i}]"), None, depth))
            .collect();
        nodes.into_iter().collect()
    }

    fn points_hold(&mut self, points: &[SplinePoint], at: &str) -> bool {
        let before = self.errors.len();
        if points.is_empty() {
            self.errors.push(ContentError::EmptyTable(at.to_owned()));
        }
        if points.len() > MAX_SPLINE_POINTS {
            self.refuse(at.to_owned(), "at most 64 points");
        }
        let limit = |v: f32| v.abs() <= MAX_FIELD_VALUE;
        if !points.iter().all(|p| limit(p.x) && limit(p.y)) {
            self.refuse(at.to_owned(), "numbers from -1,000,000 to 1,000,000");
        }
        if let Some(i) = points.windows(2).position(|w| w[0].x >= w[1].x) {
            self.errors.push(ContentError::SplineNotIncreasing {
                at: at.to_owned(),
                index: i + 1,
            });
        }
        self.errors.len() == before
    }

    /// Adds `node`, or finds the equal one already there.
    fn push(&mut self, node: GraphNode, at: &str) -> Option<usize> {
        if let Some(i) = self.nodes.iter().position(|known| *known == node) {
            return Some(i);
        }
        let (low, high) = node_bounds(&node, &self.bounds);
        if !(low.abs() <= MAX_FIELD_VALUE && high.abs() <= MAX_FIELD_VALUE) {
            self.refuse(
                at.to_owned(),
                "values that stay between -1,000,000 and 1,000,000",
            );
            return None;
        }
        if self.nodes.len() == MAX_FIELD_NODES {
            self.refuse("fields".into(), "at most 128 nodes in all");
            return None;
        }
        self.nodes.push(node);
        self.bounds.push((low, high));
        Some(self.nodes.len() - 1)
    }
}

/// The bounds of `node` from those of the nodes before it. The operations are the evaluation's,
/// in the same order: rounding is monotone, so a bound computed as the value is holds for it.
fn node_bounds(node: &GraphNode, known: &[(f32, f32)]) -> (f32, f32) {
    let of = |i: &usize| known.get(*i).copied().unwrap_or((f32::NAN, f32::NAN));
    let fold = |list: &[usize], join: fn((f32, f32), (f32, f32)) -> (f32, f32)| {
        list.iter()
            .map(of)
            .reduce(join)
            .unwrap_or((f32::NAN, f32::NAN))
    };
    let limit = FIELD_COORDINATE_LIMIT as f32;
    match node {
        GraphNode::Const(value) => (*value, *value),
        GraphNode::X | GraphNode::Z => (-limit, limit),
        GraphNode::Distance { x, z } => {
            let (dx, dz) = (limit + x.abs(), limit + z.abs());
            (0.0, (dx * dx + dz * dz).sqrt())
        }
        GraphNode::Noise { .. } => (-1.0, 1.0),
        GraphNode::Near { .. } => (0.0, 1.0),
        GraphNode::Sum(list) => fold(list, |a, b| (a.0 + b.0, a.1 + b.1)),
        GraphNode::Product(list) => fold(list, |a, b| {
            let corners = [a.0 * b.0, a.0 * b.1, a.1 * b.0, a.1 * b.1];
            corners
                .into_iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), c| {
                    (lo.min(c), hi.max(c))
                })
        }),
        GraphNode::Min(list) => fold(list, |a, b| (a.0.min(b.0), a.1.min(b.1))),
        GraphNode::Max(list) => fold(list, |a, b| (a.0.max(b.0), a.1.max(b.1))),
        GraphNode::Abs(i) => {
            let (low, high) = of(i);
            if low >= 0.0 {
                (low, high)
            } else if high <= 0.0 {
                (-high, -low)
            } else {
                (0.0, high.max(-low))
            }
        }
        GraphNode::Clamp { of: i, low, high } => {
            let (lo, hi) = of(i);
            (lo.max(*low).min(*high), hi.max(*low).min(*high))
        }
        GraphNode::Spline { points, .. } => points
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.y), hi.max(p.y))
            }),
        // Kept between its two ends whatever `by` is.
        GraphNode::Mix { from, to, .. } => {
            let (a, b) = (of(from), of(to));
            (a.0.min(b.0), a.1.max(b.1))
        }
    }
}

#[cfg(test)]
mod tests;
