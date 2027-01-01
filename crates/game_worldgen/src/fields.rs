//! Evaluates a pack's fields (`game_content::worldgen::FieldGraph`): a flat list of operations, each
//! writing its own register, run over a batch of block columns at a time so that choosing the
//! operation costs once per batch. One column is a batch of one: the same operations on the same
//! values, so the same bits.
//!
//! What only multiplies a 0 is left out: where the first factor of a product is 0 in the whole
//! batch, the operations that nothing but its other factors read are not run ([`gates`]). A land
//! pays for the relief of a region in that region, and nowhere else.
//!
//! Only `+ − × ÷`, `sqrt` and comparisons (ADR 0007), and the noise library's own. The smallest and
//! largest of two values are written as comparisons: `f32::min` leaves the sign of a zero open.

use game_content::worldgen::{
    CourseValue, FIELD_COORDINATE_LIMIT, FieldGraph, GraphNode, MAX_FIELD_NODES,
};

use crate::noise::Noise2d;
use crate::spline::Spline;

/// Registers a program of few operations runs on, and one of more: clearing them all costs, for a single
/// column above all.
const FEW_REGISTERS: usize = 40;
const MORE_REGISTERS: usize = 128;

/// The operations `OUT` nodes of a graph need.
pub(crate) struct Program<const OUT: usize> {
    steps: Box<[Step]>,
    /// The register of each output.
    outputs: [usize; OUT],
}

/// One operation, and when it may be left out.
struct Step {
    operation: Operation,
    /// A register written before it: where that is 0, nothing reads this operation's value but to
    /// multiply it by 0.
    gate: Option<usize>,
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
    /// A value of the fluid near, given to whoever runs the program.
    Given(CourseValue),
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

/// The nodes `outputs` need, each after those it reads, and all that its first input needs before
/// what only the others do: a gate is known before what it decides of ([`gates`]).
fn reading_order(inputs: &[Vec<usize>], outputs: &[usize]) -> Vec<usize> {
    let mut order = Vec::new();
    let mut seen = vec![false; inputs.len()];
    // A node, and whether its inputs are behind it. The last pushed is the first taken.
    let mut waiting: Vec<(usize, bool)> = outputs.iter().rev().map(|&node| (node, false)).collect();
    while let Some((node, read)) = waiting.pop() {
        if read {
            order.push(node);
        } else if let (Some(seen), Some(inputs)) = (seen.get_mut(node), inputs.get(node))
            && !std::mem::replace(seen, true)
        {
            waiting.push((node, true));
            waiting.extend(inputs.iter().rev().map(|&input| (input, false)));
        }
    }
    order
}

/// Of each node, the first factor of the innermost product it only serves through the others: where
/// that one is 0, so is the product, whatever the node is worth. `None` for a node read in any other
/// way too, and for the outputs.
fn gates(
    graph: &FieldGraph,
    inputs: &[Vec<usize>],
    order: &[usize],
    outputs: &[usize],
) -> Vec<Option<usize>> {
    let mut gates = vec![None; inputs.len()];
    // How many nodes the gate of each decides of: of two products one in the other, the inner
    // has fewer.
    let mut decided = vec![usize::MAX; inputs.len()];
    for &product in order {
        let Some(GraphNode::Product(factors)) = graph.nodes().get(product) else {
            continue;
        };
        let Some((&gate, [_, ..])) = factors.split_first() else {
            continue;
        };
        if matches!(graph.nodes().get(gate), Some(GraphNode::Const(_))) {
            continue;
        }
        // What is still read once this product has its first factor alone.
        let mut read = vec![false; inputs.len()];
        let mut waiting = outputs.to_vec();
        while let Some(node) = waiting.pop() {
            if let (Some(read), Some(inputs)) = (read.get_mut(node), inputs.get(node))
                && !std::mem::replace(read, true)
            {
                let kept = if node == product { 1 } else { inputs.len() };
                waiting.extend(inputs.iter().take(kept));
            }
        }
        let behind: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&node| read.get(node) == Some(&false))
            .collect();
        for &node in &behind {
            if let (Some(own), Some(decided)) = (gates.get_mut(node), decided.get_mut(node))
                && behind.len() < *decided
            {
                (*own, *decided) = (Some(gate), behind.len());
            }
        }
    }
    gates
}

