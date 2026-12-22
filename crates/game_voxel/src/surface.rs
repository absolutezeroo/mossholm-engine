//! Movement surfaces (ADR 0051): how a block state moves a body that walks, jumps or lands on
//! it, as a pack writes it. Carried per state by the registry, its snapshot and the content
//! hash; the simulation turns it into its per-tick constants with integer-only math, so the
//! client and the server derive the same values from the same bytes.

/// Ordinary ground's slipperiness, in thousandths (the scale of common voxel games): also the
/// least a surface may have, since a grippier floor would make bodies faster.
pub const MIN_SLIP: u16 = 600;
/// The most slipperiness a surface may have: closer to 1000, a body would never stop.
pub const MAX_SLIP: u16 = 990;
/// The neutral speed and jump factor, in thousandths.
pub const NEUTRAL_FACTOR: u16 = 1000;
/// The largest speed or jump factor, in thousandths (twice the ordinary).
pub const MAX_SURFACE_FACTOR: u16 = 2000;
/// The largest bounce, in hundredths of the landing speed.
pub const MAX_BOUNCE: u8 = 100;

/// How a block state moves a body on it (ADR 0051), in outcome units independent of the tick
/// rate: what a player sees, never per-tick multipliers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Surface {
    /// Slipperiness in thousandths, [`MIN_SLIP`] to [`MAX_SLIP`]: the higher, the longer a
    /// body takes to reach its speed and to stop.
    pub slip: u16,
    /// The top walking speed in thousandths of the ordinary one, 0 to [`MAX_SURFACE_FACTOR`].
    pub speed: u16,
    /// The jump height in thousandths of the ordinary one, 0 (no jump) to
    /// [`MAX_SURFACE_FACTOR`].
    pub jump: u16,
    /// The share of its landing speed a body keeps going back up, in hundredths, 0 to
    /// [`MAX_BOUNCE`]; sneaking cancels it.
    pub bounce: u8,
}

impl Surface {
    /// Ordinary ground: what a state without a `surface` component is.
    pub const DEFAULT: Self = Self {
        slip: MIN_SLIP,
        speed: NEUTRAL_FACTOR,
        jump: NEUTRAL_FACTOR,
        bounce: 0,
    };

    /// Whether every value is in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.slip >= MIN_SLIP
            && self.slip <= MAX_SLIP
            && self.speed <= MAX_SURFACE_FACTOR
            && self.jump <= MAX_SURFACE_FACTOR
            && self.bounce <= MAX_BOUNCE
    }

    /// Whether it is ordinary ground.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::DEFAULT
    }
}

impl Default for Surface {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_ground_is_valid_and_each_bound_is_inclusive() {
        assert!(Surface::DEFAULT.is_valid() && Surface::DEFAULT.is_default());
        let at = |slip, speed, jump, bounce| Surface {
            slip,
            speed,
            jump,
            bounce,
        };
        assert!(at(MAX_SLIP, MAX_SURFACE_FACTOR, MAX_SURFACE_FACTOR, MAX_BOUNCE).is_valid());
        assert!(at(MIN_SLIP, 0, 0, 0).is_valid());
        assert!(!at(MIN_SLIP - 1, 1000, 1000, 0).is_valid());
        assert!(!at(MAX_SLIP + 1, 1000, 1000, 0).is_valid());
        assert!(!at(600, MAX_SURFACE_FACTOR + 1, 1000, 0).is_valid());
        assert!(!at(600, 1000, MAX_SURFACE_FACTOR + 1, 0).is_valid());
        assert!(!at(600, 1000, 1000, MAX_BOUNCE + 1).is_valid());
        assert!(!at(601, 1000, 1000, 0).is_default());
    }
}
