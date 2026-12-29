//! Who a blow strikes (ADR 0101): of the bodies given, those within its reach and its arc that no block hides, in
//! the order they are struck. Pure and in integers. The server asks it of the bodies as the attacker saw them, and
//! what it says is what happens; the client asks it of the bodies it draws, to know whether a press strikes or mines.

use std::num::NonZeroU8;

use game_content::items::{MAX_PUSH, Strikes};
use game_protocol::MoveInput;
use game_voxel::{Aabb, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use crate::physics::collision::overlaps_solid;
use crate::physics::player::boosted;
use crate::physics::surface::per_tick;
use crate::physics::trig::{Q16_ONE, cos_q16, sin_q16};
use crate::{PlayerState, Tick, VoxelWorld};

/// How far apart the places are at which the way to a body is looked at: a thirty-second of a block, half of the
/// thinnest box a block has.
const SIGHT_STEP: i32 = SUB_BLOCK_UNITS / 32;

/// The fastest a push throws a body up, in thousandths of a block a second: a ninth of a block high, long enough off the
/// ground for its friction not to stop it at once.
const PUSH_UP: u16 = 3000;

/// So many milliseconds of a blow's file in ticks, the nearest: 0 for at once. The server and the client time a blow
/// with it.
#[must_use]
pub fn blow_ticks(ms: u32) -> u32 {
    let ticks = (u64::from(ms) * u64::from(crate::TICK_HZ) + 500) / 1000;
    u32::try_from(ticks).unwrap_or(u32::MAX)
}

/// The tick whose statuses say how fast a blow goes that the server begins at `begins`: one that is over as that tick
/// ends no longer counts. A client that asks for one begins it a tick earlier, before the server hears of it.
#[must_use]
pub const fn pace_tick(begins: Tick) -> Tick {
    Tick(begins.0.wrapping_add(1))
}

/// Which blow of `strikes` begins at `now`, by its place: the next one if `last`, when the last one began, its
/// place and how many ticks the hands took for it, struck with the same stack, is not too long ago; else the first.
/// The server and the clients follow the chain with it.
#[must_use]
pub fn next_blow(strikes: &Strikes, last: Option<(Tick, usize, u32)>, now: Tick) -> usize {
    let Some((since, number, every)) = last else {
        return 0;
    };
    let most = every.saturating_add(blow_ticks(strikes.chain_ms));
    if number < strikes.blows.len() && now.0.wrapping_sub(since.0) <= most {
        (number + 1) % strikes.blows.len()
    } else {
        0
    }
}

/// Where a blow comes from and where it goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Blow {
    /// The attacker's eyes.
    pub eyes: SubBlockPos,
    /// `MoveInput::yaw` and `MoveInput::pitch`: which way it looks.
    pub yaw: u16,
    pub pitch: i8,
    /// How far from the eyes it strikes, in 1/4096 of a block.
    pub reach: i32,
    /// How wide, in degrees from one side to the other; 0: only what the line of the view meets.
    pub arc: u16,
}

impl Blow {
    /// One from `eyes`, the way `input` looks.
    #[must_use]
    pub fn looking(eyes: SubBlockPos, input: MoveInput, reach: i32, arc: u16) -> Self {
        Self {
            eyes,
            yaw: input.yaw,
            pitch: input.pitch,
            reach,
            arc,
        }
    }

    /// Which way it goes, one block being `Q16_ONE`.
    fn view(&self) -> [i64; 3] {
        // A quarter of a turn is 16,384, and -128 counts as -127 (`MoveInput::pitch`).
        let up = i32::from(self.pitch.max(-127)) * 16_384 / 127;
        let up = u16::try_from(up.rem_euclid(65_536)).unwrap_or(0);
        let level = i64::from(cos_q16(up));
        let one = i64::from(Q16_ONE);
        [
            -level * i64::from(sin_q16(self.yaw)) / one,
            i64::from(sin_q16(up)),
            -level * i64::from(cos_q16(self.yaw)) / one,
        ]
    }

    /// The place `far` along the view.
    fn at(&self, view: [i64; 3], far: i64) -> SubBlockPos {
        let [x, y, z] = view.map(|along| narrow(along * far / i64::from(Q16_ONE)));
        SubBlockPos::new(
            self.eyes.x.saturating_add(x),
            self.eyes.y.saturating_add(y),
            self.eyes.z.saturating_add(z),
        )
    }

    /// Where it touches `body`, if it is in its way.
    fn touches(&self, view: [i64; 3], body: Aabb) -> Option<Touch> {
        let reach = i64::from(self.reach);
        if let Some(far) = meets(self.eyes, view, body).filter(|far| *far <= reach) {
            return Some(Touch {
                aimed: true,
                far: narrow(far),
                at: within(body, self.at(view, far)),
            });
        }
        if self.arc == 0 {
            return None;
        }
        // Of the body, what is nearest to the view as far away as it is: a large one is struck by the side it shows.
        let middle = SubBlockPos::new(
            i32::midpoint(body.min.x, body.max.x),
            i32::midpoint(body.min.y, body.max.y),
            i32::midpoint(body.min.z, body.max.z),
        );
        let out = length(from_to(self.eyes, middle)).min(reach);
        let at = within(body, self.at(view, out));
        let toward = from_to(self.eyes, at);
        let far = length(toward);
        (far <= reach && self.in_arc(view, toward, far)).then_some(Touch {
            aimed: false,
            far: narrow(far),
            at,
        })
    }

    /// Whether `toward`, `far` long, is no farther from `view` than half of the arc.
    fn in_arc(&self, view: [i64; 3], toward: [i64; 3], far: i64) -> bool {
        if self.arc >= 360 {
            return true;
        }
        let half = u32::from(self.arc) * 65_536 / 720;
        let least = i64::from(cos_q16(u16::try_from(half).unwrap_or(0)));
        let along: i64 = view.iter().zip(toward).map(|(v, t)| v * t).sum();
        along >= least * far
    }
}

