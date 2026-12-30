//! How a creature gets where it goes: straight on while it may, and by a way that was looked for
//! ([`crate::creatures::paths`]) once something stands before it. The search is not done here: a mind asks for one
//! and is told of it later ([`Mind::found`]), and stands meanwhile.

use game_content::creatures::Pace;
use game_protocol::MoveInput;
use game_sim::TICK_HZ;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::flight::Flight;
use super::steps::{Goes, OFF_COURSE, held_for, is_in_the_air, pace_of, towards, turn};
use super::strokes::Swims;
use super::{Ask, LOOKS_EVERY, Mind};
use crate::creatures::paths::{Found, Goal, aside};
use crate::creatures::way::{Way, Wet};

/// How near a place of its way counts as gone through, in units, at least.
const THROUGH: i64 = SUB_BLOCK_UNITS as i64 / 5;
/// How much nearer it must come for its body not to be stuck, in units.
const NEARER: i64 = SUB_BLOCK_UNITS as i64 / 8;
/// How long it may come no nearer before it is.
const STUCK: u64 = TICK_HZ as u64;
/// How many times a way is looked for before it gives up.
const LOOKED_FOR: u8 = 3;
/// How long one waits for a way before it gives up: the server has too much to do.
const WAITS: u64 = 5 * TICK_HZ as u64;

/// A way a mind asks for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::creatures) struct Asked {
    /// One after the other for one mind.
    pub number: u32,
    pub from: SubBlockPos,
    pub goal: Goal,
}

/// Where it goes, and by which way.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Route {
    /// The places to go through, the next one last.
    way: Vec<SubBlockPos>,
    /// What the way was looked for, or is.
    goal: Option<Goal>,
    /// The number of the way it waits for, and since when.
    waits: Option<(u32, u64)>,
    /// To be asked for.
    asks: Option<Asked>,
    /// How many times one was looked for because it could not go on.
    tries: u8,
    /// There is no way.
    nowhere: bool,
    /// Where it heads, how near it came, and when.
    nearest: Option<(SubBlockPos, i64, u64)>,
    /// How long the way is that it was just told of, in units.
    pub long: Option<i64>,
    /// It flies there.
    pub flight: Option<Flight>,
    /// It swims there.
    pub swims: Option<Swims>,
}

impl Route {
    /// How many places are left on its way, and whether it waits for one: for who asks why.
    pub fn told(&self) -> Option<String> {
        if self.waits.is_some() && self.way.is_empty() {
            Some("waits for a way".to_owned())
        } else if self.flight.is_some() {
            Some("in the air".to_owned())
        } else if self.swims.is_some() {
            Some("straight through the fluid".to_owned())
        } else if self.way.is_empty() {
            None
        } else {
            Some(format!("goes round by {} places", self.way.len()))
        }
    }

    pub fn is_nowhere(&self) -> bool {
        self.nowhere
    }

    pub fn waits(&self) -> bool {
        self.waits.is_some()
    }

    /// Whether it came no nearer to `place` for too long, `far` units away now.
    pub fn is_stuck(&mut self, place: SubBlockPos, far: i64, now: u64) -> bool {
        match &mut self.nearest {
            Some((to, nearest, since)) if *to == place => {
                if far + NEARER <= *nearest {
                    (*nearest, *since) = (far, now);
                }
                now.saturating_sub(*since) >= STUCK
            }
            _ => {
                self.nearest = Some((place, far, now));
                false
            }
        }
    }
}

impl Mind {
    /// What it asks for since it was last asked.
    pub(super) fn asks(&mut self) -> Option<Asked> {
        self.route.asks.take()
    }

    /// Whether it still waits for the way `number`.
    pub(in crate::creatures) fn waits_for(&self, number: u32) -> bool {
        self.route.waits.is_some_and(|(waits, _)| waits == number)
    }

    /// The way `number` was looked for.
    pub(in crate::creatures) fn found(&mut self, number: u32, found: Found) {
        if !self.waits_for(number) {
            return;
        }
        let route = &mut self.route;
        route.waits = None;
        route.nearest = None;
        let mut way = match found {
            Found::Nowhere => {
                // One that asked as it ran goes on running.
                route.nowhere = route.tries > 0 || !matches!(route.goal, Some(Goal::Away { .. }));
                return;
            }
            Found::Whole(way) => way,
            Found::Part(way) => {
                // Nearer each time, or there is none: it ends.
                route.tries = 0;
                way
            }
        };
        let long = way.windows(2).filter_map(|two| match two {
            [one, other] => Some(aside(*one, *other)),
            _ => None,
        });
        route.long = Some(long.sum());
        way.reverse();
        route.way = way;
    }

    /// How soon one whose body goes at `pace` is to look again: as it comes to the next place of its way.
    pub(super) fn comes(&mut self, far: i64, speed: i32) {
        let ticks = u64::try_from(far / i64::from(speed.max(1))).unwrap_or(1);
        self.soon = ticks.clamp(1, LOOKS_EVERY);
    }

