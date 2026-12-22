//! Movement surfaces and climbing (ADR 0051): how a block state moves a body that walks, jumps
//! or lands on it, or climbs it, as a pack writes it. Carried per state by the registry, its snapshot and the content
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
/// The highest cap a surface may put on its rebounds, in thousandths of a block.
pub const MAX_BOUNCE_HEIGHT: u16 = 64_000;
/// A surface's `bounce_max` when it puts no cap.
pub const NO_BOUNCE_CAP: u16 = u16::MAX;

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
    /// [`MAX_BOUNCE`]; a sneaking body keeps [`Self::sneak_bounce`] instead.
    pub bounce: u8,
    /// The same share for a sneaking body, 0 (it lands) to [`MAX_BOUNCE`].
    pub sneak_bounce: u8,
    /// The highest a rebound rises, in thousandths of a block: 0 to [`MAX_BOUNCE_HEIGHT`], or
    /// [`NO_BOUNCE_CAP`].
    pub bounce_max: u16,
    /// Whether a body may sprint on it.
    pub sprint: bool,
}

impl Surface {
    /// Ordinary ground: what a state without a `surface` component is.
    pub const DEFAULT: Self = Self {
        slip: MIN_SLIP,
        speed: NEUTRAL_FACTOR,
        jump: NEUTRAL_FACTOR,
        bounce: 0,
        sneak_bounce: 0,
        bounce_max: NO_BOUNCE_CAP,
        sprint: true,
    };

    /// Whether every value is in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.slip >= MIN_SLIP
            && self.slip <= MAX_SLIP
            && self.speed <= MAX_SURFACE_FACTOR
            && self.jump <= MAX_SURFACE_FACTOR
            && self.bounce <= MAX_BOUNCE
            && self.sneak_bounce <= MAX_BOUNCE
            && (self.bounce_max <= MAX_BOUNCE_HEIGHT || self.bounce_max == NO_BOUNCE_CAP)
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

/// The fastest speed a climb may have, in thousandths of a block per second.
pub const MAX_CLIMB_SPEED: u16 = 20_000;

/// How a body climbs a block state (ADR 0051), in units independent of the tick rate: speeds in
/// thousandths of a block per second.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Climb {
    /// The speed going up, at most [`MAX_CLIMB_SPEED`] like the others.
    pub up: u16,
    /// The fastest it slides down without a key; 0: it stays where it is.
    pub down: u16,
    /// The fastest it goes sideways, on each axis.
    pub sideways: u16,
    /// How fast it goes down while sneaking; 0: it holds.
    pub sneak_down: u16,
    /// Walking into something goes up.
    pub push: bool,
    /// Holding jump goes up; without it, jump is the ordinary one, from the ground.
    pub jump: bool,
}

impl Climb {
    /// The ordinary climb: what a component without fields gives.
    pub const DEFAULT: Self = Self {
        up: 2_350,
        down: 3_000,
        sideways: 3_000,
        sneak_down: 0,
        push: true,
        jump: true,
    };

    /// Whether every speed is in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.up <= MAX_CLIMB_SPEED
            && self.down <= MAX_CLIMB_SPEED
            && self.sideways <= MAX_CLIMB_SPEED
            && self.sneak_down <= MAX_CLIMB_SPEED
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
            ..Surface::DEFAULT
        };
        assert!(at(MAX_SLIP, MAX_SURFACE_FACTOR, MAX_SURFACE_FACTOR, MAX_BOUNCE).is_valid());
        assert!(at(MIN_SLIP, 0, 0, 0).is_valid());
        assert!(!at(MIN_SLIP - 1, 1000, 1000, 0).is_valid());
        assert!(!at(MAX_SLIP + 1, 1000, 1000, 0).is_valid());
        assert!(!at(600, MAX_SURFACE_FACTOR + 1, 1000, 0).is_valid());
        assert!(!at(600, 1000, MAX_SURFACE_FACTOR + 1, 0).is_valid());
        assert!(!at(600, 1000, 1000, MAX_BOUNCE + 1).is_valid());
        assert!(!at(601, 1000, 1000, 0).is_default());
        let capped = |sneak_bounce, bounce_max| Surface {
            sneak_bounce,
            bounce_max,
            ..Surface::DEFAULT
        };
        assert!(capped(MAX_BOUNCE, MAX_BOUNCE_HEIGHT).is_valid() && capped(0, 0).is_valid());
        assert!(!capped(MAX_BOUNCE + 1, 0).is_valid());
        assert!(!capped(0, MAX_BOUNCE_HEIGHT + 1).is_valid());
    }
}
