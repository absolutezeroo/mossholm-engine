//! Movement surfaces in the simulation (ADR 0051, block components step K3): which
//! [`Surface`] a body walks and jumps on ([`surface_at`]), and the per-tick constants it gives
//! ([`GroundMotion`], [`jump_velocity`], [`rebound`]); and how it climbs ([`climbs_at`]).
//!
//! Integers only, so the client and the server derive the same constants from the same authored
//! values; ordinary ground gives exactly the constants of `player.rs` (tested). Computed when a
//! walker reads its floor, not stored: a cube root and a few divisions per player and tick, and
//! only on a floor that is not ordinary ground.
//!
//! With `S` the slipperiness, at 30 Hz:
//! - momentum kept per tick: `(0.91 · S)^(2/3)` (the 20 Hz factor `0.91 · S`, see `player.rs`);
//! - top speed relative to ordinary ground: `(0.6 / S)³ · (1 − 0.91 · 0.6) / (1 − 0.91 · S)`,
//!   within 0.70 to 1.02: slipping changes how long a body takes to reach its speed and to stop,
//!   much more than the speed itself;
//! - acceleration: the ordinary one scaled so that this top speed, times the surface's `speed`,
//!   is reached with that momentum.
//!
//! A body whose own momentum is not the engine's (ADR 0055) keeps its half-life on ordinary
//! ground, and a slippery floor multiplies it by what it multiplies the engine's by.

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Box16, Climb, GRID, MIN_SLIP, NO_BOUNCE_CAP, SUB_BLOCK_UNITS,
    SubBlockPos, Surface,
};

use crate::VoxelWorld;
use crate::physics::body::{BodyMotion, FallMotion, WalkMotion};
use crate::physics::player::{GROUND_MOMENTUM, VERTICAL_DRAG, damp};
use crate::physics::swim::kept_after;
use crate::physics::trig::Q16_ONE;

/// How far below the feet the floor is read: half a block, so a cover thinner than that keeps
/// the slip of the block under it, and a half-height block has its own.
const FLOOR_DEPTH: i32 = SUB_BLOCK_UNITS / 2;

/// Where the floor of a body with its feet at `feet` is read.
pub fn floor_below(feet: SubBlockPos) -> SubBlockPos {
    SubBlockPos::new(feet.x, feet.y - FLOOR_DEPTH, feet.z)
}

/// The surface a body with its feet at `feet` walks and jumps on; `None` if a cell it reads is
/// in an unloaded chunk (the caller freezes the body, as a move into one does: never ordinary
/// ground by default, which would mispredict whenever a chunk arrives late).
///
/// Two cells are read under the middle of the body: the one holding the feet (a thin cover, a
/// block walked through), then the one half a block lower (the floor). Each value comes from
/// the first unless it is ordinary ground's there. A cell outside the world is ordinary ground.
pub fn surface_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    feet: SubBlockPos,
) -> Option<Surface> {
    let at_feet = cell_surface(world, registry, feet)?;
    let floor = cell_surface(world, registry, floor_below(feet))?;
    let ground = Surface::DEFAULT;
    Some(Surface {
        slip: pick(at_feet.slip, floor.slip, ground.slip),
        speed: pick(at_feet.speed, floor.speed, ground.speed),
        jump: pick(at_feet.jump, floor.jump, ground.jump),
        bounce: pick(at_feet.bounce, floor.bounce, ground.bounce),
        sneak_bounce: pick(
            at_feet.sneak_bounce,
            floor.sneak_bounce,
            ground.sneak_bounce,
        ),
        bounce_max: pick(at_feet.bounce_max, floor.bounce_max, ground.bounce_max),
        sprint: at_feet.sprint && floor.sprint,
    })
}

/// `own` unless it is `ordinary`, then `below`.
fn pick<T: PartialEq>(own: T, below: T, ordinary: T) -> T {
    if own == ordinary { below } else { own }
}

/// How a body with its feet at `feet` climbs: as the first climbable part of the cell holding
/// them says, `Some(None)` when none is. `None` in an unloaded chunk (the caller freezes the
/// body). A fluid in the same cell changes nothing: climbing wins over swimming.
pub fn climbs_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    feet: SubBlockPos,
) -> Option<Option<Climb>> {
    let pos = feet.block();
    if !pos.is_in_world() {
        return Some(None);
    }
    Some(
        world
            .cell(pos)?
            .parts()
            .find_map(|part| registry.climb(part)),
    )
}

/// A speed in thousandths of a block per second as units per tick, to the nearest.
pub fn per_tick(speed: u16) -> i32 {
    let per_second = i64::from(speed) * i64::from(SUB_BLOCK_UNITS);
    let ticks = 1000 * i64::from(crate::TICK_HZ);
    // At most 65.5 blocks per second: 8,946 units.
    i32::try_from((2 * per_second + ticks) / (2 * ticks)).unwrap_or(i32::MAX)
}

