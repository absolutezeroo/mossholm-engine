//! How a creature swims (ADR 0097): straight through the fluid it is in, up and down too, to a place of it or away from
//! somebody, and never out of it. No way is looked for: what stands before it is gone over, under or beside. One that lives in
//! a fluid rests in it as well, as deep as its file says ([`Mind::keeps_deep`]).

use std::collections::BTreeSet;

use game_content::creatures::{Between, Pace};
use game_protocol::MoveInput;
use game_sim::{SwimSpeeds, TICK_HZ, fluid_contact};
use game_voxel::registry::BlockType;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::steps::{FLIGHTS, Goes, OFF_COURSE, held_for, pace_of, towards, turn, units};
use super::{Ask, LOOKS_EVERY, Mind, Step};
use crate::creatures::paths::aside;
use crate::creatures::way::{Around, Wet, ahead, plus};

/// How deep one swims, in blocks, unless its file says.
const DEEP: Between = Between::new(1.0, 4.0);
/// How near a place, aside, it is there, in units: at its height, up to [`LEVEL`].
const NEAR: i64 = SUB_BLOCK_UNITS as i64 / 2;
/// How far off the height it goes to it may be before it rises or sinks, and before one at rest does, in units.
const LEVEL: i32 = SUB_BLOCK_UNITS / 8;
const LEVEL_AT_REST: i32 = SUB_BLOCK_UNITS / 6;
/// How much nearer it must come not to be stuck, in units, and how long it may not, in ticks.
const NEARER: i64 = SUB_BLOCK_UNITS as i64 / 8;
const STUCK: u64 = 3 * TICK_HZ as u64;
/// How far over the bottom it keeps its feet, in units: on it, it would walk.
const OFF_BOTTOM: i32 = SUB_BLOCK_UNITS / 4;
/// How many places are looked at for one to swim to, and how far up and down of its feet a fluid is looked for, in blocks.
const PLACES_TRIED: usize = 12;
const FLUID_ASIDE: i32 = 6;
/// How far ahead of it the place is that one that flees swims to, in blocks.
const FLEES_BY: f32 = 8.0;
/// How much higher or lower it tries to go on when something stands before it, in blocks, the nearest first.
const OVER: [i32; 6] = [1, -1, 2, -2, 3, -3];
/// The ways it tries beside what stands before it, off the one it goes, and how long it keeps to one, in ticks.
const SIDES: [i16; 6] = [5461, -5461, 10_923, -10_923, 16_384, -16_384];
const SIDEWAYS: u64 = TICK_HZ as u64 / 2;

/// A way through a fluid.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Swims {
    /// The heading it keeps to beside something, and until which tick.
    side: Option<(u16, u64)>,
    /// Where it goes, how near it came, and when.
    to: SubBlockPos,
    nearest: i64,
    since: u64,
}

impl Swims {
    /// Whether it came no nearer to `to` for too long, `far` units from it.
    fn is_stuck(&mut self, to: SubBlockPos, far: i64, now: u64) -> bool {
        if to != self.to || far + NEARER <= self.nearest {
            (self.to, self.nearest, self.since) = (to, far, now);
        }
        now.saturating_sub(self.since) >= STUCK
    }

    /// It goes on `far` units from its place: how much nearer it comes counts from here.
    fn counts_from(&mut self, far: i64, now: u64) {
        (self.nearest, self.since) = (far, now);
    }
}

/// Whether it swam to `to`.
pub(super) fn has_swum(ask: &Ask<'_>, to: SubBlockPos) -> bool {
    let at = ask.state.pos;
    aside(at, to) <= NEAR && to.y.abs_diff(at.y) <= LEVEL.unsigned_abs()
}

/// How far a body that goes at `vel` in a tick goes on by itself, keeping `momentum` of it at each, in units.
fn coasts(vel: i32, momentum: i32) -> i32 {
    let whole = 1_i64 << 16;
    let far = i64::from(vel) * i64::from(momentum) / (whole - i64::from(momentum)).max(1);
    i32::try_from(far).unwrap_or(0)
}

