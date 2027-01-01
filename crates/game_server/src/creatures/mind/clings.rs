//! How a creature holds on to blocks (ADR 0097): it goes to the foot of one and climbs its side, or flies to it or under it,
//! goes over what it holds on to, and stays there for as long as what it does is done in place ([`Mind::keeps_hold`]).
//!
//! No way is looked for over the sides of blocks: up a side is straight up, and one that goes over them stops where
//! they end.

use std::collections::BTreeSet;

use game_content::creatures::{Between, Clings, Pace};
use game_protocol::MoveInput;
use game_sim::{CLING_REACH, Collide, Modes, faced_side, move_aabb};
use game_voxel::registry::BlockType;
use game_voxel::{BlockPos, SUB_BLOCK_UNITS, SubBlockPos};

use super::steps::{Act, Begun, Goes, is_in_the_air, pace_of, takes, units};
use super::{Ask, LOOKS_EVERY, Mind};
use crate::creatures::paths::{Goal, aside};
use crate::creatures::way::{Around, Wet, ahead, plus};

/// The headings of the four sides, half a turn and a quarter of one.
const SIDES: [u16; 4] = [0, 1 << 14, 1 << 15, 3 << 14];
const HALF: u16 = 1 << 15;
const QUARTER: u16 = 1 << 14;
/// How near the foot of a side one takes hold of it, in units, and how far off one may be that leaps at it.
const FOOT: i64 = SUB_BLOCK_UNITS as i64 * 3 / 8;
const LEAPS: i64 = SUB_BLOCK_UNITS as i64;
/// How near where it is to hold on one that flies there goes at the block itself, aside and up or down, in units.
const NEAR: i64 = SUB_BLOCK_UNITS as i64 / 2;
const NEAR_UP: u32 = SUB_BLOCK_UNITS.unsigned_abs() * 3 / 2;
/// How many places one that flies looks at, beside blocks and under them.
const PLACES_TRIED: usize = 96;
const UNDER_TRIED: usize = 24;
/// How far down the ground is looked for under one in the air, in units.
const DEEP: i32 = 32 * SUB_BLOCK_UNITS;
/// How many ways are looked at for one over what it holds on to.
const WAYS_TRIED: usize = 6;

/// Where one holds on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Perch {
    /// Its feet there.
    feet: SubBlockPos,
    /// The heading of the side it holds; `None`: it is under a block.
    side: Option<u16>,
}

impl Perch {
    /// The step toward what it holds on to.
    fn toward(self) -> SubBlockPos {
        self.side.map_or(UP, side)
    }
}

/// The way one goes over what it holds on to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Crawl {
    Up,
    Down,
    Left,
    Right,
    /// Under it, on this heading.
    Under(u16),
}

/// A step of one, up.
const UP: SubBlockPos = SubBlockPos::new(0, 1, 0);

/// A step of one toward the side that one of this heading holds on to.
const fn side(yaw: u16) -> SubBlockPos {
    let (x, z) = faced_side(yaw);
    SubBlockPos::new(x, 0, z)
}

fn times(step: SubBlockPos, by: i32) -> SubBlockPos {
    SubBlockPos::new(
        step.x.saturating_mul(by),
        step.y.saturating_mul(by),
        step.z.saturating_mul(by),
    )
}

