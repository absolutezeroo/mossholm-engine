//! How a creature flies (ADR 0097): it takes off, goes over what stands in its way, and comes down where it goes. No way
//! is looked for: what stands before it is gone over, or beside for a while when something is over it too. One that is in
//! the air while what it does is not done flying comes down first ([`Mind::comes_down`]).

use std::collections::BTreeSet;

use game_content::creatures::{Between, Pace};
use game_protocol::MoveInput;
use game_sim::TICK_HZ;
use game_voxel::registry::BlockType;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::steps::{Act, Goes, OFF_COURSE, held_for, pace_of, top_speed, towards, turn, units};
use super::{Ask, LOOKS_EVERY, Mind};
use crate::creatures::paths::aside;
use crate::creatures::way::{Around, Wet, ahead, plus};

/// How high one flies above the ground, in blocks, unless its file says.
const HIGH: (f32, f32) = (2.0, 6.0);
/// How far above that it goes over what stands before it, and how far down it looks for the ground, in units.
const HIGHEST: i32 = 32 * SUB_BLOCK_UNITS;
/// How far off its height it may be before it climbs or sinks, in units.
const LEVEL: i64 = SUB_BLOCK_UNITS as i64 / 2;
/// How near above the place it goes to it comes straight down, and how near beside it, it has landed there, in units.
const NEAR: i64 = SUB_BLOCK_UNITS as i64;
/// How near that place it drifts without beating its wings, in units.
const DRIFTS: i64 = SUB_BLOCK_UNITS as i64 / 4;
/// How much nearer, or higher, it must come not to be stuck, in units, and how long it may not, in ticks.
const NEARER: i32 = SUB_BLOCK_UNITS / 8;
const STUCK: u64 = 4 * TICK_HZ as u64;
/// How far ahead of it the place is that one that flees flies to, in blocks.
const FLEES_BY: f32 = 12.0;
/// The ways it tries beside what stands before it, off the one it goes, and how long it keeps to one, in ticks.
const SIDES: [i16; 6] = [8192, -8192, 16_384, -16_384, 24_576, -24_576];
const SIDEWAYS: u64 = TICK_HZ as u64;
/// A quarter of a turn.
const QUARTER: i16 = 1 << 14;
/// How many places are looked at for one to come down on, and how far up and down of its feet each, in blocks.
const PLACES_TRIED: usize = 24;
const PLACES_ASIDE: i32 = 14;
/// How often one that is over nothing it may come down on looks for a place, one time in so many, and how far, in blocks.
const LOOKS_FOR_LAND: f32 = 1.0 / 6.0;
const LAND_WITHIN: f32 = 40.0;

/// A flight under way.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Flight {
    /// How high the ground was under it as it began.
    ground: i32,
    /// How high above it flies.
    high: i32,
    /// The heading it keeps to beside something, and until which tick.
    side: Option<(u16, u64)>,
    /// Where it goes, how near and how high it came, and when.
    to: SubBlockPos,
    nearest: i64,
    top: i32,
    since: u64,
}

impl Flight {
    /// Whether it came neither nearer to `to` nor higher for too long: it is `far` units from it, up or down counted, `at` high.
    fn is_stuck(&mut self, to: SubBlockPos, (far, at): (i64, i32), now: u64) -> bool {
        let nearer = far + i64::from(NEARER) <= self.nearest;
        if to != self.to || nearer || at >= self.top.saturating_add(NEARER) {
            // Also once it is higher: what it then comes down brings it nearer again.
            self.nearest = far;
            (self.to, self.top, self.since) = (to, at, now);
        }
        now.saturating_sub(self.since) >= STUCK
    }
}

/// Whether it flies, off the ground.
pub(super) fn is_aloft(ask: &Ask<'_>) -> bool {
    let movement = &ask.state.movement;
    movement.flying() && !movement.on_ground
}

/// The room over a place that one comes down on from its height, in units.
pub(super) fn room_over(ask: &Ask<'_>) -> i32 {
    units((ask.around.ground.flies).map_or(HIGH.1, |high| high.most))
}