impl Around<'_> {
    /// How fast its body swims where its feet are at `feet`; `None` out of any fluid, or beside what is not loaded.
    fn strokes(&self, feet: SubBlockPos) -> Option<SwimSpeeds> {
        let contact = fluid_contact(self.world, self.blocks, self.body.aabb(feet))??;
        Some(SwimSpeeds::of(self.body, &contact.motion))
    }

    /// The speed its body comes to at `pace` where its feet are at `feet`, in units per tick.
    pub(super) fn speed_of(&self, feet: SubBlockPos, pace: Pace) -> i32 {
        match (pace, self.strokes(feet)) {
            (Pace::Swim, Some(speeds)) => speeds.across,
            (Pace::SwimFast, Some(speeds)) => speeds.sprint,
            _ => pace_of(self.body, pace),
        }
    }

    /// Whether a body whose feet are at `feet` goes on swimming `far` units towards `yaw`.
    fn swims_on(&self, feet: SubBlockPos, yaw: u16, far: i32) -> bool {
        let (x, z) = ahead(yaw, far);
        self.moved(feet, SubBlockPos::new(x, 0, z))
            .is_some_and(|there| self.wet(there).is_some_and(|wet| wet != Wet::Dry))
    }

    /// How deep it swims, least and most, in units.
    fn deep(&self) -> (i32, i32) {
        let deep = self.ground.deep.unwrap_or(DEEP);
        (units(deep.least), units(deep.most))
    }

    /// Where a body swims whose feet would be `share` of the way from the least to the most of its depth in a column of fluid
    /// that goes from `bottom` to `surface`, both in units; `None` where that is too shallow for it.
    pub(in crate::creatures) fn as_deep(
        &self,
        (bottom, surface): (i32, i32),
        share: f32,
    ) -> Option<i32> {
        let (least, most) = self.deep();
        // `as` saturates.
        let deep = least + ((most - least) as f32 * share) as i32;
        let lowest = bottom.saturating_add(OFF_BOTTOM);
        let highest = surface.saturating_sub(least);
        (lowest <= highest).then(|| surface.saturating_sub(deep).clamp(lowest, highest))
    }
}

impl Mind {
    /// Swims to `to`, or as near to its height as the fluid is.
    pub(super) fn swim(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        to: SubBlockPos,
        pace: Pace,
    ) -> Goes {
        let Ask {
            around, state, now, ..
        } = *ask;
        let at = state.pos;
        let Some(speeds) = around.strokes(at) else {
            // It leapt out of it, or was left on the ground.
            input.buttons = 0;
            return if state.movement.on_ground {
                Goes::Failed
            } else {
                Goes::On
            };
        };
        let (least, _) = around.deep();
        // Under the surface, however high what it goes to is.
        let highest = around
            .surface_over(at)
            .map_or(i32::MAX, |surface| surface.saturating_sub(least));
        let to = SubBlockPos {
            y: to.y.min(highest),
            ..to
        };
        let mut swims = self.route.swims.unwrap_or(Swims {
            side: None,
            to,
            nearest: i64::MAX,
            since: now,
        });
        let far = aside(at, to);
        let left = far.saturating_add(i64::from(to.y.abs_diff(at.y)));
        if swims.is_stuck(to, left, now) {
            return Goes::Failed;
        }
        let (across, momentum) = match pace {
            Pace::SwimFast => (speeds.sprint, speeds.sprint_momentum),
            _ => (speeds.across, speeds.momentum),
        };
        let off = (to.y.saturating_sub(at.y)).saturating_sub(coasts(state.vel.y, speeds.momentum));
        // What it does already it goes on with until it is at its height.
        let held = |button: u8| {
            if input.buttons & button == 0 {
                LEVEL
            } else {
                0
            }
        };
        let mut climbs = off > held(MoveInput::JUMP);
        let mut sinks = -off > held(MoveInput::SNEAK);
        let drift = {
            let (x, z) = (i64::from(state.vel.x), i64::from(state.vel.z));
            let speed = i32::try_from((x * x + z * z).isqrt()).unwrap_or(i32::MAX);
            i64::from(coasts(speed, momentum))
        };
        let mut goes = far > drift + NEAR / 2;
        if goes {
            let ticks = i32::try_from(2 * LOOKS_EVERY).unwrap_or(i32::MAX);
            let sees = (across.saturating_mul(ticks))
                .clamp(SUB_BLOCK_UNITS / 2, 3 * SUB_BLOCK_UNITS)
                .min(i32::try_from(far).unwrap_or(i32::MAX));
            let straight = towards(at, to).unwrap_or(input.yaw);
            let on = |feet: SubBlockPos, yaw: u16| around.swims_on(feet, yaw, sees);
            // Whether it goes on straight from `up` units higher, and can get there.
            let is_open = |up: i32| {
                let there = around.moved(at, SubBlockPos::new(0, up, 0));
                there.is_some_and(|there| there.y <= highest && on(there, straight))
            };
            let beside = (swims.side).filter(|&(yaw, until)| now < until && on(at, yaw));
            swims.side = beside;
            if let Some((yaw, _)) = beside {
                input.yaw = yaw;
            } else if on(at, straight) {
                turn(input, Some(straight), OFF_COURSE);
                // Not down onto what it goes over, nor up against what it goes under.
                climbs &= is_open(SUB_BLOCK_UNITS / 2);
                sinks &= is_open(-SUB_BLOCK_UNITS / 2);
            } else {
                let over = OVER.into_iter().find(|by| is_open(by * SUB_BLOCK_UNITS));
                if let Some(by) = over {
                    (climbs, sinks, goes) = (by > 0, by < 0, false);
                    // Farther from its place for as long as it rises or sinks: on its way all the same.
                    swims.counts_from(left, now);
                } else {
                    let ways = SIDES.map(|side| straight.wrapping_add_signed(side));
                    let Some(yaw) = ways.into_iter().find(|&yaw| on(at, yaw)) else {
                        return Goes::Failed;
                    };
                    swims.side = Some((yaw, now + SIDEWAYS));
                    input.yaw = yaw;
                }
            }
        }
        input.buttons = if goes { held_for(pace) } else { 0 };
        if climbs {
            input.buttons |= MoveInput::JUMP;
        } else if sinks {
            input.buttons |= MoveInput::SNEAK;
        }
        self.route.swims = Some(swims);
        self.soon = LOOKS_EVERY;
        if goes {
            self.comes(far - drift, across);
        }
        // Not what it does to get over something: that is looked at like the rest of its way.
        if (climbs && off > 0) || (sinks && off < 0) {
            let up = if climbs { speeds.up } else { speeds.down };
            let soon = self.soon;
            self.comes(i64::from(off.abs()), up);
            self.soon = self.soon.min(soon);
        }
        Goes::On
    }