impl Around<'_> {
    /// Whether a body whose feet are at `feet` has something to hold on to `toward` there.
    fn holds(&self, feet: SubBlockPos, toward: SubBlockPos) -> bool {
        self.moved(feet, times(toward, CLING_REACH)).is_none()
    }

    /// `feet` brought against what is at most a block away `toward` there, if something is.
    fn brought_against(&self, feet: SubBlockPos, toward: SubBlockPos) -> Option<SubBlockPos> {
        let by = times(toward, SUB_BLOCK_UNITS);
        let aabb = self.body.aabb(feet);
        let went = move_aabb(self.world, self.blocks, aabb, by, Collide::Blocks);
        let stopped = went.hit_x || went.hit_y || went.hit_z;
        (stopped && !went.frozen).then(|| plus(feet, went.moved))
    }

    /// Whether a body at `feet` holds on to a block of `kinds`, `toward` there.
    fn is_held_by(
        &self,
        feet: SubBlockPos,
        toward: SubBlockPos,
        kinds: &BTreeSet<BlockType>,
    ) -> bool {
        let (half, tall) = (self.body.half_width, self.body.height);
        let middle = plus(feet, SubBlockPos::new(0, tall / 2, 0));
        let out = if toward.y == 0 { half } else { tall / 2 };
        let there = plus(middle, times(toward, out.saturating_add(CLING_REACH)));
        self.is_of(there.block(), kinds).is_some()
    }

    /// The side of blocks of `kinds` that a body at `foot`, in the middle of its cell, climbs the highest, up to `most`
    /// blocks: its heading, where the feet are against it, and how many blocks up it goes, one at least.
    fn climbs_from(
        &self,
        foot: SubBlockPos,
        kinds: &BTreeSet<BlockType>,
        most: i32,
    ) -> Option<(u16, SubBlockPos, i32)> {
        let at = foot.block();
        let up_side = |yaw: u16| {
            let (x, z) = faced_side(yaw);
            let is_there = |up: i32| {
                let cell = BlockPos::new(at.x + x, at.y.saturating_add(up), at.z + z);
                self.is_of(cell, kinds).is_some()
            };
            // The cell over its foot first: that is nearly always none of them.
            if !is_there(1) {
                return None;
            }
            let from = self.brought_against(foot, side(yaw))?;
            let (mut feet, mut high) = (from, 0);
            while high < most && is_there(high + 1) {
                let Some(next) = self.moved(feet, times(UP, SUB_BLOCK_UNITS)) else {
                    break;
                };
                (feet, high) = (next, high + 1);
            }
            (high > 0).then_some((yaw, from, high))
        };
        (SIDES.into_iter().filter_map(up_side)).max_by_key(|(_, _, high)| *high)
    }

    /// Where a body hangs under the first block over `floor`, if it is one of `kinds` from `least` to `most` blocks above it,
    /// with a block of room under it.
    fn hangs_over(
        &self,
        floor: BlockPos,
        kinds: &BTreeSet<BlockType>,
        (least, most): (i32, i32),
    ) -> Option<SubBlockPos> {
        let over = |up: i32| BlockPos::new(floor.x, floor.y.saturating_add(up), floor.z);
        let up = (0..=most).find(|&up| self.solid_at(over(up)).is_some())?;
        if up < least.max(1) || self.is_of(over(up), kinds).is_none() {
            return None;
        }
        let corner = SubBlockPos::from_block(over(up - 1));
        let half = SUB_BLOCK_UNITS / 2;
        let under = SubBlockPos::new(corner.x + half, corner.y, corner.z + half);
        self.brought_against(under, UP)
            .filter(|&feet| self.moved(feet, times(UP, -SUB_BLOCK_UNITS)).is_some())
    }

    /// Whether a body at `feet` that holds on `toward` there still does once it went `by`.
    fn goes_on(&self, feet: SubBlockPos, by: SubBlockPos, toward: SubBlockPos) -> bool {
        (self.moved(feet, by)).is_some_and(|there| self.holds(there, toward))
    }
}

/// Which way `way` is for one that holds the side of the heading `yaw`, as a step of one; its own for one under a block.
fn step_of(way: Crawl, yaw: u16) -> SubBlockPos {
    let (x, z) = faced_side(yaw);
    match way {
        Crawl::Up => UP,
        Crawl::Down => times(UP, -1),
        // The right of (x, z) is (-z, x).
        Crawl::Right => SubBlockPos::new(-z, 0, x),
        Crawl::Left => SubBlockPos::new(z, 0, -x),
        Crawl::Under(_) => SubBlockPos::new(0, 0, 0),
    }
}

