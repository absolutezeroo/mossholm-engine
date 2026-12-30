//! What lasts on a player's body (ADR 0086): the statuses it has ([`Statuses`]), each with the tick it
//! ends at, what it changes of the way the body moves ([`BodyChange`]) and of what its hands do
//! ([`HandsChange`]). The server sets them; they are replicated and predicted, so that a client moves and
//! mines as the server does up to the very tick one ends.
//!
//! What a status changes comes with it, so a client needs none of the packs' `rules/statuses/` files. What it
//! does to gauges is the server's.

use bevy::prelude::*;
use game_content::modes::MAX_MORE_REACH;
use game_protocol::{BoundedList, ContentName};
use game_voxel::SUB_BLOCK_UNITS;
use serde::{Deserialize, Serialize};

use crate::physics::body::{Bodies, BodyMotion, BodyState, Modes};
use crate::physics::derive::MAX_BODY_SWEEP;
use crate::{TICK_HZ, Tick};

/// The most statuses a player has at once.
pub const MAX_STATUSES: usize = 32;

/// The most ticks a status may still last: half of what a [`Tick`] counts, past which it would be over.
pub const MAX_STATUS_TICKS: u32 = i32::MAX as u32;

/// The most a body keeps of a value, all statuses together, in percent: five times.
const MOST: i32 = 500;

/// The least gravity statuses leave a body, in units a tick each tick, or its own when that is less:
/// under it a fall never speeds up ([`BodyMotion`]'s own files are refused then), and a body that lands
/// would bounce for ever.
const LEAST_GRAVITY: i32 = 10;

/// The least speed statuses leave hands that mine, in percent of their own: ten times as long, never for
/// ever.
const LEAST_MINING: i32 = 10;

/// The least speed statuses leave hands that strike, likewise.
const LEAST_RECOVERY: i32 = 10;

/// The least speed statuses leave a glider that comes down, in percent of its body's own: it always does.
const LEAST_GLIDE_FALL: i32 = 10;

/// The statuses of a player, in the order it got them.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Statuses(pub BoundedList<Status, MAX_STATUSES>);

/// A status on a player.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Status {
    /// `pack:name`.
    pub name: ContentName,
    /// How many times it counts, from 1.
    pub times: u8,
    /// The first tick it is over at; `None`: something else ends it.
    pub until: Option<u32>,
    /// What it changes of the body, all its times together.
    pub body: BodyChange,
    /// What it changes of the hands, all its times together.
    pub hands: HandsChange,
}

impl Status {
    /// How many ticks it lasts from `now` on, 0 once it is over; `None` when only something else ends it.
    #[must_use]
    pub const fn left(&self, now: Tick) -> Option<u32> {
        let Some(until) = self.until else {
            return None;
        };
        let left = until.wrapping_sub(now.0);
        Some(if left > MAX_STATUS_TICKS { 0 } else { left })
    }

    /// Whether it still holds in the tick `now`.
    #[must_use]
    pub const fn holds(&self, now: Tick) -> bool {
        !matches!(self.left(now), Some(0))
    }
}

impl Statuses {
    pub fn iter(&self) -> std::slice::Iter<'_, Status> {
        self.0.as_slice().iter()
    }

    /// What those that hold in the tick `now` change of the body, together.
    #[must_use]
    pub fn body(&self, now: Tick) -> BodyChange {
        self.iter()
            .filter(|status| status.holds(now))
            .fold(BodyChange::default(), |all, status| all.and(status.body))
    }

    /// Whether one of those that hold in the tick `now` lets the body fly, whatever the server grants its
    /// player. What another keeps it from doing is not asked: it ends, and the flight goes on.
    #[must_use]
    pub fn lend_flight(&self, now: Tick) -> bool {
        self.body(now).can & BodyChange::CAN_FLY != 0
    }

    /// What those that hold in the tick `now` change of the hands, together.
    #[must_use]
    pub fn hands(&self, now: Tick) -> HandsChange {
        self.iter()
            .filter(|status| status.holds(now))
            .fold(HandsChange::default(), |all, status| all.and(status.hands))
    }
}

