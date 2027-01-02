//! The way of what flies (ADR 0106): one tick of a projectile against the blocks ([`step_flight`]), and the bodies on
//! it ([`flown_into`]). Pure and in integers: the server flies the real one and says what it met, the client draws the
//! way of its own with the same function.
//!
//! The whole segment of the tick is looked at, in steps shorter than the thinnest thing a block has: nothing is
//! jumped over, however fast.

use game_content::projectiles::{Flight, MAX_AIMED_S};
use game_protocol::MoveInput;
use game_voxel::{Aabb, BlockPos, BlockRegistry, Face, SUB_BLOCK_UNITS, SubBlockPos};
use serde::{Deserialize, Serialize};

use crate::VoxelWorld;
use crate::physics::collision::{collision_in, rising_cells, shape_meets};
use crate::physics::player::{GRAVITY, damp, mul_q16};
use crate::physics::surface::per_tick;
use crate::physics::swim::{fluid_contact, retention};
use crate::physics::trig::{Q16_ONE, looking};
use crate::strike::{from_to, meets, narrow};

/// How far apart the places are at which the way is looked at: the thinnest box a block has.
const STEP: i32 = SUB_BLOCK_UNITS / 16;
/// The fastest one goes along an axis, in units per tick: 120 blocks a second.
const FASTEST: i32 = 4 * SUB_BLOCK_UNITS;
/// For how many ticks of its way one is aimed at most.
const MOST_AIMED: u32 = MAX_AIMED_S * crate::TICK_HZ;
/// So many angles of a `u16` turn in a thousandth of a degree are this over that.
const TURN: (i64, i64) = (65_536, 360_000);

/// Where a projectile is and how it goes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct FlightBody {
    /// The middle of its box.
    pub at: SubBlockPos,
    /// In units per tick.
    pub vel: SubBlockPos,
    /// How often it was thrown back so far.
    pub bounced: u8,
}

/// One tick of a flight.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlightTurn {
    /// Where it is then: against the block when it met one.
    pub body: FlightBody,
    pub met: Option<FlightMet>,
}

/// The block that a flight met.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlightMet {
    pub cell: BlockPos,
    /// The side of it that was met.
    pub face: Face,
    /// How it came, in units per tick.
    pub vel: SubBlockPos,
    /// It goes no further. Else it was thrown back.
    pub ends: bool,
}

impl FlightBody {
    /// One that leaves `eyes` the way `input` looks, at `speed` thousandths of a block a second, astray by up to `spread`
    /// thousandths of a degree, as `draw` picks.
    #[must_use]
    pub fn thrown(
        eyes: SubBlockPos,
        input: MoveInput,
        speed: u32,
        (spread, draw): (u32, u32),
    ) -> Self {
        let [a, b, c, d] = draw.to_le_bytes();
        let astray = |low: u8, high: u8| {
            let part = i64::from(u16::from_le_bytes([low, high])) - 32_768;
            narrow(i64::from(spread) * TURN.0 * part / (TURN.1 * 32_768))
        };
        let view = looking(input.yaw, input.pitch, (astray(a, b), astray(c, d)));
        Self {
            at: eyes,
            vel: sped_along(view, speed),
            bounced: 0,
        }
    }

    /// One that leaves `at` towards `yaw` and `pitch`, in thousandths of a degree from -Z, to the left and up, at `speed`
    /// thousandths of a block a second.
    #[must_use]
    pub fn towards(at: SubBlockPos, (yaw, pitch): (i32, i32), speed: u32) -> Self {
        let turn = |angle: i32| narrow(i64::from(angle) * TURN.0 / TURN.1);
        Self {
            at,
            vel: sped_along(looking(0, 0, (turn(yaw), turn(pitch))), speed),
            bounced: 0,
        }
    }