impl Mind {
    /// Begins to go where it holds on to a block of `kinds`, `within` blocks around it.
    pub(super) fn begin_perch(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (kinds, within): (&BTreeSet<BlockType>, f32),
        (clings, up): (Clings, Between),
        pace: Pace,
    ) -> Begun {
        let (around, at) = (&ask.around, ask.state.pos);
        let movement = &ask.state.movement;
        if movement.clinging() {
            let is_under = movement.under();
            let toward = if is_under { UP } else { side(input.yaw) };
            let is_so = is_under == (clings == Clings::Under);
            if is_so && around.is_held_by(at, toward, kinds) {
                return Begun::Done;
            }
            if !pace.flies() {
                // It comes down first.
                return Begun::Failed;
            }
        }
        let high = units(up.least + (up.most - up.least) * self.draws.share());
        // `as` saturates.
        let blocks = (up.least.ceil() as i32, up.most.ceil() as i32);
        let found = if pace.flies() {
            self.perch_in_the_air(ask, (kinds, within), clings, (blocks, high))
        } else {
            let climbs = |foot: SubBlockPos| {
                (around.climbs_from(foot, kinds, blocks.1)).filter(|(_, _, high)| *high >= blocks.0)
            };
            let foot = self.place_of(ask, None, (within, pace), |foot| climbs(foot).is_some());
            foot.and_then(|foot| {
                let (yaw, from, most) = climbs(foot)?;
                let high = high.min(units(most as f32));
                let feet = plus(from, SubBlockPos::new(0, high, 0));
                let side = Some(yaw);
                Some((Perch { feet, side }, foot))
            })
        };
        let Some((perch, foot)) = found else {
            return Begun::Failed;
        };
        let far = i32::try_from(aside(at, foot)).unwrap_or(i32::MAX);
        let climb = perch.feet.y.abs_diff(foot.y) / climbs_at(ask, pace).unsigned_abs();
        let until = ask.now + takes(ask, far, pace) + 2 * u64::from(climb);
        match self.perch(ask, input, (perch, foot), pace) {
            Goes::On => Begun::Acts(Act::Perches { perch, foot, pace }, until),
            Goes::Done => Begun::Done,
            Goes::Failed => Begun::Failed,
        }
    }

    /// A place where one that flies holds on, so many `blocks` above the ground, about `high` units for a side: the first
    /// it finds, twice, as it has no foot.
    fn perch_in_the_air(
        &mut self,
        ask: &Ask<'_>,
        (kinds, within): (&BTreeSet<BlockType>, f32),
        clings: Clings,
        ((least, most), high): ((i32, i32), i32),
    ) -> Option<(Perch, SubBlockPos)> {
        let around = &ask.around;
        let at = ask.state.pos;
        let under = if ask.state.movement.on_ground {
            None
        } else {
            around.falls(at, DEEP)
        };
        let from = under.map_or(at, |(feet, _)| feet);
        let feet = match clings {
            Clings::Under => (0..UNDER_TRIED).find_map(|_| {
                let floor = self.drawn_near(from, within);
                let feet = around.hangs_over(floor, kinds, (least, most))?;
                (around.wet(feet) == Some(Wet::Dry)).then_some((feet, None))
            }),
            Clings::Side => (0..PLACES_TRIED).find_map(|_| {
                let cell = self.drawn_near(plus(from, SubBlockPos::new(0, high, 0)), within);
                let corner = SubBlockPos::from_block(cell);
                let half = SUB_BLOCK_UNITS / 2;
                let beside = SubBlockPos::new(corner.x + half, corner.y, corner.z + half);
                SIDES.into_iter().find_map(|yaw| {
                    let (x, z) = faced_side(yaw);
                    // From its own side of the block: it does not go round it.
                    let (to_x, to_z) =
                        (beside.x.saturating_sub(at.x), beside.z.saturating_sub(at.z));
                    let faces =
                        i64::from(to_x) * i64::from(x) + i64::from(to_z) * i64::from(z) >= 0;
                    let block = BlockPos::new(cell.x + x, cell.y, cell.z + z);
                    if !faces || around.is_of(block, kinds).is_none() || !around.has_room(beside) {
                        return None;
                    }
                    let feet = around.brought_against(beside, side(yaw))?;
                    (around.wet(feet) == Some(Wet::Dry)).then_some((feet, Some(yaw)))
                })
            }),
        };
        let (feet, side) = feet?;
        Some((Perch { feet, side }, feet))
    }