    /// Goes to `goal` at `pace`: by its way if it has one, else straight to `straight`; and has a way looked for
    /// when it cannot. One that flies, or swims, needs none.
    pub(super) fn head(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (goal, straight): (Goal, SubBlockPos),
        pace: Pace,
    ) -> Goes {
        if pace.flies() {
            return self.fly(ask, input, straight, pace);
        }
        if pace.swims() {
            return self.swim(ask, input, straight, pace);
        }
        if is_in_the_air(ask) {
            return Goes::On;
        }
        if let Some(goes) = self.follow(ask, input, goal, pace) {
            return goes;
        }
        let at = ask.state.pos;
        let far = aside(at, straight);
        let waits = self.route.waits.is_some();
        // While it waits it goes on only where nothing stands before it.
        if !waits && self.route.is_stuck(straight, far, ask.now) {
            return self.seek(ask, input, goal);
        }
        turn(input, towards(at, straight), OFF_COURSE);
        if hold(ask, input, (pace, far), false) {
            self.comes(far, pace_of(ask.around.body, pace));
            Goes::On
        } else {
            self.seek(ask, input, goal)
        }
    }

    /// Goes on by its way to `goal`; `None` when it has none, or came to its end.
    pub(super) fn follow(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        goal: Goal,
        pace: Pace,
    ) -> Option<Goes> {
        if self.route.nowhere {
            return Some(Goes::Failed);
        }
        let at = ask.state.pos;
        let speed = pace_of(ask.around.body, pace);
        let through = THROUGH.max(i64::from(speed));
        while let Some(&place) = self.route.way.last()
            && aside(at, place) <= through
        {
            self.route.way.pop();
        }
        let place = *self.route.way.last()?;
        // What it goes to went elsewhere: it goes on by this one until there is another.
        let still = (self.route.goal).is_some_and(|was| was.is_still(&goal, at));
        if !still && self.route.waits.is_none() {
            self.ask(ask, goal);
        }
        let far = aside(at, place);
        turn(input, towards(at, place), OFF_COURSE);
        if self.route.is_stuck(place, far, ask.now) || !hold(ask, input, (pace, far), true) {
            self.route.way.clear();
            return Some(self.seek(ask, input, goal));
        }
        self.comes(far, speed);
        Some(Goes::On)
    }

    /// It runs from who `goal` says, `left` units from far enough: when it gains no ground, boxed in or run after,
    /// a way out is looked for while it runs on.
    pub(super) fn gains(&mut self, ask: &Ask<'_>, goal: Goal, left: i64) {
        // One place for all: it is how far it is that counts, whoever moves.
        let stuck = self.route.is_stuck(SubBlockPos::default(), left, ask.now);
        if stuck && !self.route.waits() && !ask.around.ground.straight {
            self.ask(ask, goal);
        }
    }

    /// Something stands before it: it stands until a way to `goal` is found, or gives up when it looks for none.
    pub(super) fn seek(&mut self, ask: &Ask<'_>, input: &mut MoveInput, goal: Goal) -> Goes {
        input.buttons = 0;
        self.soon = LOOKS_EVERY;
        match self.route.waits {
            Some((_, since)) if ask.now.saturating_sub(since) >= WAITS => Goes::Failed,
            Some(_) => Goes::On,
            None if self.route.nowhere
                || self.route.tries >= LOOKED_FOR
                || ask.around.ground.straight =>
            {
                Goes::Failed
            }
            None => {
                self.route.tries += 1;
                self.ask(ask, goal);
                Goes::On
            }
        }
    }

    fn ask(&mut self, ask: &Ask<'_>, goal: Goal) {
        self.asked = self.asked.wrapping_add(1);
        let number = self.asked;
        let from = ask.state.pos;
        self.route.goal = Some(goal);
        self.route.waits = Some((number, ask.now));
        self.route.asks = Some(Asked { number, from, goal });
    }
}

/// Holds the keys that go on the way it heads for at `pace`, to a place `far` units away; `false`: it is shut.
/// With `known`, that place is one of its way: a corner on it is slid along, and what it avoids is gone over.
pub(super) fn hold(
    ask: &Ask<'_>,
    input: &mut MoveInput,
    (pace, far): (Pace, i64),
    known: bool,
) -> bool {
    let held = input.buttons;
    let far = i32::try_from(far).unwrap_or(i32::MAX);
    let way = ask.around.way(ask.state, input.yaw, (pace, far), ask.wet);
    let open = match way {
        Way::Open(to) | Way::Jump(to) => known || !ask.around.avoids(ask.state.pos, to),
        // One that lives in it goes in without being told of a way.
        Way::Into(_) => known || ask.around.lives_in(Wet::Swims),
        Way::Wall => known,
        Way::Shut => false,
    };
    if !open {
        return false;
    }
    input.buttons = held_for(pace);
    // Let go first when it still holds it: a jump begins as the key goes down.
    if matches!(way, Way::Jump(_)) && held & MoveInput::JUMP == 0 {
        input.buttons |= MoveInput::JUMP;
    }
    true
}
