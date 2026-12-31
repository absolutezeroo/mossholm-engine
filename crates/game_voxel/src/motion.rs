//! What a block state does to the motion of a body in it, on it or before it (ADR 0051,
//! amendment of 2026-12-22): it slows it ([`Drag`]), carries it along ([`Carry`]) or blows it
//! away ([`Lift`]), or draws it towards its middle or away from it ([`Field`], ADR 0093). As a pack writes it, in units independent of the tick rate: speeds in
//! thousandths of a block per second. Carried per state by the registry, its snapshot and the
//! content hash.

use crate::Face;

/// The fastest fall or rise a [`Drag`] may name: 60 blocks per second, the simulation's own
/// bound, so no limit at all.
pub const MAX_DRAG_SPEED: u16 = 60_000;
/// The fastest speed a [`Carry`] or a [`Lift`] gives.
pub const MAX_MOTION_SPEED: u16 = 20_000;
/// The longest time a [`Lift`] takes to reach its speed, in milliseconds.
pub const MAX_LIFT_TIME_MS: u16 = 10_000;
/// The farthest cell a [`Lift`] reaches, from its own.
pub const MAX_LIFT_REACH: u8 = 16;

/// The farthest a [`Field`] reaches, in blocks from the middle of its cell.
pub const MAX_FIELD_REACH: u8 = 16;
/// What the strength of a [`Field`] may be, in thousandths of a block per second, each second: less would do
/// nothing.
pub const FIELD_STRENGTHS: core::ops::RangeInclusive<u16> = 2000..=60_000;
/// What its speed may be, in thousandths of a block per second.
pub const FIELD_SPEEDS: core::ops::RangeInclusive<u16> = 100..=MAX_MOTION_SPEED;

/// How a state slows a body inside its cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Drag {
    /// The horizontal speed left, in thousandths of the ordinary one, at most 1000.
    pub speed: u16,
    /// The fastest fall, at most [`MAX_DRAG_SPEED`].
    pub fall: u16,
    /// The fastest rise, at most [`MAX_DRAG_SPEED`].
    pub rise: u16,
    /// The jump height left, in thousandths of the surface's, at most 1000; 0: no jump.
    pub jump: u16,
    /// Whether one may sprint in it.
    pub sprint: bool,
    /// Whether it slows a sneaking body too.
    pub sneaking: bool,
}

impl Drag {
    /// No effect: what a component without fields gives.
    pub const NONE: Self = Self {
        speed: 1000,
        fall: MAX_DRAG_SPEED,
        rise: MAX_DRAG_SPEED,
        jump: 1000,
        sprint: true,
        sneaking: true,
    };

    /// Whether every value is in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.speed <= 1000
            && self.jump <= 1000
            && self.fall <= MAX_DRAG_SPEED
            && self.rise <= MAX_DRAG_SPEED
    }
}

/// How a state carries along a body standing on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Carry {
    /// Where to, a side.
    pub toward: Face,
    /// How fast, at most [`MAX_MOTION_SPEED`]; walking adds to it.
    pub speed: u16,
    /// Whether it carries a body that walks, or only one standing still.
    pub walking: bool,
    /// Whether it carries a sneaking body.
    pub sneaking: bool,
}

impl Carry {
    /// Whether it goes sideways, at a speed in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.speed <= MAX_MOTION_SPEED && self.toward.offset()[1] == 0
    }
}

/// How a state pushes a body in its cell, or in the cells before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lift {
    /// Where to.
    pub toward: Face,
    /// The speed it brings a body to, at most [`MAX_MOTION_SPEED`]; a faster one keeps its own.
    pub speed: u16,
    /// The time from rest to that speed, at most [`MAX_LIFT_TIME_MS`]; 0: at once.
    pub time_ms: u16,
    /// How many cells before its own it reaches, at most [`MAX_LIFT_REACH`], until a block
    /// that collides.
    pub reach: u8,
    /// Whether its speed fades with the distance.
    pub fades: bool,
    /// Whether it also holds the weight of a body it pushes sideways.
    pub floats: bool,
    /// Whether it pushes a sneaking body.
    pub sneaking: bool,
}

