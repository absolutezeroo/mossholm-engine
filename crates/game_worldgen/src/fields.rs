//! Evaluates a pack's fields (`game_content::worldgen::FieldGraph`): a flat list of operations, each
//! writing its own register, run over a batch of block columns at a time so that choosing the
//! operation costs once per batch. One column is a batch of one: the same operations on the same
//! values, so the same bits.
//!
//! Only `+ − × ÷`, `sqrt` and comparisons (ADR 0007), and the noise library's own. The smallest and
//! largest of two values are written as comparisons: `f32::min` leaves the sign of a zero open.

use game_content::{
    ContentError,
    worldgen::{FIELD_COORDINATE_LIMIT, FieldGraph, GraphNode, MAX_FIELD_NODES, WorldgenSettings},
};

use crate::noise::Noise2d;
use crate::spline::Spline;

/// One named field of a pack, read alone: what the tools draw.
pub struct FieldSampler {
    program: Program<1>,
    bounds: (f32, f32),
}

impl FieldSampler {
    /// The field `name` of `settings` in the world `seed`; `None` when no field has that name.
    pub fn new(
        seed: u64,
        settings: &WorldgenSettings,
        name: &str,
    ) -> Result<Option<Self>, Vec<ContentError>> {
        let graph = settings.field_graph()?;
        Ok(graph.field(name).map(|node| Self {
            program: Program::new(seed, &graph, [node]),
            bounds: graph.bounds(node).unwrap_or_default(),
        }))
    }

    /// Its value in the block column `(x, z)`.
    pub fn at(&self, x: i32, z: i32) -> f32 {
        let [value] = self.program.at(x, z);
        value
    }

    /// The values it stays between, both included.
    pub fn bounds(&self) -> (f32, f32) {
        self.bounds
    }
}

/// Registers a program of few operations runs on, and one of more: clearing them all costs, for a single
/// column above all.
const FEW_REGISTERS: usize = 40;
const MORE_REGISTERS: usize = 128;

/// The operations `OUT` nodes of a graph need.
pub(crate) struct Program<const OUT: usize> {
    operations: Box<[Operation]>,
    /// The register of each output.
    outputs: [usize; OUT],
}

/// One node; its operands are registers written before it.
enum Operation {
    Const(f32),
    X,
    Z,
    Distance(f32, f32),
    Noise(Noise2d),
    WarpedNoise(Noise2d, usize, usize),
    Sum(Box<[usize]>),
    Product(Box<[usize]>),
    Min(Box<[usize]>),
    Max(Box<[usize]>),
    Abs(usize),
    Clamp(usize, f32, f32),
    Spline(usize, Spline),
    Mix(usize, usize, usize),
    Near(Box<Near>),
}

/// [`GraphNode::Near`] on registers.
struct Near {
    axes: [usize; 3],
    at: [f32; 3],
    spread: [f32; 3],
    fade: f32,
}