/// What the statuses of a player, when it has some, change of its hands in the tick `now`.
#[must_use]
pub fn hands_of(statuses: Option<&Statuses>, now: Tick) -> HandsChange {
    statuses.map_or_else(HandsChange::default, |statuses| statuses.hands(now))
}

/// The body of a player whose [`BodyState`] and [`Statuses`] are these, changed as they say in the tick
/// `now`: what [`MoveAbilities::within`](crate::MoveAbilities::within) is asked of. Standing, whatever its
/// posture.
#[must_use]
pub fn body_with(
    bodies: &Bodies,
    state: Option<&BodyState>,
    statuses: Option<&Statuses>,
    now: Tick,
) -> BodyMotion {
    let own = bodies.motion(state);
    statuses.map_or(*own, |statuses| statuses.body(now).on(own))
}

/// How what the hands do is changed.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct HandsChange {
    /// How fast they mine, in percent more, under 0 for less.
    pub mine: i16,
    /// How much further they reach, in 1/4096 of a block, under 0 for less.
    pub reach: i32,
    /// How fast their blows follow one another, in percent more, under 0 for less (protocol v74).
    pub recover: i16,
}

impl HandsChange {
    /// This and `other`, added up.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self {
            mine: self.mine.saturating_add(other.mine),
            reach: self.reach.saturating_add(other.reach),
            recover: self.recover.saturating_add(other.recover),
        }
    }

    /// This, `times` over.
    #[must_use]
    pub fn times(self, times: u8) -> Self {
        Self {
            mine: self.mine.saturating_mul(i16::from(times)),
            reach: self.reach.saturating_mul(i32::from(times)),
            recover: self.recover.saturating_mul(i16::from(times)),
        }
    }

    /// How long what takes `ticks` to mine takes these hands: rounded up, so that what takes time always
    /// does.
    #[must_use]
    pub fn mining(self, ticks: u32) -> u32 {
        slowed(ticks, self.speed())
    }

    /// How long what takes `ticks` of a blow takes these hands, before it lands as before the next one: rounded
    /// up, so that what comes first still does.
    #[must_use]
    pub fn striking(self, ticks: u32) -> u32 {
        let speed = (100 + i32::from(self.recover)).clamp(LEAST_RECOVERY, MOST);
        slowed(ticks, speed.unsigned_abs())
    }

    /// How fast these hands mine, in percent of ordinary ones: never none.
    #[must_use]
    pub fn speed(self) -> u32 {
        let speed = (100 + i32::from(self.mine)).clamp(LEAST_MINING, MOST);
        speed.unsigned_abs()
    }

    /// `body` with these hands: it reaches a block at least, or as far as it did when that is less, and
    /// never further past its own reach than a mode may give.
    #[must_use]
    pub fn on(self, body: BodyMotion) -> BodyMotion {
        let reach = (body.reach).saturating_add(self.reach.min(MAX_MORE_REACH));
        BodyMotion {
            reach: reach.max(SUB_BLOCK_UNITS.min(body.reach)),
            ..body
        }
    }
}

/// How long what takes `ticks` takes at `speed` percent, which is never none: rounded up.
fn slowed(ticks: u32, speed: u32) -> u32 {
    let took = (u64::from(ticks) * 100).div_ceil(u64::from(speed.max(1)));
    u32::try_from(took).unwrap_or(u32::MAX)
}