/// The surface of the block at `point` ([`part_at`]).
fn cell_surface(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    point: SubBlockPos,
) -> Option<Surface> {
    Some(registry.surface(part_at(world, registry, point)?))
}

/// The block at `point`: in a cell of two parts, the part whose collision holds the point, else
/// the first; air outside the world, `None` in an unloaded chunk.
pub fn part_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    point: SubBlockPos,
) -> Option<BlockId> {
    let pos = point.block();
    if !pos.is_in_world() {
        return Some(BlockId::AIR);
    }
    let cell = world.cell(pos)?;
    Some(if cell.is_mixed() {
        cell.parts()
            .find(|&id| {
                registry
                    .collision(id)
                    .boxes()
                    .iter()
                    .any(|one| holds(one, pos, point))
            })
            .unwrap_or(cell.first)
    } else {
        cell.first
    })
}

/// Whether the box `one` of the cell at `pos` holds `point` (its lower bounds included).
fn holds(one: &Box16, pos: BlockPos, point: SubBlockPos) -> bool {
    let unit = SUB_BLOCK_UNITS / i32::from(GRID);
    let origin = SubBlockPos::from_block(pos);
    let within = |value: i32, min: u8, max: u8| {
        (i32::from(min) * unit..i32::from(max) * unit).contains(&value)
    };
    within(point.x - origin.x, one.min[0], one.max[0])
        && within(point.y - origin.y, one.min[1], one.max[1])
        && within(point.z - origin.z, one.min[2], one.max[2])
}

/// The per-tick constants of walking on a surface.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GroundMotion {
    /// Horizontal velocity kept per tick, Q16.
    pub momentum: i32,
    /// The body's on ordinary ground.
    ordinary_momentum: i32,
    slip: u16,
    speed: u16,
}

impl GroundMotion {
    /// Those of a body walking as `walk` says.
    pub fn on(walk: &WalkMotion, surface: Surface) -> Self {
        let momentum = if surface.slip == MIN_SLIP {
            walk.momentum
        } else if walk.momentum == GROUND_MOMENTUM {
            momentum(surface.slip)
        } else {
            slipping(walk.momentum, momentum(surface.slip))
        };
        Self {
            momentum,
            ordinary_momentum: walk.momentum,
            slip: surface.slip,
            speed: surface.speed,
        }
    }

    /// The acceleration on this surface, from the `ordinary` one (walking, sprinting or
    /// sneaking).
    pub fn accel(&self, ordinary: i32) -> i32 {
        let ground = Surface::DEFAULT;
        if self.slip == ground.slip && self.speed == ground.speed {
            return ordinary;
        }
        // `ordinary × (0.6/S)³ × (1 − 0.91·0.6)/(1 − 0.91·S) × speed × (1 − m)/(1 − m₀)`, with
        // S in thousandths. The largest product is below 2^90, and no divisor is 0: S ≤ 990
        // keeps `1 − 0.91·S` above 0.
        let cube = |slip: u16| u128::from(slip).pow(3);
        let lost = |slip: u16| 100_000 - 91 * u128::from(slip);
        let share = |momentum: i32| u128::from(Q16_ONE.abs_diff(momentum));
        let numerator = u128::from(ordinary.unsigned_abs())
            * cube(ground.slip)
            * lost(ground.slip)
            * u128::from(self.speed)
            * share(self.momentum);
        let denominator = cube(self.slip)
            * lost(self.slip)
            * u128::from(ground.speed)
            * share(self.ordinary_momentum);
        to_i32((2 * numerator + denominator) / (2 * denominator))
    }
}