    /// Goes on to `perch`, by its `foot` unless it flies.
    pub(super) fn perch(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (perch, foot): (Perch, SubBlockPos),
        pace: Pace,
    ) -> Goes {
        let Ask {
            around, state, now, ..
        } = *ask;
        let (at, movement) = (state.pos, &state.movement);
        let off = perch.feet.y.saturating_sub(at.y);
        let is_near = aside(at, perch.feet) <= NEAR && off.unsigned_abs() <= NEAR_UP;
        if movement.clinging() && (is_near || !pace.flies()) {
            return self.climb_to(ask, input, perch, pace);
        }
        if pace.flies() {
            if !is_near {
                input.modes &= !MoveInput::CLING;
                // To under what it hangs from, with room over it to come there; up from there alone.
                let under = perch.side.map_or(-SUB_BLOCK_UNITS, |_| 0);
                let to = plus(perch.feet, SubBlockPos::new(0, under, 0));
                return self.fly(ask, input, to, pace);
            }
            // Against the block, then it folds its wings.
            self.soon = 1;
            input.yaw = perch.side.unwrap_or(input.yaw);
            if around.holds(at, perch.toward()) {
                input.modes |= MoveInput::CLING;
                input.buttons = 0;
            } else {
                let key = perch.side.map_or(MoveInput::JUMP, |_| MoveInput::FORWARD);
                input.buttons = MoveInput::FLY | key;
            }
            return Goes::On;
        }
        let leaps = is_in_the_air(ask) && aside(at, perch.feet) <= LEAPS;
        let level = foot.y.abs_diff(at.y) <= NEAR_UP;
        let is_at_foot = aside(at, foot) <= FOOT && level;
        if !leaps && !is_at_foot {
            // One that missed its leap takes hold of no step on its way back.
            input.modes &= !MoveInput::CLING;
            let near = SUB_BLOCK_UNITS / 4;
            return self.head(ask, input, (Goal::Near { at: foot, near }, foot), pace);
        }
        // It leaps at it, or walks until it touches it.
        let far = aside(at, perch.feet) + i64::from(off.abs());
        if self.route.is_stuck(perch.feet, far, now) {
            return Goes::Failed;
        }
        input.yaw = perch.side.unwrap_or(input.yaw);
        input.modes |= MoveInput::CLING;
        input.buttons = MoveInput::FORWARD | MoveInput::JUMP;
        self.soon = 1;
        Goes::On
    }

    /// Goes up, or down, the side it holds on to until it is as high as `perch`, or can go no farther.
    fn climb_to(&mut self, ask: &Ask<'_>, input: &mut MoveInput, perch: Perch, pace: Pace) -> Goes {
        let state = ask.state;
        input.buttons = 0;
        input.modes |= MoveInput::CLING;
        let Some(yaw) = perch.side.filter(|_| !state.movement.under()) else {
            return Goes::Done;
        };
        input.yaw = yaw;
        let off = perch.feet.y.saturating_sub(state.pos.y);
        let speed = climbs_at(ask, pace);
        let left = i64::from(off.abs());
        if pace.flies() || off.abs() <= speed || self.route.is_stuck(perch.feet, left, ask.now) {
            return Goes::Done;
        }
        input.buttons = if off > 0 {
            MoveInput::JUMP
        } else {
            MoveInput::SNEAK
        };
        if pace == Pace::Run {
            input.buttons |= MoveInput::SPRINT;
        }
        self.comes(left, speed);
        Goes::On
    }

    /// Begins to go over what it holds on to, `within` blocks at most.
    pub(super) fn begin_crawl(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        within: f32,
    ) -> Begun {
        let (around, state) = (&ask.around, ask.state);
        if !state.movement.clinging() {
            return Begun::Failed;
        }
        let (at, sees) = (state.pos, sees(ask));
        let way = (0..WAYS_TRIED).find_map(|_| {
            if state.movement.under() {
                let yaw = self.draws.yaw();
                let (x, z) = ahead(yaw, sees);
                let by = SubBlockPos::new(x, 0, z);
                return around.goes_on(at, by, UP).then_some(Crawl::Under(yaw));
            }
            let ways = [Crawl::Up, Crawl::Down, Crawl::Left, Crawl::Right];
            let drawn = usize::try_from(self.draws.below(4)).unwrap_or(0);
            let way = *ways.get(drawn)?;
            let by = times(step_of(way, input.yaw), sees);
            let turns = way == Crawl::Up && around.holds(at, UP);
            (turns || around.goes_on(at, by, side(input.yaw))).then_some(way)
        });
        let Some(mut way) = way else {
            return Begun::Failed;
        };
        // No shorter than a third of it.
        let far = units(within * (1.0 + 2.0 * self.draws.share()) / 3.0);
        let speed = pace_of(around.body, Pace::Climb).max(1);
        let until = ask.now + u64::from(far.unsigned_abs() / speed.unsigned_abs()).max(1);
        match self.crawl(ask, input, &mut way) {
            Goes::On => Begun::Acts(Act::Crawls(way), until),
            Goes::Done => Begun::Done,
            Goes::Failed => Begun::Failed,
        }
    }

