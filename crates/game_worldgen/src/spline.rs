//! Monotone cubic Hermite splines with Steffen's tangents (M. Steffen, "A simple method for
//! monotonic interpolation in one dimension", 1990). Only `+ − × ÷`, `abs`, `min`, `max`
//! and `signum`: every operation is exact or correctly rounded by IEEE 754.
//!
//! Steffen's tangents keep each segment monotone, so it never leaves the interval between
//! its two control values (no overshoot). The output range of a spline is therefore the
//! range of its control values, which the generator's early exits rely on.

/// A curve through control points `(x, y)`, with `x` strictly increasing.
#[derive(Clone, Debug)]
pub(crate) struct Spline {
    points: Box<[(f32, f32)]>,
    /// Tangent dy/dx at each control point.
    slopes: Box<[f32]>,
}

impl Spline {
    /// `points` must be finite with strictly increasing `x`, which
    /// `game_content::validate_worldgen` checks while loading `worldgen.ron`. Invalid points
    /// give a wrong curve, never a panic.
    pub(crate) fn new(points: impl IntoIterator<Item = (f32, f32)>) -> Self {
        let points: Box<[(f32, f32)]> = points.into_iter().collect();
        let n = points.len();
        let secant = |i: usize| {
            let ((x0, y0), (x1, y1)) = (points[i], points[i + 1]);
            (y1 - y0) / (x1 - x0)
        };
        let mut slopes = vec![0.0; n].into_boxed_slice();
        for (i, slope) in slopes.iter_mut().enumerate() {
            let before = (i > 0).then(|| secant(i - 1));
            let after = (i + 1 < n).then(|| secant(i));
            *slope = match (before, after) {
                (Some(d0), Some(d1)) => {
                    let h0 = points[i].0 - points[i - 1].0;
                    let h1 = points[i + 1].0 - points[i].0;
                    let p = (d0 * h1 + d1 * h0) / (h0 + h1);
                    // 0 at a local extremum (signs differ) or next to a flat segment;
                    // otherwise at most twice the smaller secant, which keeps both
                    // neighbouring segments monotone.
                    (d0.signum() + d1.signum()) * d0.abs().min(d1.abs()).min(0.5 * p.abs())
                }
                // End points: the secant of their only segment.
                (Some(d), None) | (None, Some(d)) => d,
                (None, None) => 0.0,
            };
        }
        Self { points, slopes }
    }

    /// The curve at `x`; constant beyond the first and last control points.
    pub(crate) fn sample(&self, x: f32) -> f32 {
        let (Some(&(x_first, y_first)), Some(&(_, y_last))) =
            (self.points.first(), self.points.last())
        else {
            return 0.0;
        };
        if x <= x_first {
            return y_first;
        }
        for i in 1..self.points.len() {
            let (x0, y0) = self.points[i - 1];
            let (x1, y1) = self.points[i];
            if x <= x1 {
                let h = x1 - x0;
                let t = (x - x0) / h;
                let (t2, t3) = (t * t, t * t * t);
                let y = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
                    + (t3 - 2.0 * t2 + t) * h * self.slopes[i - 1]
                    + (3.0 * t2 - 2.0 * t3) * y1
                    + (t3 - t2) * h * self.slopes[i];
                // Exact in real numbers; guards the bound against rounding.
                return y.max(y0.min(y1)).min(y0.max(y1));
            }
        }
        y_last
    }

    /// Lowest and highest control values: the bounds of `sample`.
    pub(crate) fn range(&self) -> (f32, f32) {
        self.points
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(_, y)| {
                (lo.min(y), hi.max(y))
            })
    }

    /// Control points are strictly increasing in `x` and finite.
    #[cfg(test)]
    pub(crate) fn is_valid(&self) -> bool {
        self.points
            .iter()
            .all(|(x, y)| x.is_finite() && y.is_finite())
            && self.points.windows(2).all(|w| w[0].0 < w[1].0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `x` from -1.5 to 1.5 in steps of 1/1024 (exact in `f32`).
    fn xs() -> impl Iterator<Item = f32> {
        (-1536..=1536).map(|i| i as f32 / 1024.0)
    }

    fn rising() -> Spline {
        Spline::new([
            (-1.0, -40.0),
            (-0.3, -20.0),
            (-0.1, 0.0),
            (0.2, 0.0),
            (0.5, 30.0),
            (1.0, 35.0),
        ])
    }

    #[test]
    fn passes_through_control_points_and_is_flat_outside() {
        let s = rising();
        assert!(s.is_valid());
        for &(x, y) in &s.points {
            assert_eq!(s.sample(x), y);
        }
        assert_eq!(s.sample(-5.0), -40.0);
        assert_eq!(s.sample(5.0), 35.0);
    }

    #[test]
    fn monotone_points_give_a_monotone_curve_without_overshoot() {
        let s = rising();
        let ys: Vec<f32> = xs().map(|x| s.sample(x)).collect();
        assert!(ys.windows(2).all(|w| w[0] <= w[1]), "not monotone");
        // The flat segment stays flat: no wiggle between equal control values.
        assert!((-102..=204).all(|i| s.sample(i as f32 / 1024.0) == 0.0));
    }

    #[test]
    fn segments_stay_between_their_control_values() {
        let s = Spline::new([(-1.0, 0.0), (0.0, 10.0), (0.5, -10.0), (1.0, 5.0)]);
        assert_eq!(s.range(), (-10.0, 10.0));
        for x in xs() {
            let i = s.points.iter().rposition(|p| p.0 <= x).unwrap_or(0);
            let (a, b) = (s.points[i].1, s.points[(i + 1).min(3)].1);
            let y = s.sample(x);
            assert!(
                a.min(b) <= y && y <= a.max(b),
                "x {x}: {y} outside [{a}, {b}]"
            );
        }
    }

    #[test]
    fn curve_is_continuous() {
        // Steffen's tangents are at most 3 times the steeper secant, so a 1/1024 step moves
        // the curve by at most 3 × max secant / 1024 (here about 0.3).
        let s = rising();
        let max_secant = 100.0;
        let ys: Vec<f32> = xs().map(|x| s.sample(x)).collect();
        for w in ys.windows(2) {
            assert!((w[1] - w[0]).abs() <= 3.0 * max_secant / 1024.0, "{w:?}");
        }
    }
}