/// `(0.91 · slip / 1000)^(2/3)` in Q16, to the nearest: the cube root of
/// `(91 · slip)² · 2^48 / 10^10`.
fn momentum(slip: u16) -> i32 {
    let cubed = ((91 * u128::from(slip)).pow(2) << 48) / 10_u128.pow(10);
    // The largest root whose cube fits: at most 2^16, as the factor is at most 1.
    let (mut low, mut high) = (0_u128, 1 << 17);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if middle.pow(3) <= cubed {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let rounds_up = 8 * cubed >= (2 * low + 1).pow(3);
    to_i32(low + u128::from(rounds_up))
}

/// The momentum of a body keeping `own` a tick on ordinary ground, on a floor where the engine's
/// keeps `slippery`: its half-life is longer in the same proportion as the engine's, so in a
/// tick it loses as many of its own half-lives fewer.
fn slipping(own: i32, slippery: i32) -> i32 {
    let ordinary = u128::from(half_lives(GROUND_MOMENTUM));
    // Each below 2^37, and the engine's own is above 0.
    let exponent = u128::from(half_lives(own)) * u128::from(half_lives(slippery));
    // From Q32 to `kept_after`'s Q16, to the nearest.
    let nearest = ((exponent / ordinary) + (1 << 15)) >> 16;
    kept_after(u64::try_from(nearest).unwrap_or(u64::MAX))
}

/// How many half-lives pass in a tick that keeps `momentum` (Q16) of a velocity: `-log2` of it,
/// Q32, by squaring. At most 16, for a momentum of one unit.
fn half_lives(momentum: i32) -> u64 {
    let momentum = u64::from(momentum.unsigned_abs().clamp(1, Q16_ONE.unsigned_abs()));
    let whole = u64::from(momentum.ilog2());
    // From 1.0 to 2.0, Q31.
    let mut left = momentum << (31 - whole);
    let mut fraction = 0_u64;
    for _ in 0..32 {
        // Below 2^64: `left` is below 2^32.
        left = (left * left) >> 31;
        fraction <<= 1;
        if left >> 32 != 0 {
            left >>= 1;
            fraction |= 1;
        }
    }
    (16 << 32) - ((whole << 32) + fraction)
}

/// The upward velocity of a jump of `body` reaching `jump` thousandths of its height on ordinary
/// ground; 0 (no jump) when it is 0. The largest one that does not rise above that height.
pub fn jump_velocity(body: &BodyMotion, jump: u16) -> i32 {
    let ordinary = body.jump.velocity;
    if jump == Surface::DEFAULT.jump {
        return ordinary;
    }
    let rise = |velocity| apex(velocity, &body.fall);
    let target = i64::from(rise(ordinary)) * i64::from(jump) / i64::from(Surface::DEFAULT.jump);
    // Twice the velocity rises more than twice as high, the most a surface may ask.
    velocity_to(target, 2 * ordinary, rise)
}

/// The largest upward velocity up to `most` whose `rise` (increasing with it) is not above
/// `target` units.
pub(crate) fn velocity_to(target: i64, most: i32, rise: impl Fn(i32) -> i32) -> i32 {
    let (mut low, mut high) = (0, most);
    while low < high {
        let middle = low + (high - low + 1) / 2;
        if i64::from(rise(middle)) <= target {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    low
}

/// The upward speed after landing at `speed` (downward, positive) on `surface`, `sneaking` or
/// not, of a body falling as `fall` says: the share of it the surface keeps, no more than its cap
/// lets rise; `None` when the body lands: no bounce, or one under
/// [`FallMotion::min_rebound`]. At most the landing speed, so within
/// what a move sweeps, and gravity and drag make each rebound lower than the fall before it, at
/// 100 too.
pub fn rebound(speed: i32, surface: Surface, sneaking: bool, fall: &FallMotion) -> Option<i32> {
    let kept = if sneaking {
        surface.sneak_bounce
    } else {
        surface.bounce
    };
    let mut up = i32::try_from(i64::from(speed) * i64::from(kept) / 100).ok()?;
    if fall.falling != fall.gravity {
        up = as_high(up, fall).min(speed);
    }
    if surface.bounce_max != NO_BOUNCE_CAP && up >= fall.min_rebound() {
        let cap = i64::from(surface.bounce_max) * i64::from(SUB_BLOCK_UNITS) / 1000;
        up = velocity_to(cap, up, |velocity| apex(after_a_tick(velocity, fall), fall));
    }
    (up >= fall.min_rebound()).then_some(up)
}

/// The upward speed that rises, under the gravity of a body going up, no higher than what it fell
/// from to land at `speed` under the one of its falls. Kept as it is, a heavier fall would bounce
/// it higher each time.
fn as_high(speed: i32, fall: &FallMotion) -> i32 {
    // Falling by whole ticks to `v` takes at least `v (v - f) / 2f`; rising from `u`, whose first
    // tick is already lighter by a gravity, `u (u - g) / 2g`. Equal for a `u` of
    // `(g + sqrt(g² + 4 v (v - f) g / f)) / 2`.
    let (speed, up, down) = (
        i64::from(speed),
        i64::from(fall.gravity),
        i64::from(fall.falling.max(1)),
    );
    let fallen = 4 * speed * (speed - down).max(0) * up / down;
    i32::try_from((up + (up * up + fallen).isqrt()) / 2).unwrap_or(i32::MAX)
}

/// `velocity`, upward, after a tick's drag and gravity, as `player.rs` applies them. A rebound, set at the
/// end of a tick, takes them before its first move; a jump, after it.
pub(crate) fn after_a_tick(velocity: i32, fall: &FallMotion) -> i32 {
    damp(velocity, VERTICAL_DRAG) - fall.gravity
}

/// How high a body moving up at `velocity` in this tick rises. Strictly increasing with the
/// velocity.
pub(crate) fn apex(mut velocity: i32, fall: &FallMotion) -> i32 {
    let mut height = 0;
    while velocity > 0 {
        height += velocity;
        velocity = after_a_tick(velocity, fall);
    }
    height
}

/// `value` as an `i32`, saturating (unreachable with a surface in its ranges).
fn to_i32(value: u128) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests;
