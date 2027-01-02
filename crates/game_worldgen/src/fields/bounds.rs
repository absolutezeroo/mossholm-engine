//! Between what a program's outputs stay over a square of block columns, for less than the price of a few of them:
//! who asks the same question of many columns side by side (`features::anchors`) leaves out at once what the answer
//! rules out.
//!
//! Each operation is run on intervals instead of values, in the same order. Rounding keeps the order of two numbers,
//! so an end worked out from the ends holds the values worked out between them, to the bit; where an operation is more
//! than one rounding of a value that only goes up or down (a spline, a mix) it is held a little wider. A noise is
//! held by its four corners and how much it may bend (`Noise2d::between`). Too wide an answer only costs time, one
//! too narrow would change the world: what is not known is taken as anything.

use game_content::worldgen::{AxesBox, FIELD_COORDINATE_LIMIT, MAX_FIELD_NODES};

use super::{Operation, Program, larger, smaller};

/// The least and the most a value may be.
pub(crate) type Interval = (f32, f32);

/// No value of the fluid near is farther from 0 (`courses::near` keeps them in 16 bits).
const GIVEN: Interval = (-100_000.0, 100_000.0);

/// How far the rounding of a few operations on numbers as large as `size` may go.
fn slack(size: f32) -> f32 {
    1e-5 * (1.0 + size)
}

/// Of the interval's distance to 0.
fn size((low, high): Interval) -> Interval {
    let ends = (low.abs(), high.abs());
    let most = larger(ends.0, ends.1);
    if low <= 0.0 && high >= 0.0 {
        (0.0, most)
    } else {
        (smaller(ends.0, ends.1), most)
    }
}

fn square((low, high): Interval) -> Interval {
    (low * low, high * high)
}

/// [`super::outside`] between what it stays as each axis does.
fn outside<const AXES: usize>(
    at: [Interval; AXES],
    middle: [f32; AXES],
    half: [f32; AXES],
) -> Interval {
    let mut squared = (0.0, 0.0);
    for ((at, middle), half) in at.into_iter().zip(middle).zip(half) {
        let away = size((at.0 - middle, at.1 - middle));
        let past = |away: f32| larger(away - half, 0.0);
        squared = add(squared, square((past(away.0), past(away.1))));
    }
    squared
}

fn add(a: Interval, b: Interval) -> Interval {
    (a.0 + b.0, a.1 + b.1)
}

fn times(a: Interval, b: Interval) -> Interval {
    let ends = [a.0 * b.0, a.0 * b.1, a.1 * b.0, a.1 * b.1];
    let mut all = (ends[0], ends[0]);
    for end in ends {
        all = (smaller(all.0, end), larger(all.1, end));
    }
    // As the program does: no 0 keeps a sign.
    (all.0 + 0.0, all.1 + 0.0)
}

impl<const OUT: usize> Program<OUT> {
    /// Between what each output stays in every block column from `from` to `to`, both included.
    pub(crate) fn between(&self, from: (i32, i32), to: (i32, i32)) -> [Interval; OUT] {
        let limit = |v: i32| v.clamp(-FIELD_COORDINATE_LIMIT, FIELD_COORDINATE_LIMIT) as f32;
        let x = (limit(from.0), limit(to.0));
        let z = (limit(from.1), limit(to.1));
        let mut registers = [(0.0, 0.0); MAX_FIELD_NODES];
        for (i, step) in self.steps.iter().take(self.always).enumerate() {
            let (known, rest) = registers.split_at_mut(i);
            let Some(out) = rest.first_mut() else {
                break;
            };
            // Shut in every column: nothing reads it but to multiply it by 0.
            if step.gate.is_some_and(|gate| known[gate] == (0.0, 0.0)) {
                continue;
            }
            *out = step.operation.between(x, z, known);
        }
        self.outputs.map(|register| registers[register])
    }
}

impl Operation {
    /// The value of [`Self::run`] in the columns of `x` and `z`, its operands within `known`.
    fn between(&self, x: Interval, z: Interval, known: &[Interval]) -> Interval {
        let fold = |list: &[usize], join: fn(Interval, Interval) -> Interval| {
            let mut all = list.iter().map(|&of| known[of]);
            let first = all.next().unwrap_or((0.0, 0.0));
            all.fold(first, join)
        };
        match self {
            Self::Given(_) => GIVEN,
            Self::Const(value) => (*value, *value),
            Self::X => x,
            Self::Z => z,
            Self::Distance(of_x, of_z) => {
                let away = |of: Interval, at: f32| square(size((of.0 - at, of.1 - at)));
                let squared = add(away(x, *of_x), away(z, *of_z));
                (squared.0.sqrt(), squared.1.sqrt())
            }
            Self::Noise(noise) => noise.between(x, z),
            Self::WarpedNoise(..) => (-1.0, 1.0),
            Self::Sum(list) => fold(list, add),
            Self::Product(list) => fold(list, times),
            Self::Min(list) => fold(list, |a, b| (smaller(a.0, b.0), smaller(a.1, b.1))),
            Self::Max(list) => fold(list, |a, b| (larger(a.0, b.0), larger(a.1, b.1))),
            Self::Abs(of) => size(known[*of]),
            Self::Clamp(of, low, high) => {
                let kept = |v: f32| smaller(larger(v, *low), *high);
                (kept(known[*of].0), kept(known[*of].1))
            }
            Self::Spline(of, spline) => spline.between(known[*of]),
            Self::Mix(from, to, by) => {
                let (from, to, by) = (known[*from], known[*to], known[*by]);
                let part = |t: f32| smaller(larger(t, 0.0), 1.0);
                let mixed = |from: f32, to: f32| {
                    let at = |t: f32| from + (to - from) * part(t);
                    (at(by.0), at(by.1))
                };
                let (low, high) = (mixed(from.0, to.0), mixed(from.1, to.1));
                let wide = [from.0, from.1, to.0, to.1].map(f32::abs);
                let slack = slack(wide.into_iter().fold(0.0, larger));
                (
                    larger(smaller(low.0, low.1) - slack, smaller(from.0, to.0)),
                    smaller(larger(high.0, high.1) + slack, larger(from.1, to.1)),
                )
            }
            Self::Inside(inside) => {
                let axes = inside.axes.map(|axis| known[axis]);
                let away = |&(middle, half): &AxesBox| {
                    let squared = outside(axes, middle, half);
                    (squared.0.sqrt(), squared.1.sqrt())
                };
                let others = inside.others.iter().map(away);
                let nearest = others.fold((f32::INFINITY, f32::INFINITY), |a, b| {
                    (smaller(a.0, b.0), smaller(a.1, b.1))
                });
                let own = away(&inside.own);
                (nearest.0 - own.1, nearest.1 - own.0)
            }
            Self::Near(near) => {
                let squared = outside(near.axes.map(|axis| known[axis]), near.at, near.spread);
                let at = |squared: f32| larger(1.0 - squared.sqrt() / near.fade, 0.0);
                (at(squared.1), at(squared.0))
            }
        }
    }
}

#[cfg(test)]
mod tests;