impl<const OUT: usize> Program<OUT> {
    /// The program of the nodes `outputs` of `graph`, nothing else computed.
    pub(crate) fn new(seed: u64, graph: &FieldGraph, outputs: [usize; OUT]) -> Self {
        let inputs: Vec<Vec<usize>> = graph.nodes().iter().map(GraphNode::inputs).collect();
        let order = reading_order(&inputs, &outputs);
        let gates = gates(graph, &inputs, &order, &outputs);
        let mut registers = vec![0; inputs.len()];
        for (register, &node) in order.iter().enumerate() {
            if let Some(own) = registers.get_mut(node) {
                *own = register;
            }
        }
        // Every input of a needed node is needed: always found.
        let register = |node: usize| registers.get(node).copied().unwrap_or(0);
        let all = |list: &[usize]| list.iter().map(|&node| register(node)).collect();
        let steps = order
            .iter()
            .filter_map(|&node| {
                let gate = gates.get(node).copied().flatten();
                Some((graph.nodes().get(node)?, gate.map(register)))
            })
            .map(|(node, gate)| {
                let operation = match node {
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
                    GraphNode::Clamp { of, low, high } => {
                        Operation::Clamp(register(*of), *low, *high)
                    }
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
                    GraphNode::Course { value, .. } => Operation::Given(*value),
                };
                Step { operation, gate }
            })
            .collect();
        Self {
            steps,
            outputs: outputs.map(register),
        }
    }

    /// Whether it reads what fluid is near: it then runs by [`Self::run_near`].
    pub(crate) fn reads_fluid(&self) -> bool {
        let mut steps = self.steps.iter();
        steps.any(|step| matches!(step.operation, Operation::Given(_)))
    }

    /// The outputs in each of the block columns `(xs[i], zs[i])`, of a program that reads no fluid.
    pub(crate) fn run<const N: usize>(&self, xs: &[i32; N], zs: &[i32; N]) -> [[f32; N]; OUT] {
        self.run_near(xs, zs, &[[0.0; N]; 4])
    }

    /// The outputs in each of the block columns `(xs[i], zs[i])`, where the fluid near is `near`, in the
    /// order of [`CourseValue::ALL`].
    pub(crate) fn run_near<const N: usize>(
        &self,
        xs: &[i32; N],
        zs: &[i32; N],
        near: &[[f32; N]; 4],
    ) -> [[f32; N]; OUT] {
        match self.steps.len() {
            count if count <= FEW_REGISTERS => self.run_on::<N, FEW_REGISTERS>(xs, zs, near),
            count if count <= MORE_REGISTERS => self.run_on::<N, MORE_REGISTERS>(xs, zs, near),
            _ => self.run_on::<N, MAX_FIELD_NODES>(xs, zs, near),
        }
    }

    /// [`Self::run`] on `REGISTERS` registers, at least as many as there are operations.
    fn run_on<const N: usize, const REGISTERS: usize>(
        &self,
        xs: &[i32; N],
        zs: &[i32; N],
        near: &[[f32; N]; 4],
    ) -> [[f32; N]; OUT] {
        // Exact in `f32`: below 2^24.
        let limit = |v: i32| v.clamp(-FIELD_COORDINATE_LIMIT, FIELD_COORDINATE_LIMIT) as f32;
        let (xs, zs) = (xs.map(limit), zs.map(limit));
        let mut registers = [[0.0f32; N]; REGISTERS];
        // The last gate looked at, and whether it is shut: 0 in every column.
        let mut last = (usize::MAX, false);
        for (i, step) in self.steps.iter().enumerate() {
            let (known, rest) = registers.split_at_mut(i);
            let Some(out) = rest.first_mut() else {
                break;
            };
            if let Some(gate) = step.gate {
                if gate != last.0 {
                    last = (gate, known[gate].iter().all(|&value| value == 0.0));
                }
                if last.1 {
                    // Its register stays 0: a gate left out is shut too.
                    continue;
                }
            }
            step.operation.run(&xs, &zs, near, known, out);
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
        near: &[[f32; N]; 4],
        known: &[[f32; N]],
        out: &mut [f32; N],
    ) {
        match self {
            Self::Given(value) => *out = near[*value as usize],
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
            Self::Product(list) => {
                fold(known, list, out, |a, b| a * b);
                // No 0 keeps a sign: the one of a factor left out is not known.
                for value in out {
                    *value += 0.0;
                }
            }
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