impl Lift {
    /// Whether every value is in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.speed <= MAX_MOTION_SPEED
            && self.time_ms <= MAX_LIFT_TIME_MS
            && self.reach <= MAX_LIFT_REACH
    }
}

/// How a state draws towards the middle of its cell what lies in the world around it, or pushes it away
/// (ADR 0093). What it draws weighs nothing on its way, and stays there once it came.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Field {
    /// Whether it pushes away.
    pub repels: bool,
    /// How far, in blocks from the middle of the cell, 1 to [`MAX_FIELD_REACH`].
    pub reach: u8,
    /// What it adds to a speed in a second, in [`FIELD_STRENGTHS`].
    pub strength: u16,
    /// Whether it is weaker with the distance, down to nothing where its reach ends. Always for one that
    /// pushes away: else what falls on its edge would jump there for ever.
    pub fades: bool,
    /// The speed past which it adds nothing, in [`FIELD_SPEEDS`].
    pub max_speed: u16,
}

impl Field {
    /// Whether every value is in its range.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        (1..=MAX_FIELD_REACH).contains(&self.reach)
            && FIELD_STRENGTHS.contains(&self.strength)
            && FIELD_SPEEDS.contains(&self.max_speed)
            && (self.fades || !self.repels)
    }
}

/// All a state does to a body's motion.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Motion {
    pub drag: Option<Drag>,
    pub carry: Option<Carry>,
    pub lift: Option<Lift>,
    pub field: Option<Field>,
}

impl Motion {
    /// Nothing.
    pub const NONE: Self = Self {
        drag: None,
        carry: None,
        lift: None,
        field: None,
    };

    /// Whether it does nothing.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    /// Whether each part is in its ranges.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.drag.is_none_or(|drag| drag.is_valid())
            && self.carry.is_none_or(|carry| carry.is_valid())
            && self.lift.is_none_or(|lift| lift.is_valid())
            && self.field.is_none_or(|field| field.is_valid())
    }
}
/// The most a [`LyingMotion`] weighs, and the most of a slide it keeps, in percent of the ordinary.
pub const MAX_LYING_SHARE: u16 = 400;
/// The most of it that may be out of the fluid it floats in, in percent: higher up, a heavy one would leave the fluid
/// and fall back for ever.
pub const MAX_LYING_OUT: u8 = 80;
/// The most of its speed it may keep as it meets a block, in percent.
pub const MAX_LYING_BOUNCE: u8 = 90;

/// How a stack of an item moves while it lies in the world (ADR 0091), as its pack writes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LyingMotion {
    /// Its weight, in percent, at most [`MAX_LYING_SHARE`]. Under 100 its fastest fall is lower by as much; under 7 or so
    /// the air holds it up.
    pub gravity: u16,
    /// How much of it is out of the fluid it floats in, in percent, at most [`MAX_LYING_OUT`]; `None`: it sinks.
    pub floats: Option<u8>,
    /// The share of its speed it keeps as it meets a block, in percent, at most [`MAX_LYING_BOUNCE`]; on a floor, added to
    /// what that gives.
    pub bounce: u8,
    /// How long it slides, in percent, at most [`MAX_LYING_SHARE`]: at 200 the floor takes half as much of its speed;
    /// at 0 all of it.
    pub slides: u16,
}

impl LyingMotion {
    /// What an item that says nothing has.
    pub const DEFAULT: Self = Self {
        gravity: 100,
        floats: Some(25),
        bounce: 0,
        slides: 100,
    };

    /// Whether every value is in its range.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        let floats = match self.floats {
            Some(out) => out <= MAX_LYING_OUT,
            None => true,
        };
        self.gravity <= MAX_LYING_SHARE
            && floats
            && self.bounce <= MAX_LYING_BOUNCE
            && self.slides <= MAX_LYING_SHARE
    }
}

impl Default for LyingMotion {
    fn default() -> Self {
        Self::DEFAULT
    }
}