/// Whether it came down at `to`, on the ground or into the fluid it lives in.
pub(super) fn has_landed(ask: &Ask<'_>, to: SubBlockPos) -> bool {
    let at = ask.state.pos;
    (ask.state.movement.on_ground || ask.around.lives_in(ask.wet))
        && aside(at, to) <= NEAR
        && to.y.abs_diff(at.y) <= SUB_BLOCK_UNITS.unsigned_abs()
}

/// How far a body that goes at `vel` in a tick goes on by itself, keeping `momentum` of it at each.
fn coasts(vel: i64, momentum: i32) -> i64 {
    let whole = 1_i64 << 16;
    vel * i64::from(momentum) / (whole - i64::from(momentum)).max(1)
}

/// Whether nothing stands `sees` units before a body whose feet are at `feet`, towards `yaw`.
fn is_free(around: &Around<'_>, feet: SubBlockPos, yaw: u16, sees: i32) -> bool {
    let (x, z) = ahead(yaw, sees);
    around.moved(feet, SubBlockPos::new(x, 0, z)).is_some()
}

/// How far before it one looks that flies at `speed`, in units.
fn sees(around: &Around<'_>, speed: i32) -> i32 {
    let ticks = i32::try_from(2 * LOOKS_EVERY).unwrap_or(i32::MAX);
    (speed.saturating_mul(ticks))
        .clamp(SUB_BLOCK_UNITS / 2, 4 * SUB_BLOCK_UNITS)
        .saturating_add(around.body.half_width)
}

impl Mind {
    /// The flight it is at, or one that begins, to a place `far` units away.
    fn flight(&mut self, ask: &Ask<'_>, far: i64) -> Flight {
        if let Some(flight) = self.route.flight {
            return flight;
        }
        let at = ask.state.pos;
        let ground = if ask.state.movement.on_ground {
            at.y
        } else {
            let under = ask.around.falls(at, HIGHEST);
            // Over a fluid, from its surface up.
            under.map_or(at.y, |(feet, _)| {
                ask.around.surface_over(feet).unwrap_or(feet.y)
            })
        };
        let (least, most) = (ask.around.ground.flies).map_or(HIGH, |high| (high.least, high.most));
        let high = units(least + (most - least) * self.draws.share());
        // A short way is no reason to go high.
        let half = i32::try_from(far / 2).unwrap_or(i32::MAX);
        let flight = Flight {
            ground,
            high: high.min(half.max(SUB_BLOCK_UNITS)),
            side: None,
            to: at,
            nearest: i64::MAX,
            top: at.y,
            since: ask.now,
        };
        self.route.flight = Some(flight);
        flight
    }