/// How the way a body moves is changed, each in percent more, under 0 for less.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct BodyChange {
    /// Its speed on foot, however it goes, and in the air.
    pub walk: i16,
    /// Its speed while it sprints, on top of `walk`.
    pub sprint: i16,
    /// How high it jumps.
    pub jump: i16,
    /// Never so little that it does not come down.
    pub gravity: i16,
    pub climb: i16,
    pub swim: i16,
    /// Its speed in flight: only less, whatever it says, as only the server's grant makes it faster.
    pub fly: i16,
    /// What it may not do, a bit each: [`Self::NO_SPRINT`] and those after it.
    pub cannot: u8,
    /// Its speed across as it glides (protocol v65).
    pub glide: i16,
    /// How fast it comes down as it glides, never so little that it does not.
    pub glide_fall: i16,
    /// What it may do that it could not, a bit each: [`Self::CAN_FLY`] and [`Self::CAN_GLIDE`]. What it
    /// may not do wins.
    pub can: u8,
}

impl BodyChange {
    pub const NO_SPRINT: u8 = 1;
    pub const NO_SNEAK: u8 = 1 << 1;
    pub const NO_JUMP: u8 = 1 << 2;
    pub const NO_CLIMB: u8 = 1 << 3;
    pub const NO_SWIM: u8 = 1 << 4;
    pub const NO_FLY: u8 = 1 << 5;
    pub const NO_GLIDE: u8 = 1 << 6;
    /// It flies without the server's grant, at the base speed at most and never through blocks.
    pub const CAN_FLY: u8 = 1;
    pub const CAN_GLIDE: u8 = 1 << 1;

