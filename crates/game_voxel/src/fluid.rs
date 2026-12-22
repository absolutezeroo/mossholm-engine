//! Fluids (ADR 0047): what every reader of a fluid needs, shared by the server, the client and
//! the predicted simulation. A fluid is a block type of a pack with the `fluid` trait: its
//! states carry the reserved properties `fluid_level` (0 a source, 1 to 7 flowing, one less
//! full per step) and `fluid_falling`, and the registry marks them `LIQUID`. How a fluid moves
//! a body in it is [`FluidMotion`], carried by the registry snapshot and the content hash; how
//! it spreads is server data and lives with the server. Fluid states live in a chunk's fluid
//! layer, beside its block layers, and [`check_fluid_layers`] holds the rules between them.

mod layer;
#[cfg(test)]
pub(crate) mod test_registry;

pub use layer::{FluidLayerError, check_fluid_layers};

/// The reserved property holding a fluid state's level: 0 a source, then 1 to
/// [`MAX_FLUID_LEVEL`] as it thins away from it.
pub const FLUID_LEVEL: &str = "fluid_level";
/// The reserved property saying a fluid state falls (a fluid with the same fluid above it).
pub const FLUID_FALLING: &str = "fluid_falling";
/// The thinnest flowing level.
pub const MAX_FLUID_LEVEL: u8 = 7;

/// The longest half-life of a body's speed in a fluid, in milliseconds.
pub const MAX_FLUID_HALF_LIFE_MS: u16 = 10_000;
/// The fastest speed a fluid's motion names, in thousandths of a block per second.
pub const MAX_FLUID_SPEED: u16 = 20_000;

/// How a fluid moves a body in it (ADR 0047), in units independent of the tick rate: the
/// simulation turns them into its per-tick constants. Speeds are terminal speeds, in
/// thousandths of a block per second, so a pack writes what a player sees.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FluidMotion {
    /// The time in which a body's speed halves without input (1 to
    /// [`MAX_FLUID_HALF_LIFE_MS`]): the fluid's drag.
    pub half_life_ms: u16,
    /// The same while sprinting.
    pub sprint_half_life_ms: u16,
    /// Swimming speed with movement input.
    pub swim: u16,
    /// The same while sprinting.
    pub sprint: u16,
    /// Rising speed while the jump input is held.
    pub rise: u16,
    /// Sinking speed without input.
    pub sink: u16,
    /// The speed a current carries a still body at.
    pub current: u16,
}

impl FluidMotion {
    /// Whether every value is in its range: half-lives from 1 to [`MAX_FLUID_HALF_LIFE_MS`],
    /// speeds at most [`MAX_FLUID_SPEED`].
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let half_life = |ms: u16| (1..=MAX_FLUID_HALF_LIFE_MS).contains(&ms);
        half_life(self.half_life_ms)
            && half_life(self.sprint_half_life_ms)
            && [self.swim, self.sprint, self.rise, self.sink, self.current]
                .iter()
                .all(|speed| *speed <= MAX_FLUID_SPEED)
    }
}

/// A fluid state's level and whether it falls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FluidState {
    /// 0 a source, 1 to [`MAX_FLUID_LEVEL`] flowing.
    pub level: u8,
    /// The same fluid is above it: it fills its cell.
    pub falling: bool,
}

impl FluidState {
    /// Whether this is a source.
    #[must_use]
    pub const fn is_source(self) -> bool {
        self.level == 0
    }
}