    /// Flies to `to`, and down on it once it is there.
    pub(super) fn fly(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        to: SubBlockPos,
        pace: Pace,
    ) -> Goes {
        let Ask {
            around, state, now, ..
        } = *ask;
        let (at, body) = (state.pos, around.body);
        let far = aside(at, to);
        let mut flight = self.flight(ask, far);
        let left = far.saturating_add(i64::from(to.y.abs_diff(at.y)));
        if flight.is_stuck(to, (left, at.y), now) {
            return Goes::Failed;
        }
        let momentum = body.fly.momentum;
        let across = pace_of(body, pace).max(1);
        let up = top_speed(body.fly.vertical_accel, momentum).max(1);
        let near = far <= NEAR;
        if near
            && state.movement.on_ground
            && at.y > to.y.saturating_add(SUB_BLOCK_UNITS)
            && input.buttons & MoveInput::SNEAK != 0
        {
            // It came down on what is over it.
            return Goes::Failed;
        }
        let by = |up: i32| around.moved(at, SubBlockPos::new(0, up, 0));
        // Right under what it goes onto: out from there first.
        let under = at.y < to.y && far <= 2 * NEAR && by(SUB_BLOCK_UNITS).is_none();
        let cruise = flight.ground.max(to.y).saturating_add(flight.high);
        // Down from its height as steep as it can.
        let slope = far.saturating_mul(i64::from(up)) / i64::from(across);
        let wanted = i64::from(cruise).min(i64::from(to.y).saturating_add(slope));
        let off = wanted - i64::from(at.y) - coasts(i64::from(state.vel.y), momentum);
        // What it does already it goes on with until it is at its height.
        let held = |button: u8| {
            if input.buttons & button == 0 {
                LEVEL
            } else {
                0
            }
        };
        let mut climbs = off > held(MoveInput::JUMP);
        let mut sinks = if near {
            at.y >= to.y
        } else {
            -off > held(MoveInput::SNEAK)
        };
        let (x, z) = (i64::from(state.vel.x), i64::from(state.vel.z));
        let drift = coasts((x * x + z * z).isqrt(), momentum);
        let mut goes = under || far > drift + DRIFTS;
        if goes {
            let sees = sees(&around, across);
            let sees = if under {
                sees
            } else {
                sees.min(i32::try_from(far).unwrap_or(i32::MAX))
            };
            let straight = towards(at, to).unwrap_or(input.yaw);
            let free = |feet: SubBlockPos, yaw: u16| is_free(&around, feet, yaw, sees);
            let beside = flight.side;
            let beside = beside.filter(|&(yaw, until)| now < until && free(at, yaw));
            flight.side = beside;
            if let Some((yaw, _)) = beside {
                input.yaw = yaw;
            } else if !under && free(at, straight) {
                turn(input, Some(straight), OFF_COURSE);
                // Not down behind what it just came over.
                let clear = || {
                    let lower = by(-SUB_BLOCK_UNITS);
                    lower.is_some_and(|lower| free(lower, straight))
                };
                sinks = sinks && (near || clear());
            } else if at.y < cruise.saturating_add(HIGHEST) && by(SUB_BLOCK_UNITS).is_some() {
                (climbs, sinks, goes) = (true, false, false);
            } else {
                let ways = SIDES.map(|side| straight.wrapping_add_signed(side));
                let Some(yaw) = ways.into_iter().find(|&yaw| free(at, yaw)) else {
                    return Goes::Failed;
                };
                flight.side = Some((yaw, now + SIDEWAYS));
                input.yaw = yaw;
            }
        }
        input.buttons = if goes { held_for(pace) } else { MoveInput::FLY };
        if sinks {
            input.buttons |= MoveInput::SNEAK;
        } else if climbs {
            input.buttons |= MoveInput::JUMP;
        }
        self.route.flight = Some(flight);
        self.soon = LOOKS_EVERY;
        if goes {
            self.comes(far - drift, across);
        }
        Goes::On
    }

    /// Flies away from `from`.
    pub(super) fn fly_from(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        from: SubBlockPos,
        pace: Pace,
    ) -> Goes {
        let at = ask.state.pos;
        // Right over it, any way is away.
        let away = towards(from, at).unwrap_or(input.yaw);
        let by = units(FLEES_BY);
        let y = self.flight(ask, i64::from(by)).ground;
        let (x, z) = ahead(away, by);
        self.fly(
            ask,
            input,
            plus(SubBlockPos { y, ..at }, SubBlockPos::new(x, 0, z)),
            pace,
        )
    }

    /// Begins to go round beside where it is, `radius` blocks from the middle, so `high` above the ground.
    pub(super) fn begin_circle(
        &mut self,
        ask: &Ask<'_>,
        yaw: u16,
        (radius, high): (f32, Between),
        pace: Pace,
    ) -> Act {
        let left = self.draws.share() < 0.5;
        let radius = units(radius);
        let aside = if left { QUARTER } else { -QUARTER };
        let (x, z) = ahead(yaw.wrapping_add_signed(aside), radius);
        let ground = self.flight(ask, 0).ground;
        let high = units(high.least + (high.most - high.least) * self.draws.share());
        let at = SubBlockPos {
            y: ground.saturating_add(high),
            ..ask.state.pos
        };
        Act::Circles {
            middle: plus(at, SubBlockPos::new(x, 0, z)),
            radius,
            left,
            pace,
        }
    }