fn smaller(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

fn larger(a: f32, b: f32) -> f32 {
    if b > a { b } else { a }
}

/// The registers `list` joined into `out`, from the first to the last. Generic over `join`, so
/// each use compiles to its own loop.
fn fold<const N: usize>(
    known: &[[f32; N]],
    list: &[usize],
    out: &mut [f32; N],
    join: impl Fn(f32, f32) -> f32,
) {
    if let Some((&first, others)) = list.split_first() {
        *out = known[first];
        for &other in others {
            for (out, &value) in out.iter_mut().zip(&known[other]) {
                *out = join(*out, value);
            }
        }
    }
}

impl<const OUT: usize> Program<OUT> {
    /// The program of the nodes `outputs` of `graph`, nothing else computed.
    pub(crate) fn new(seed: u64, graph: &FieldGraph, outputs: [usize; OUT]) -> Self {
        let needed = graph.needed(&outputs);
        // Every input of a needed node is needed: always found.
        let register = |node: usize| needed.binary_search(&node).unwrap_or(0);
        let all = |list: &[usize]| list.iter().map(|&node| register(node)).collect();
        let operations = needed
            .iter()
            .filter_map(|&node| graph.nodes().get(node))
            .map(|node| match node {
                GraphNode::Const(value) => Operation::Const(*value),
                GraphNode::X => Operation::X,
                GraphNode::Z => Operation::Z,
                GraphNode::Distance { x, z } => Operation::Distance(*x, *z),
                GraphNode::Noise {
                    noise,
                    fractal,
                    basis,
                    warp,
                } => {
                    let noise = Noise2d::with(seed, noise, *fractal, *basis);
                    match *warp {
                        None => Operation::Noise(noise),
                        Some((x, z)) => Operation::WarpedNoise(noise, register(x), register(z)),
                    }
                }
                GraphNode::Sum(list) => Operation::Sum(all(list)),
                GraphNode::Product(list) => Operation::Product(all(list)),
                GraphNode::Min(list) => Operation::Min(all(list)),
                GraphNode::Max(list) => Operation::Max(all(list)),
                GraphNode::Abs(of) => Operation::Abs(register(*of)),
                GraphNode::Clamp { of, low, high } => Operation::Clamp(register(*of), *low, *high),
                GraphNode::Spline { of, points } => Operation::Spline(
                    register(*of),
                    Spline::new(points.iter().map(|p| (p.x, p.y))),
                ),
                GraphNode::Mix { from, to, by } => {
                    Operation::Mix(register(*from), register(*to), register(*by))
                }
                GraphNode::Near {
                    axes,
                    at,
                    spread,
                    fade,
                } => Operation::Near(Box::new(Near {
                    axes: axes.map(register),
                    at: *at,
                    spread: *spread,
                    fade: *fade,
                })),
            })
            .collect();
        Self {
            operations,
            outputs: outputs.map(register),
        }
    }

    /// The outputs in each of the block columns `(xs[i], zs[i])`.
    pub(crate) fn run<const N: usize>(&self, xs: &[i32; N], zs: &[i32; N]) -> [[f32; N]; OUT] {
        match self.operations.len() {
            count if count <= FEW_REGISTERS => self.run_on::<N, FEW_REGISTERS>(xs, zs),
            count if count <= MORE_REGISTERS => self.run_on::<N, MORE_REGISTERS>(xs, zs),
            _ => self.run_on::<N, MAX_FIELD_NODES>(xs, zs),
        }
    }

    /// [`Self::run`] on `REGISTERS` registers, at least as many as there are operations.
    fn run_on<const N: usize, const REGISTERS: usize>(
        &self,
        xs: &[i32; N],
        zs: &[i32; N],
    ) -> [[f32; N]; OUT] {
        // Exact in `f32`: below 2^24.
        let limit = |v: i32| v.clamp(-FIELD_COORDINATE_LIMIT, FIELD_COORDINATE_LIMIT) as f32;
        let (xs, zs) = (xs.map(limit), zs.map(limit));
        let mut registers = [[0.0f32; N]; REGISTERS];
        for (i, operation) in self.operations.iter().enumerate() {
            let (known, rest) = registers.split_at_mut(i);
            let Some(out) = rest.first_mut() else {
                break;
            };
            operation.run(&xs, &zs, known, out);
        }
        self.outputs.map(|register| registers[register])
    }

    /// The outputs in one block column, bit for bit those of a batch.
    pub(crate) fn at(&self, x: i32, z: i32) -> [f32; OUT] {
        self.run(&[x], &[z]).map(|[value]| value)
    }
}

impl Operation {
    fn run<const N: usize>(
        &self,
        xs: &[f32; N],
        zs: &[f32; N],
        known: &[[f32; N]],
        out: &mut [f32; N],
    ) {
        match self {
            Self::Const(value) => *out = [*value; N],
            Self::X => *out = *xs,
            Self::Z => *out = *zs,
            Self::Distance(x, z) => {
                *out = std::array::from_fn(|i| {
                    let (dx, dz) = (xs[i] - x, zs[i] - z);
                    (dx * dx + dz * dz).sqrt()
                });
            }
            Self::Noise(noise) => *out = std::array::from_fn(|i| noise.sample_at(xs[i], zs[i])),
            Self::WarpedNoise(noise, x, z) => {
                let (dx, dz) = (&known[*x], &known[*z]);
                *out = std::array::from_fn(|i| noise.sample_at(xs[i] + dx[i], zs[i] + dz[i]));
            }
            Self::Sum(list) => fold(known, list, out, |a, b| a + b),
            Self::Product(list) => fold(known, list, out, |a, b| a * b),
            Self::Min(list) => fold(known, list, out, smaller),
            Self::Max(list) => fold(known, list, out, larger),
            Self::Abs(of) => *out = known[*of].map(f32::abs),
            Self::Clamp(of, low, high) => {
                *out = known[*of].map(|v| smaller(larger(v, *low), *high));
            }
            Self::Spline(of, spline) => *out = known[*of].map(|v| spline.sample(v)),
            Self::Mix(from, to, by) => {
                let (from, to, by) = (&known[*from], &known[*to], &known[*by]);
                *out = std::array::from_fn(|i| {
                    let t = smaller(larger(by[i], 0.0), 1.0);
                    let mixed = from[i] + (to[i] - from[i]) * t;
                    // Exact in real numbers; guards the bound against rounding.
                    let (low, high) = (smaller(from[i], to[i]), larger(from[i], to[i]));
                    smaller(larger(mixed, low), high)
                });
            }
            Self::Near(near) => {
                let Near {
                    axes,
                    at,
                    spread,
                    fade,
                } = &**near;
                let axes = axes.map(|axis| &known[axis]);
                *out = std::array::from_fn(|i| {
                    // The distance to the box, as `biome::nearest` measures it.
                    let mut squared = 0.0;
                    for ((axis, center), half) in axes.iter().zip(at).zip(spread) {
                        let past = larger((axis[i] - center).abs() - half, 0.0);
                        squared += past * past;
                    }
                    larger(1.0 - squared.sqrt() / fade, 0.0)
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
