//! The eye's smoothing over steps (ADR 0008 amendment of 2026-12-19, step S3): when the player
//! steps onto a bottom half or follows the ground down a partial block, its feet move half a
//! block within one tick; the eye lags behind and catches up at a fixed rate, as Quake's and
//! Source's views do, so the view does not pop. Presentation only: the simulation, the aim's
//! reach and the server read the unsmoothed eye.

/// What the smoothing remembers between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeSmoothing {
    /// Blocks the shown eye is above (positive) or below the real one; back to 0 over time.
    offset: f32,
    /// The feet's height last frame, and whether the player stood on the ground then.
    last: Option<(f32, bool)>,
    /// How high the eyes are shown above the feet: behind the body's when its posture changes.
    height: Option<f32>,
}

impl EyeSmoothing {
    /// The offset to add to the eye this frame, given the feet's height `feet_y` (blocks),
    /// whether the player stands on the ground, the frame's `dt` (seconds), the catch-up
    /// `rate` (blocks per second; 0 turns the smoothing off) and the largest lag `max`
    /// (blocks; a bigger move is a teleport or a fall, shown as it is). Only a move made on
    /// the ground on both frames lags: a jump, a fall or a landing is shown as it is.
    pub fn update(&mut self, feet_y: f32, grounded: bool, dt: f32, rate: f32, max: f32) -> f32 {
        if rate <= 0.0 {
            self.offset = 0.0;
            self.last = Some((feet_y, grounded));
            return 0.0;
        }
        if let Some((last_y, was_grounded)) = self.last {
            let rise = feet_y - last_y;
            if was_grounded && grounded && rise.abs() <= max {
                // `max` then `min`, never `clamp` (a value set in code could invert it).
                self.offset = (self.offset - rise).max(-max).min(max);
            }
        }
        let catch_up = rate * dt.max(0.0);
        self.offset = if self.offset > 0.0 {
            (self.offset - catch_up).max(0.0)
        } else {
            (self.offset + catch_up).min(0.0)
        };
        self.last = Some((feet_y, grounded));
        self.offset
    }

    /// How high above the feet to show the eyes this frame, given the body's own (`eyes`, blocks),
    /// the frame's `dt` and the same `rate` as above: a posture taken or left (ADR 0055) moves the
    /// view, instead of throwing it. The first frame shows them where they are.
    pub fn height(&mut self, eyes: f32, dt: f32, rate: f32) -> f32 {
        let step = rate * dt.max(0.0);
        let shown = match self.height {
            Some(shown) if rate > 0.0 => shown + (eyes - shown).max(-step).min(step),
            _ => eyes,
        };
        self.height = Some(shown);
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 2.5;
    const MAX: f32 = 0.5625;
    const DT: f32 = 1.0 / 60.0;

    /// Feet at `y` on the ground for `frames` frames; the last offset.
    fn hold(eye: &mut EyeSmoothing, y: f32, grounded: bool, frames: usize) -> f32 {
        (0..frames)
            .map(|_| eye.update(y, grounded, DT, RATE, MAX))
            .last()
            .unwrap_or_default()
    }

    /// A step up half a block: the eye starts where it was and rises back at the rate.
    #[test]
    fn a_step_up_lags_then_catches_up() {
        let mut eye = EyeSmoothing::default();
        assert_eq!(hold(&mut eye, 0.0, true, 5), 0.0);
        let first = eye.update(0.5, true, DT, RATE, MAX);
        assert!((first - (-0.5 + RATE * DT)).abs() < 1e-6, "{first}");
        // Back in 0.5 / 2.5 = 0.2 s, 12 frames.
        assert_eq!(hold(&mut eye, 0.5, true, 12), 0.0);
    }

    /// Walking down: the eye lags above and comes down at the rate.
    #[test]
    fn a_step_down_lags_above() {
        let mut eye = EyeSmoothing::default();
        hold(&mut eye, 0.5, true, 3);
        assert!(eye.update(0.0, true, DT, RATE, MAX) > 0.0);
        assert_eq!(hold(&mut eye, 0.0, true, 12), 0.0);
    }

    /// A jump, a fall, a landing and a teleport are shown as they are; a rate of 0 is off.
    #[test]
    fn jumps_falls_teleports_and_a_zero_rate_never_lag() {
        let mut eye = EyeSmoothing::default();
        hold(&mut eye, 0.0, true, 3);
        assert_eq!(eye.update(0.3, false, DT, RATE, MAX), 0.0, "jumped");
        assert_eq!(eye.update(0.0, true, DT, RATE, MAX), 0.0, "landed");
        assert_eq!(eye.update(5.0, true, DT, RATE, MAX), 0.0, "teleported");
        let mut off = EyeSmoothing::default();
        off.update(0.0, true, DT, 0.0, MAX);
        assert_eq!(off.update(0.5, true, DT, 0.0, MAX), 0.0);
    }

    /// Stairs climbed fast: the lags add up but never past the largest.
    #[test]
    fn the_lag_never_exceeds_its_bound() {
        let mut eye = EyeSmoothing::default();
        hold(&mut eye, 0.0, true, 1);
        for step in 1..=6 {
            let offset = eye.update(0.5 * step as f32, true, DT, RATE, MAX);
            assert!(offset >= -MAX, "{offset}");
        }
    }

    /// The view follows a posture at the rate, both ways, and never past it.
    #[test]
    fn the_eyes_follow_a_posture() {
        let mut eye = EyeSmoothing::default();
        assert_eq!(eye.height(1.5, 0.1, 2.5), 1.5, "shown at once at first");
        assert_eq!(eye.height(1.0, 0.1, 2.5), 1.25);
        assert_eq!(eye.height(1.0, 0.1, 2.5), 1.0);
        assert_eq!(eye.height(1.0, 10.0, 2.5), 1.0);
        assert_eq!(eye.height(1.5, 0.1, 2.5), 1.25);
        assert_eq!(eye.height(1.5, 0.1, 0.0), 1.5, "no smoothing");
    }
}