    /// Goes on round `middle`: to a place of the circle an eighth of it before the one it is beside.
    pub(super) fn circle(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (middle, radius, left): (SubBlockPos, i32, bool),
        pace: Pace,
    ) -> Goes {
        let out = towards(middle, ask.state.pos).unwrap_or(input.yaw);
        let on = if left { QUARTER / 2 } else { -QUARTER / 2 };
        let (x, z) = ahead(out.wrapping_add_signed(on), radius);
        self.fly(ask, input, plus(middle, SubBlockPos::new(x, 0, z)), pace)
    }

    /// Where it may come down that `fits`, on a block of `kinds`, or any without them, `within` blocks around it: the
    /// first it finds, not the nearest. It is dry there, or the fluid it lives in where it
    /// asks for that one, with nothing for `room` units over it.
    pub(super) fn landing(
        &mut self,
        ask: &Ask<'_>,
        kinds: Option<&BTreeSet<BlockType>>,
        (within, room): (f32, i32),
        fits: impl Fn(SubBlockPos) -> bool,
    ) -> Option<SubBlockPos> {
        let around = &ask.around;
        let at = ask.state.pos;
        // One that is high up looks about the ground under it.
        let under = is_aloft(ask).then(|| around.falls(at, HIGHEST)).flatten();
        let from = under.map_or(at, |(feet, _)| feet);
        let is_fit = |wet: Wet| wet == Wet::Dry || (kinds.is_some() && around.lives_in(wet));
        let is_open = |feet: SubBlockPos| {
            around.has_room(feet)
                && (around.moved(feet, SubBlockPos::new(0, room, 0))).is_some()
                && around.wet(feet).is_some_and(is_fit)
                && !around.hurts(feet)
                && !around.avoids(at, feet)
        };
        (0..PLACES_TRIED).find_map(|_| {
            let column = self.drawn_near(from, within);
            (around.floor_of(column, kinds, PLACES_ASIDE))
                // On what is lower than its cell too.
                .map(|feet| match around.falls(feet, SUB_BLOCK_UNITS / 2) {
                    Some((floor, true)) => floor,
                    _ => feet,
                })
                .filter(|&feet| is_open(feet) && fits(feet))
        })
    }

    /// One in the air that is not to fly comes down, whatever it does: on dry ground, or into a fluid that it swims in.
    /// Over anything else it goes on towards `held`, wherever it would look, until something stands before it or it finds
    /// where to come down.
    pub(super) fn comes_down(&mut self, ask: &Ask<'_>, input: &mut MoveInput, held: u16) {
        if self.doing.is_some_and(|doing| doing.act.flies()) {
            return;
        }
        let Ask {
            around, state, wet, ..
        } = *ask;
        let is_in = wet != Wet::Dry && around.goes_into(wet);
        if !is_aloft(ask) || is_in {
            if input.buttons & MoveInput::FLY != 0 {
                input.buttons = 0;
            }
            return;
        }
        let under = around.falls(state.pos, HIGHEST);
        let lands = under.is_some_and(|(feet, _)| {
            (around.wet(feet)).is_some_and(|wet| around.goes_into(wet)) && !around.hurts(feet)
        });
        if lands {
            input.buttons = MoveInput::FLY | MoveInput::SNEAK;
            return;
        }
        let land = (self.draws.share() < LOOKS_FOR_LAND)
            .then(|| self.landing(ask, None, (LAND_WITHIN, room_over(ask)), |_| true))
            .flatten();
        let to_land = land.and_then(|land| towards(state.pos, land));
        input.yaw = to_land.unwrap_or(held);
        let sees = sees(&around, pace_of(around.body, Pace::Fly));
        if !is_free(&around, state.pos, input.yaw, sees) {
            input.yaw = input.yaw.wrapping_add_signed(QUARTER);
        }
        input.buttons = held_for(Pace::Fly);
        if wet != Wet::Dry {
            input.buttons |= MoveInput::JUMP;
        }
    }
}
