//! The fields checked and resolved: nodes in reading order, what the generator's slots read, and
//! the bounds and the octaves known without evaluating anything.

mod builder;

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::is_valid_name;

use super::shape::ShapeSettings;
use super::{ClimateFields, FieldNode, Fractal, MAX_FIELD_OCTAVES, NoiseBasis};
use crate::ContentError;
use crate::worldgen::{BiomeSettings, NoiseSettings, SplinePoint};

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