    /// One that leaves `from` at about `speed` thousandths of a block a second and, in still air with nothing between, gets to
    /// `to`, which it is aimed high enough for. It is turned `aside` thousandths of a degree to the left, and astray by up to
    /// `spread` more, as `draw` picks. One that the air stops before it is there goes straight at it.
    #[must_use]
    pub fn aimed(
        (from, to): (SubBlockPos, SubBlockPos),
        speed: u32,
        flight: &Flight,
        (aside, spread, draw): (i32, u32, u32),
    ) -> Self {
        /// A thousandth of a degree is this many billionths of what is far.
        const RADIAN: i64 = 17_453;
        let one = i64::from(Q16_ONE);
        let [x, y, z] = from_to(from, to);
        let far = (x * x + y * y + z * z).isqrt();
        // Turned by little, one goes to the side by as much as it goes ahead times the angle.
        let [a, b, c, d] = draw.to_le_bytes();
        let astray = |low: u8, high: u8| {
            let part = i64::from(u16::from_le_bytes([low, high])) - 32_768;
            i64::from(spread) * part / 32_768
        };
        let turned = |far: i64, angle: i64| far * angle * RADIAN / 1_000_000_000;
        let left = i64::from(aside) + astray(a, b);
        let (x, y, z) = (
            x + turned(z, left),
            y + turned(far, astray(c, d)),
            z - turned(x, left),
        );
        // How far it is after each tick, for a speed of one a tick, and how far it fell: as `step_flight` counts them.
        let kept = one * (100 - i64::from(flight.drag).min(100)) / 100;
        let weight = i64::from(GRAVITY) * i64::from(flight.gravity) / 100 * one;
        let speed =
            i64::from(speed) * i64::from(SUB_BLOCK_UNITS) / (1000 * i64::from(crate::TICK_HZ));
        let (mut along, mut pace) = (0, one);
        let (mut fell, mut falls) = (0, 0);
        let mut gets_there = false;
        for _ in 0..MOST_AIMED {
            pace = pace * kept / one;
            along += pace;
            falls = (falls + weight) * kept / one;
            fell += falls;
            if along * speed >= far * one {
                gets_there = true;
                break;
            }
        }
        let (along, far) = (along.max(1), far.max(1));
        let way = if gets_there {
            [x * one / along, (y * one + fell) / along, z * one / along]
        } else {
            [x, y, z].map(|part| part * speed / far)
        };
        // As fast as it may go: what it is told to leave at is what it does.
        let fastest = i64::from(FASTEST);
        let [x, y, z] = way.map(|part| narrow(part.clamp(-fastest, fastest)));
        Self {
            at: from,
            vel: SubBlockPos::new(x, y, z),
            bounced: 0,
        }
    }

    /// Its box, `size` wide.
    #[must_use]
    pub fn aabb(&self, size: i32) -> Aabb {
        box_at(self.at, size)
    }
}

/// `speed` thousandths of a block a second along `view`, a way as `looking` gives it, in units per tick.
fn sped_along(view: [i64; 3], speed: u32) -> SubBlockPos {
    // As `per_tick`, whose speeds are half as great at most.
    let ticks = 1000 * i64::from(crate::TICK_HZ);
    let speed = i64::from(speed) * i64::from(SUB_BLOCK_UNITS) / ticks;
    let [x, y, z] = view.map(|along| narrow(along * speed / i64::from(Q16_ONE)));
    SubBlockPos::new(x, y, z)
}

/// `body`, of a projectile that goes as `flight` says, one tick later. `None` when a cell on its way is in an unloaded
/// chunk: it waits where it is.
#[must_use]
pub fn step_flight(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: &FlightBody,
    flight: &Flight,
) -> Option<FlightTurn> {
    let vel = sped(world, registry, body, flight)?;
    let land = Land {
        world,
        registry,
        flight,
    };
    let Some((at, face, cell)) = land.met(body.at, vel)? else {
        let at = moved(body.at, vel);
        let body = FlightBody { at, vel, ..*body };
        return Some(FlightTurn { body, met: None });
    };
    let bounces = flight.bounces.filter(|by| body.bounced < by.times);
    let met = FlightMet {
        cell,
        face,
        vel,
        ends: bounces.is_none(),
    };
    let body = FlightBody {
        at,
        vel: bounces.map_or(SubBlockPos::default(), |by| {
            thrown_back(vel, face, i32::from(by.percent))
        }),
        bounced: body.bounced.saturating_add(u8::from(!met.ends)),
    };
    Some(FlightTurn {
        body,
        met: Some(met),
    })
}