/// Where a blow touches a body.
#[derive(Clone, Copy, Debug)]
struct Touch {
    /// The line of the view meets it.
    aimed: bool,
    far: i32,
    at: SubBlockPos,
}

/// One that is struck.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Struck<T> {
    pub who: T,
    /// How far from the eyes, in 1/4096 of a block.
    pub far: i32,
    /// Where the blow touches it.
    pub at: SubBlockPos,
}

/// Those of `bodies` that `blow` strikes, `most` of them: first the ones the line of the view meets, the nearest
/// first, then the others, the nearest first; two as near in the order of their names. Its attacker is not to be
/// among them. One with a block on the way, or a chunk that is not loaded, is not struck.
#[must_use]
pub fn struck<T: Copy + Ord>(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    blow: &Blow,
    bodies: impl IntoIterator<Item = (T, Aabb)>,
    most: NonZeroU8,
) -> Vec<Struck<T>> {
    let view = blow.view();
    let mut touched: Vec<(T, Touch)> = (bodies.into_iter())
        .filter_map(|(who, body)| Some((who, blow.touches(view, body)?)))
        .collect();
    touched.sort_unstable_by_key(|(who, touch)| (!touch.aimed, touch.far, *who));
    // The way is looked at last, and no further than those who are struck: it reads the world.
    (touched.into_iter())
        .filter(|(_, touch)| in_sight(world, registry, blow.eyes, touch))
        .take(usize::from(most.get()))
        .map(|(who, touch)| Struck {
            who,
            far: touch.far,
            at: touch.at,
        })
        .collect()
}

/// `body` pushed by a blow of someone whose feet are at `from` and who looks by `yaw`: away from them, or the way they look
/// from the same place, by `speed` thousandths of a block a second, and up from the ground by as much, 3 blocks a second at
/// most. Its own speed counts: one that comes is stopped, one that runs away goes faster. However many push it, no faster
/// than one blow may; and in the air nothing lifts it again, or quick blows would carry it over a wall.
pub fn push_away(body: &mut PlayerState, (from, yaw): (SubBlockPos, u16), speed: u16) {
    if speed == 0 {
        return;
    }
    let [x, _, z] = from_to(from, body.pos);
    let far = length([x, 0, z]);
    let one = i64::from(Q16_ONE);
    let away = if far == 0 {
        (-sin_q16(yaw), -cos_q16(yaw))
    } else {
        (narrow(x * one / far), narrow(z * one / far))
    };
    let flat = (body.vel.x, body.vel.z);
    (body.vel.x, body.vel.z) = boosted(flat, away, per_tick(speed), per_tick(MAX_PUSH));
    if body.movement.on_ground {
        body.vel.y = body.vel.y.max(per_tick(speed.min(PUSH_UP)));
        // The friction of the ground holds it no more, and it is no jump of its own that letting go would cut.
        body.movement.on_ground = false;
        body.movement.jumping = false;
    }
}

/// How far along `view` from `eyes` the box begins, 0 from inside it; `None` when the line passes beside.
fn meets(eyes: SubBlockPos, view: [i64; 3], body: Aabb) -> Option<i64> {
    let (low, high) = (from_to(eyes, body.min), from_to(eyes, body.max));
    let (mut enters, mut leaves) = (0_i64, i64::MAX);
    for ((low, high), along) in low.into_iter().zip(high).zip(view) {
        if along == 0 {
            if low > 0 || high < 0 {
                return None;
            }
            continue;
        }
        let at = |edge: i64| edge * i64::from(Q16_ONE) / along;
        let (first, last) = (at(low).min(at(high)), at(low).max(at(high)));
        enters = enters.max(first);
        leaves = leaves.min(last);
    }
    (enters <= leaves).then_some(enters)
}

/// Whether nothing solid is between `eyes` and what `touch` touches.
fn in_sight(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    eyes: SubBlockPos,
    touch: &Touch,
) -> bool {
    let toward = from_to(eyes, touch.at);
    let steps = i64::from(touch.far / SIGHT_STEP);
    (0..=steps).all(|step| {
        let [x, y, z] = toward.map(|along| narrow(along * step / steps.max(1)));
        let min = SubBlockPos::new(eyes.x + x, eyes.y + y, eyes.z + z);
        let max = SubBlockPos::new(min.x + 1, min.y + 1, min.z + 1);
        !overlaps_solid(world, registry, Aabb { min, max })
    })
}

fn from_to(from: SubBlockPos, to: SubBlockPos) -> [i64; 3] {
    [(from.x, to.x), (from.y, to.y), (from.z, to.z)]
        .map(|(from, to)| i64::from(to) - i64::from(from))
}

/// The place inside `body` nearest to `at`: its far edges are of what it leans on.
fn within(body: Aabb, at: SubBlockPos) -> SubBlockPos {
    let nearest = |at: i32, min: i32, max: i32| at.min(max - 1).max(min);
    SubBlockPos::new(
        nearest(at.x, body.min.x, body.max.x),
        nearest(at.y, body.min.y, body.max.y),
        nearest(at.z, body.min.z, body.max.z),
    )
}

/// Rounded up, so that nothing past a reach is taken for within it.
fn length(along: [i64; 3]) -> i64 {
    let square: i64 = along
        .iter()
        .map(|along| along.saturating_mul(*along))
        .fold(0, i64::saturating_add);
    let root = square.isqrt();
    if root.saturating_mul(root) < square {
        root + 1
    } else {
        root
    }
}

fn narrow(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

#[cfg(test)]
mod tests;