    /// Swims away from `from`: straight away, or to the nearest side where it can.
    pub(super) fn swim_from(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        from: SubBlockPos,
        pace: Pace,
    ) -> Goes {
        let at = ask.state.pos;
        // Right over it, or under, any way is away.
        let away = towards(from, at).unwrap_or(input.yaw);
        let ways = FLIGHTS.map(|aside| away.wrapping_add_signed(aside));
        let open = |&yaw: &u16| ask.around.swims_on(at, yaw, 2 * SUB_BLOCK_UNITS);
        let Some(yaw) = ways.into_iter().find(open) else {
            return Goes::Failed;
        };
        let (x, z) = ahead(yaw, units(FLEES_BY));
        self.swim(ask, input, plus(at, SubBlockPos::new(x, 0, z)), pace)
    }

    /// A place of the fluid it is in that it swims straight to, `within` blocks around it, as deep as it swims, or as near under
    /// the surface when it `rises`.
    pub(super) fn place_in(
        &mut self,
        ask: &Ask<'_>,
        (within, rises): (f32, bool),
    ) -> Option<SubBlockPos> {
        let around = &ask.around;
        let at = ask.state.pos;
        let least = i64::from(units(within / 4.0));
        (0..PLACES_TRIED).find_map(|_| {
            let column = self.drawn_near(at, within);
            let share = if rises { 0.0 } else { self.draws.share() };
            let fluid = around.fluid_near(column, None, FLUID_ASIDE)?;
            let y = around.as_deep(fluid, share)?;
            let corner = SubBlockPos::from_block(column);
            let half = SUB_BLOCK_UNITS / 2;
            let to = SubBlockPos::new(corner.x + half, y, corner.z + half);
            let fits = aside(at, to) >= least && around.has_room(to) && !around.hurts(to);
            (fits && is_straight_to(around, at, to)).then_some(to)
        })
    }