    /// This and `other`, added up.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self {
            walk: self.walk.saturating_add(other.walk),
            sprint: self.sprint.saturating_add(other.sprint),
            jump: self.jump.saturating_add(other.jump),
            gravity: self.gravity.saturating_add(other.gravity),
            climb: self.climb.saturating_add(other.climb),
            swim: self.swim.saturating_add(other.swim),
            fly: self.fly.saturating_add(other.fly),
            cannot: self.cannot | other.cannot,
            glide: self.glide.saturating_add(other.glide),
            glide_fall: self.glide_fall.saturating_add(other.glide_fall),
            can: self.can | other.can,
        }
    }

    /// This, `times` over.
    #[must_use]
    pub fn times(self, times: u8) -> Self {
        let by = i16::from(times);
        Self {
            walk: self.walk.saturating_mul(by),
            sprint: self.sprint.saturating_mul(by),
            jump: self.jump.saturating_mul(by),
            gravity: self.gravity.saturating_mul(by),
            climb: self.climb.saturating_mul(by),
            swim: self.swim.saturating_mul(by),
            fly: self.fly.saturating_mul(by),
            cannot: self.cannot,
            glide: self.glide.saturating_mul(by),
            glide_fall: self.glide_fall.saturating_mul(by),
            can: self.can,
        }
    }

    /// Whether it changes the way a body flies.
    pub(crate) const fn changes_flight(self) -> bool {
        self.fly != 0 || self.cannot & Self::NO_FLY != 0
    }

    /// This, but for what it does to a flight.
    pub(crate) const fn without_flight(self) -> Self {
        Self {
            fly: 0,
            cannot: self.cannot & !Self::NO_FLY,
            ..self
        }
    }

    /// What `body` does once changed so. One that would then go too fast for its moves to be followed
    /// through the blocks ([`MAX_BODY_SWEEP`]) is only slowed, never sped up.
    #[must_use]
    pub fn on(self, body: &BodyMotion) -> BodyMotion {
        let changed = self.scaled(body, MOST);
        if changed.worst_sweep() <= MAX_BODY_SWEEP {
            changed
        } else {
            self.scaled(body, 100)
        }
    }

    /// `body` with each value at most `most` percent of its own.
    fn scaled(self, body: &BodyMotion, most: i32) -> BodyMotion {
        // Not `clamp`, for a reader who would change the bounds: these are in order.
        let share = |percent: i16| (100 + i32::from(percent)).min(most).max(0);
        let walk = share(self.walk);
        let sprint = (walk * share(self.sprint) / 100).min(most);
        let (jump, gravity) = (share(self.jump), share(self.gravity));
        let (climb, swim) = (share(self.climb), share(self.swim));
        let fly = share(self.fly.min(0));
        let mut next = *body;
        for value in [
            &mut next.walk.accel,
            &mut next.walk.sneak_accel,
            &mut next.air.accel,
            &mut next.air.sneak_accel,
        ] {
            *value = part(*value, walk);
        }
        for value in [
            &mut next.walk.sprint_accel,
            &mut next.air.sprint_accel,
            &mut next.jump.sprint_boost,
        ] {
            *value = part(*value, sprint);
        }
        // What a body on foot is held to where something slows it, walking or not: never under its walk.
        next.walk.sprint_speed = part(next.walk.sprint_speed, walk.max(sprint));
        for value in [&mut next.jump.velocity, &mut next.jump.release] {
            *value = to_jump(*value, jump);
        }
        for value in [&mut next.fall.gravity, &mut next.fall.falling] {
            *value = part(*value, gravity).max(LEAST_GRAVITY.min(*value));
        }
        for value in [
            &mut next.climb.up,
            &mut next.climb.down,
            &mut next.climb.sideways,
            &mut next.climb.sneak_down,
        ] {
            *value = part_of_share(*value, climb);
        }
        for value in [&mut next.cling.speed, &mut next.cling.sprint] {
            *value = part(*value, climb);
        }
        for value in [
            &mut next.swim.speed,
            &mut next.swim.sprint,
            &mut next.swim.rise,
        ] {
            *value = part_of_share(*value, swim);
        }
        for value in [
            &mut next.fly.accel,
            &mut next.fly.sprint_accel,
            &mut next.fly.vertical_accel,
        ] {
            *value = part(*value, fly);
        }
        next.glide.accel = part(next.glide.accel, share(self.glide));
        let falls = share(self.glide_fall).max(LEAST_GLIDE_FALL);
        next.glide.fall = part(next.glide.fall, falls).max(1);
        for (bit, mode) in [(Self::CAN_FLY, Modes::FLY), (Self::CAN_GLIDE, Modes::GLIDE)] {
            if self.can & bit != 0 {
                next.lent = next.lent.with(mode);
            }
        }
        for (bit, mode) in [
            (Self::NO_SPRINT, Modes::SPRINT),
            (Self::NO_SNEAK, Modes::SNEAK),
            (Self::NO_JUMP, Modes::JUMP),
            (Self::NO_CLIMB, Modes::CLIMB),
            (Self::NO_CLIMB, Modes::CLING),
            (Self::NO_SWIM, Modes::SWIM),
            (Self::NO_FLY, Modes::FLY),
            (Self::NO_GLIDE, Modes::GLIDE),
        ] {
            if self.cannot & bit != 0 {
                next.can = next.can.without(mode);
            }
        }
        next
    }
}

/// `percent` hundredths of `value`, towards 0.
fn part(value: i32, percent: i32) -> i32 {
    i32::try_from(i64::from(value) * i64::from(percent) / 100).unwrap_or(i32::MAX)
}

/// The same of a share in thousandths.
fn part_of_share(share: u16, percent: i32) -> u16 {
    u16::try_from(part(i32::from(share), percent)).unwrap_or(u16::MAX)
}

/// The upward velocity that rises to `percent` hundredths of the height `velocity` does: a height goes
/// by the square of the velocity.
fn to_jump(velocity: i32, percent: i32) -> i32 {
    if percent == 100 {
        return velocity;
    }
    let square = i64::from(velocity) * i64::from(velocity) * i64::from(percent) / 100;
    i32::try_from(square.isqrt()).unwrap_or(i32::MAX)
}

/// `ms` milliseconds in ticks, one at least.
#[must_use]
pub fn status_ticks(ms: u32) -> u32 {
    let ticks = u64::from(ms) * u64::from(TICK_HZ) / 1000;
    u32::try_from(ticks)
        .unwrap_or(MAX_STATUS_TICKS)
        .clamp(1, MAX_STATUS_TICKS)
}

#[cfg(test)]
mod tests;