/// The bodies that a box `size` wide meets as it goes from `from` to `to`, the nearest first, two as near in the
/// order of their names; with each, where the middle of the box is then.
#[must_use]
pub fn flown_into<T: Copy + Ord>(
    (from, to): (SubBlockPos, SubBlockPos),
    size: i32,
    bodies: impl IntoIterator<Item = (T, Aabb)>,
) -> Vec<(T, SubBlockPos)> {
    let way = from_to(from, to);
    let one = i64::from(Q16_ONE);
    let mut met: Vec<(i64, T)> = (bodies.into_iter())
        .filter_map(|(who, body)| {
            let far = meets(from, way, grown(body, size / 2))?;
            (far <= one).then_some((far, who))
        })
        .collect();
    met.sort_unstable();
    met.into_iter()
        .map(|(far, who)| {
            let [x, y, z] = way.map(|along| narrow(along * far / one));
            (who, moved(from, SubBlockPos::new(x, y, z)))
        })
        .collect()
}

/// The speed of the tick: what weighs on it and slows it, or the fluid it is in, which carries it.
fn sped(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: &FlightBody,
    flight: &Flight,
) -> Option<SubBlockPos> {
    let weight = GRAVITY * i32::from(flight.gravity) / 100;
    let vel = body.vel;
    let vel = match fluid_contact(world, registry, body.aabb(flight.size))? {
        Some(contact) => {
            let kept = retention(contact.motion.half_life_ms);
            let current = per_tick(contact.motion.current);
            let along = |v: i32, flow: i32| {
                let aim = mul_q16(current, flow);
                aim + damp(v - aim, kept)
            };
            SubBlockPos::new(
                along(vel.x, contact.flow.0),
                damp(vel.y - weight, kept),
                along(vel.z, contact.flow.1),
            )
        }
        None => {
            let kept = Q16_ONE * (100 - i32::from(flight.drag).min(100)) / 100;
            SubBlockPos::new(
                damp(vel.x, kept),
                damp(vel.y - weight, kept),
                damp(vel.z, kept),
            )
        }
    };
    let within = |v: i32| v.clamp(-FASTEST, FASTEST);
    Some(SubBlockPos::new(
        within(vel.x),
        within(vel.y),
        within(vel.z),
    ))
}

/// What a flight goes through or against.
struct Land<'a> {
    world: &'a VoxelWorld,
    registry: &'a BlockRegistry,
    flight: &'a Flight,
}