    /// A place on a block of `kinds` under the fluid it is in, `within` blocks around it.
    pub(super) fn place_under(
        &mut self,
        ask: &Ask<'_>,
        kinds: &BTreeSet<BlockType>,
        within: f32,
    ) -> Option<SubBlockPos> {
        let around = &ask.around;
        let at = ask.state.pos;
        (0..2 * PLACES_TRIED).find_map(|_| {
            let column = self.drawn_near(at, within);
            let floor = around.floor_of(column, Some(kinds), 2 * FLUID_ASIDE)?;
            let to = plus(floor, SubBlockPos::new(0, OFF_BOTTOM, 0));
            let fits = around.wet(to) == Some(Wet::Swims) && around.has_room(to);
            (fits && !around.hurts(to) && is_straight_to(around, at, to)).then_some(to)
        })
    }

    /// One at home in a fluid stays as deep in it as its file says, whatever it does that is not swimming: where it rests it
    /// rises or sinks until it is, and it goes ashore as near under the surface as it swims. In how many ticks it is to look
    /// again whether it is there; `None` where it has nothing to do.
    pub(super) fn keeps_deep(&mut self, ask: &Ask<'_>, input: &mut MoveInput) -> Option<u64> {
        let around = &ask.around;
        let state = ask.state;
        let on_ground = state.movement.on_ground;
        let is_afloat = around.lives_in(ask.wet) && (ask.wet == Wet::Swims || !on_ground);
        let act = self.doing.map(|doing| doing.act);
        if !is_afloat || input.buttons & MoveInput::FLY != 0 || act.is_some_and(|act| act.swims()) {
            return None;
        }
        let speeds = around.strokes(state.pos)?;
        let surface = around.surface_over(state.pos);
        let (least, most) = around.deep();
        let highest = surface.map_or(i32::MAX, |surface| surface.saturating_sub(least));
        let goes = act.is_some_and(|act| act.moves()) || self.aside.is_under_way();
        let lowest = match surface {
            _ if goes => highest,
            Some(surface) if !self.is_at_the_bottom(ask) => surface.saturating_sub(most),
            _ => i32::MIN,
        };
        let y = state
            .pos
            .y
            .saturating_add(coasts(state.vel.y, speeds.momentum));
        let held = MoveInput::JUMP | MoveInput::SNEAK;
        let slack = if state.movement.prev_buttons & held == 0 {
            LEVEL_AT_REST
        } else {
            0
        };
        input.buttons &= !held;
        let (left, speed) = if y.saturating_sub(slack) > highest && !on_ground {
            input.buttons |= MoveInput::SNEAK;
            (y.saturating_sub(highest), speeds.down)
        } else if y.saturating_add(slack) < lowest {
            input.buttons |= MoveInput::JUMP;
            (lowest.saturating_sub(y), speeds.up)
        } else {
            return None;
        };
        let ticks = u64::try_from(left / speed.max(1)).unwrap_or(1);
        Some(ticks.clamp(1, LOOKS_EVERY))
    }

    /// Whether what it does took it to the bottom, where it stays for the time of it.
    fn is_at_the_bottom(&self, ask: &Ask<'_>) -> bool {
        let Some(doing) = self.doing else {
            return false;
        };
        let steps = ask.rules.does.get(doing.deed).map(|deed| &deed.steps[..]);
        let dives = |step: &Step| match step {
            Step::GoTo { blocks, pace, .. } => {
                pace.swims() && !ask.around.stands_in(ask.state.pos, blocks)
            }
            _ => false,
        };
        steps.is_some_and(|steps| steps.iter().any(dives))
    }
}

/// Whether nothing stands on the straight way from `at` to `to`, and all of it is in the fluid.
fn is_straight_to(around: &Around<'_>, at: SubBlockPos, to: SubBlockPos) -> bool {
    let far = aside(at, to).max(i64::from(to.y.abs_diff(at.y)));
    let steps = far / i64::from(SUB_BLOCK_UNITS) + 1;
    let part = |from: i32, to: i32, step: i64| {
        let way = i64::from(to) - i64::from(from);
        i32::try_from(i64::from(from) + way * step / steps).unwrap_or(from)
    };
    let place = |step: i64| {
        SubBlockPos::new(
            part(at.x, to.x, step),
            part(at.y, to.y, step),
            part(at.z, to.z, step),
        )
    };
    (1..=steps).all(|step| {
        let there = place(step);
        around.has_room(there) && around.wet(there).is_some_and(|wet| wet != Wet::Dry)
    })
}