    /// Goes on over what it holds on to: from a side to what is over it, from under a block to the side that stands before it, and
    /// no farther than where they end.
    pub(super) fn crawl(&mut self, ask: &Ask<'_>, input: &mut MoveInput, way: &mut Crawl) -> Goes {
        let (around, at) = (&ask.around, ask.state.pos);
        let movement = &ask.state.movement;
        if !movement.clinging() {
            // It came down on the ground, or what held it is gone.
            return Goes::Done;
        }
        input.modes |= MoveInput::CLING;
        input.buttons = 0;
        self.soon = LOOKS_EVERY;
        let sees = sees(ask);
        if !movement.under() {
            let by = times(step_of(*way, input.yaw), sees);
            let there = around.moved(at, by);
            if there.is_some_and(|there| !around.holds(there, side(input.yaw))) {
                return Goes::Done;
            }
            let key = match *way {
                Crawl::Up if there.is_none() && around.holds(at, UP) => {
                    // Something is over it: under it, away from the side.
                    let away = input.yaw.wrapping_add(HALF);
                    let (x, z) = ahead(away, sees);
                    if !around.goes_on(at, SubBlockPos::new(x, 0, z), UP) {
                        return Goes::Done;
                    }
                    input.yaw = away;
                    *way = Crawl::Under(away);
                    MoveInput::FORWARD
                }
                Crawl::Up => MoveInput::JUMP,
                // The ground, or another side: it stays on this one.
                Crawl::Down | Crawl::Left | Crawl::Right if there.is_none() => return Goes::Done,
                Crawl::Down => MoveInput::SNEAK,
                Crawl::Left => MoveInput::LEFT,
                Crawl::Right => MoveInput::RIGHT,
                // It took the side as it came to it.
                Crawl::Under(_) => {
                    *way = Crawl::Down;
                    MoveInput::SNEAK
                }
            };
            input.buttons = key;
            return Goes::On;
        }
        let yaw = match *way {
            Crawl::Under(yaw) => yaw,
            _ => input.yaw,
        };
        *way = Crawl::Under(yaw);
        let (x, z) = ahead(yaw, sees);
        let Some(there) = around.moved(at, SubBlockPos::new(x, 0, z)) else {
            // A side stands before it: straight at it, then down it.
            input.yaw = yaw.wrapping_add(QUARTER / 2) & !(QUARTER - 1);
            *way = Crawl::Under(input.yaw);
            input.buttons = if around.holds(at, side(input.yaw)) {
                MoveInput::SNEAK
            } else {
                MoveInput::FORWARD
            };
            self.soon = 1;
            return Goes::On;
        };
        if !around.holds(there, UP) {
            return Goes::Done;
        }
        input.yaw = yaw;
        input.buttons = MoveInput::FORWARD;
        Goes::On
    }

    /// One that holds on goes on doing so while what it does is done in place, turned to the side it holds as `held` was.
    /// For anything else it comes down first: down the side, or, under a block or in a fluid, by letting go. One that flies lets
    /// go too.
    pub(super) fn keeps_hold(&mut self, ask: &Ask<'_>, input: &mut MoveInput, held: u16) {
        let act = self.doing.map(|doing| doing.act);
        if act.is_some_and(|act| act.holds_on()) {
            return;
        }
        let movement = &ask.state.movement;
        let stays = act.is_some_and(|act| !act.moves());
        let swims_off = ask.wet == Wet::Swims && !stays;
        if !movement.clinging() || swims_off || act.is_some_and(|act| act.flies()) {
            input.modes &= !MoveInput::CLING;
            return;
        }
        if movement.under() && !stays {
            input.modes &= !MoveInput::CLING;
            let flies = ask.around.body.can.has(Modes::FLY);
            input.buttons = if flies { MoveInput::FLY } else { 0 };
            return;
        }
        input.modes |= MoveInput::CLING;
        if !movement.under() {
            input.yaw = held;
        }
        input.buttons = if stays {
            0
        } else {
            MoveInput::SNEAK | (input.buttons & MoveInput::SPRINT)
        };
    }
}

/// How fast one goes up a side that comes to it at `pace`, in units per tick.
fn climbs_at(ask: &Ask<'_>, pace: Pace) -> i32 {
    let cling = &ask.around.body.cling;
    let speed = if pace == Pace::Run {
        cling.sprint
    } else {
        cling.speed
    };
    speed.max(1)
}

/// How far ahead of it one looks that goes over a block, in units: until it looks again, and as long after.
fn sees(ask: &Ask<'_>) -> i32 {
    let speed = pace_of(ask.around.body, Pace::Climb);
    let ticks = i32::try_from(2 * LOOKS_EVERY).unwrap_or(i32::MAX);
    (speed.saturating_mul(ticks)).clamp(SUB_BLOCK_UNITS / 8, SUB_BLOCK_UNITS)
}