impl Land<'_> {
    /// Where a box from `from` that goes by `vel` is stopped: its last free place, the side and the cell it met.
    /// `Some(None)`: nowhere. `None`: it would go where nothing is loaded.
    fn met(
        &self,
        from: SubBlockPos,
        vel: SubBlockPos,
    ) -> Option<Option<(SubBlockPos, Face, BlockPos)>> {
        let far = vel.x.abs().max(vel.y.abs()).max(vel.z.abs());
        let part = |step: i32, steps: i32| {
            let along = |v: i32| narrow(i64::from(v) * i64::from(step) / i64::from(steps));
            moved(
                from,
                SubBlockPos::new(along(vel.x), along(vel.y), along(vel.z)),
            )
        };
        // Within a block it is all looked at once: most of the way is through nothing.
        let blocks = (far / SUB_BLOCK_UNITS) + 1;
        let fine = (SUB_BLOCK_UNITS / STEP.min(self.flight.size)) + 1;
        for block in 0..blocks {
            let whole = hull(
                box_at(part(block, blocks), self.flight.size),
                box_at(part(block + 1, blocks), self.flight.size),
            );
            if self.stops(whole)?.is_none() {
                continue;
            }
            let steps = blocks * fine;
            let mut free = part(block * fine, steps);
            for step in block * fine..=(block + 1) * fine {
                let next = part(step, steps);
                if let Some(cell) = self.stops(box_at(next, self.flight.size))? {
                    let (face, cell) = self.side(free, next, vel, cell)?;
                    return Some(Some((free, face, cell)));
                }
                free = next;
            }
        }
        Some(None)
    }

    /// Which side of which cell stops a box on its way from `free` to `next`, where the cell `cell` does: the one met
    /// along one axis alone, the fastest first; that of the fastest when only all of them together meet it.
    fn side(
        &self,
        free: SubBlockPos,
        next: SubBlockPos,
        vel: SubBlockPos,
        cell: BlockPos,
    ) -> Option<(Face, BlockPos)> {
        let step = SubBlockPos::new(next.x - free.x, next.y - free.y, next.z - free.z);
        let mut axes = [
            (
                vel.x,
                SubBlockPos::new(step.x, 0, 0),
                [Face::PosX, Face::NegX],
            ),
            (
                vel.y,
                SubBlockPos::new(0, step.y, 0),
                [Face::PosY, Face::NegY],
            ),
            (
                vel.z,
                SubBlockPos::new(0, 0, step.z),
                [Face::PosZ, Face::NegZ],
            ),
        ];
        axes.sort_by_key(|(along, ..)| std::cmp::Reverse(along.abs()));
        // The side that faces where it comes from.
        let faces = |(along, _, [up, down]): (i32, SubBlockPos, [Face; 2])| {
            if along > 0 { down } else { up }
        };
        for axis in axes {
            let there = box_at(moved(free, axis.1), self.flight.size);
            if axis.1 != SubBlockPos::default()
                && let Some(cell) = self.stops(there)?
            {
                return Some((faces(axis), cell));
            }
        }
        let [fastest, ..] = axes;
        Some((faces(fastest), cell))
    }

    /// The first cell that stops the box `region`, `Some(None)` when none does; `None` when one of them is not loaded.
    /// What is outside of the world does.
    fn stops(&self, region: Aabb) -> Option<Option<BlockPos>> {
        for cell in region.cells().chain(rising_cells(region)) {
            if !self.world.holds(cell) {
                return Some(Some(cell));
            }
            let first = self.world.block(cell)?;
            let mut parts = std::iter::once(first).chain(self.world.second(cell));
            let stops = parts.any(|part| {
                let shape = collision_in(self.world, self.registry, part, cell);
                shape_meets(&shape, cell, region) && !self.flight.goes_through(self.registry, part)
            });
            if stops {
                return Some(Some(cell));
            }
        }
        Some(None)
    }
}

/// `vel` thrown back by the side `face`, keeping `percent` of it.
fn thrown_back(vel: SubBlockPos, face: Face, percent: i32) -> SubBlockPos {
    let [x, y, z] = face.offset();
    let along = |v: i32, side: i32| {
        let v = if side == 0 { v } else { side * v.abs() };
        v * percent / 100
    };
    SubBlockPos::new(along(vel.x, x), along(vel.y, y), along(vel.z, z))
}

fn moved(at: SubBlockPos, by: SubBlockPos) -> SubBlockPos {
    SubBlockPos::new(
        at.x.saturating_add(by.x),
        at.y.saturating_add(by.y),
        at.z.saturating_add(by.z),
    )
}

fn box_at(at: SubBlockPos, size: i32) -> Aabb {
    let half = size / 2;
    grown(Aabb { min: at, max: at }, half.max(1))
}

fn grown(body: Aabb, by: i32) -> Aabb {
    Aabb {
        min: moved(body.min, SubBlockPos::new(-by, -by, -by)),
        max: moved(body.max, SubBlockPos::new(by, by, by)),
    }
}

fn hull(one: Aabb, other: Aabb) -> Aabb {
    Aabb {
        min: SubBlockPos::new(
            one.min.x.min(other.min.x),
            one.min.y.min(other.min.y),
            one.min.z.min(other.min.z),
        ),
        max: SubBlockPos::new(
            one.max.x.max(other.max.x),
            one.max.y.max(other.max.y),
            one.max.z.max(other.max.z),
        ),
    }
}

#[cfg(test)]
mod tests;
