//! How a creature does the steps of a deed: how each begins, how it goes on, and when it is over.

use std::collections::BTreeSet;

use game_content::creatures::{Between, Pace};
use game_protocol::{LyingId, MoveInput};
use game_sim::{BodyMotion, TICK_HZ, overlaps_solid};
use game_voxel::registry::BlockType;
use game_voxel::{BlockPos, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};

use super::attack::Attack;
use super::clings::{Crawl, Perch};
use super::flight::{has_landed, room_over};
use super::route::{Route, hold};
use super::strokes::has_swum;
use super::{Ask, DeedNews, Doing, Draws, FAILED_REST, LOOKS_EVERY, Mind, Phase, ticks_between};
use crate::creatures::breeds::BREEDS_WITHIN;
use crate::creatures::paths::{Goal, aside};
use crate::creatures::rules::{Deed, Step, Whom};
use crate::creatures::senses::{Other, apart};
use crate::creatures::way::{Around, Way, Wet, ahead, under, yaw_to};
use crate::edit::WorksOn;

/// How near its home one is at home, in blocks.
const AT_HOME: f32 = 1.0;
/// How near a place counts as there, in units.
const ARRIVED: i64 = SUB_BLOCK_UNITS as i64 / 2;
/// Its heading is set again once it is this far off, in 1/65536 of a turn: each time is told to the clients.
pub(super) const OFF_COURSE: u16 = 1024;
/// The same for one that stands and turns to who it looks at: an eighth of a right angle.
pub(super) const OFF_LOOK: u16 = 2048;
/// The same for one that flees: away is away, within a third of a right angle.
const OFF_FLIGHT: u16 = 5461;
/// How many ways are looked at for one that is open.
const WAYS_TRIED: usize = 4;
/// The ways one that flees tries, from straight away on, to either side.
pub(super) const FLIGHTS: [i16; 9] = [
    0, 5461, -5461, 10_923, -10_923, 16_384, -16_384, 21_845, -21_845,
];
/// How much longer a way may take in the air, in ticks.
const UP_AND_DOWN: u64 = 10 * TICK_HZ as u64;
/// How often one that looks around turns, in seconds.
const TURNS_S: (f32, f32) = (0.8, 2.5);
/// How long one goes to another before it gives up, or flees before it thinks again.
const PURSUIT: u64 = 60 * TICK_HZ as u64;
const FLIGHT: u64 = 20 * TICK_HZ as u64;
/// How many places are looked at for a block to go to, and how far up and down of its feet each, in blocks.
const PLACES_TRIED: usize = 48;
const PLACES_ASIDE: i32 = 3;
/// How much farther a stack may be than where it stopped before it, in blocks: it is carried, or was pushed.
const REACHES_MORE: f32 = 0.8;
/// How long it waits for what it asks for, in ticks: a stack is taken in the same frame, a block in the next, and refused at once.
const ANSWERED: u64 = TICK_HZ as u64;
/// How long one steps out of the body of another, and rests from it, in ticks.
const ASIDE_FOR: u64 = 15;
const ASIDE_AGAIN: u64 = 2 * TICK_HZ as u64;

/// What its body does during a step.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Act {
    Stands,
    /// Turns at the tick `next`.
    Looks {
        next: u64,
    },
    LooksAt {
        who: Other,
    },
    Goes {
        to: SubBlockPos,
        /// It goes there and nowhere else: round what stands in its way.
        seeks: bool,
        pace: Pace,
    },
    /// Until it is `far` blocks away.
    Flees {
        who: Other,
        far: f32,
        pace: Pace,
    },
    /// Until it is `near` blocks away.
    Approaches {
        who: Other,
        near: f32,
        pace: Pace,
    },
    /// From `least` to `most` blocks away.
    Follows {
        who: Other,
        least: f32,
        most: f32,
        pace: Pace,
        keeps: Keeps,
    },
    /// Round `middle`, `radius` units from it; `left`: against the hands of a clock, seen from above.
    Circles {
        middle: SubBlockPos,
        radius: i32,
        left: bool,
        pace: Pace,
    },
    /// To where it holds on to a block, from its foot.
    Perches {
        perch: Perch,
        foot: SubBlockPos,
        pace: Pace,
    },
    /// To a stack that lies, wherever it is carried.
    Reaches {
        stack: LyingId,
        near: f32,
        pace: Pace,
    },
    /// Until it has one of the stack beside it.
    Asks,
    /// Over the block it holds on to.
    Crawls(Crawl),
    /// Until that one is dead.
    Attacks(Attack),
}

impl Act {
    /// How its body goes for it; `None` while it stays where it is.
    fn pace(&self) -> Option<Pace> {
        match self {
            Self::Stands | Self::Looks { .. } | Self::LooksAt { .. } | Self::Asks => None,
            Self::Goes { pace, .. }
            | Self::Flees { pace, .. }
            | Self::Approaches { pace, .. }
            | Self::Reaches { pace, .. }
            | Self::Circles { pace, .. }
            | Self::Perches { pace, .. } => Some(*pace),
            Self::Crawls(_) => Some(Pace::Climb),
            Self::Follows { pace, keeps, .. } => (*keeps != Keeps::Stands).then_some(*pace),
            Self::Attacks(attack) => Some(attack.pace),
        }
    }

    /// Whether its body goes somewhere for it.
    pub fn moves(&self) -> bool {
        self.pace().is_some()
    }

    /// Whether its body flies for it.
    pub fn flies(&self) -> bool {
        self.pace().is_some_and(Pace::flies)
    }

    /// Whether it says by itself how its body holds on to blocks.
    pub fn holds_on(&self) -> bool {
        matches!(self, Self::Perches { .. } | Self::Crawls(_))
    }

    /// Whether its body swims for it, up and down too.
    pub fn swims(&self) -> bool {
        self.pace().is_some_and(Pace::swims)
    }
}

/// How one that keeps to another does so now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Keeps {
    Stands,
    /// Until it is half way between the least and the most.
    Comes,
    /// Until it is as far.
    Leaves,
}

/// Its steps out of the body of another, whatever it does while it stands.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Aside {
    /// Whose feet they go away from, and until which tick.
    from: Option<(SubBlockPos, u64)>,
    /// The tick it may do so again.
    again: u64,
}

impl Aside {
    pub fn is_under_way(&self) -> bool {
        self.from.is_some()
    }
}

/// How a step, or a deed, goes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Goes {
    On,
    Done,
    Failed,
}

/// How a step begins.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Begun {
    /// It does this, until the tick there at most.
    Acts(Act, u64),
    /// There was nothing to do, or it is done.
    Done,
    Failed,
}

impl Mind {
    /// Begins the deed `deed`, of the number `index`, about the one `about` says if it does; `On`: it is at it,
    /// `Done`: it was over as it began.
    pub(super) fn begin(
        &mut self,
        (index, deed): (usize, &Deed),
        about: Option<Other>,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        // The gauge it is paid with would be saved, and what it leaves lost.
        if !ask.over.keeps && deed.steps.iter().any(|step| matches!(step, Step::Gives(_))) {
            return Goes::Failed;
        }
        let mut doing = Doing {
            deed: index,
            step: 0,
            about,
            since: ask.now,
            until: 0,
            act: Act::Stands,
        };
        let goes = self.next_step(&mut doing, deed, ask, input);
        if goes == Goes::Failed {
            return goes;
        }
        let news = |phase| DeedNews {
            deed: index,
            phase,
            about: doing.about,
        };
        if deed.told {
            self.news.push(news(Phase::Began));
        }
        if goes == Goes::On {
            self.doing = Some(doing);
        } else if deed.told {
            self.news.push(news(Phase::Done));
        }
        goes
    }

    /// Goes through the steps of `deed` from the one `doing` says, until one takes time.
    fn next_step(
        &mut self,
        doing: &mut Doing,
        deed: &Deed,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        while let Some(step) = deed.steps.get(doing.step) {
            input.buttons = 0;
            match self.begin_step(step, &mut doing.about, ask, input) {
                Begun::Acts(act, until) => {
                    (doing.act, doing.until) = (act, until);
                    return Goes::On;
                }
                Begun::Done => doing.step += 1,
                Begun::Failed => return Goes::Failed,
            }
        }
        Goes::Done
    }

    /// The deed it is at, one more look at it.
    pub(super) fn go_on(
        &mut self,
        doing: &mut Doing,
        deed: &Deed,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        if let Act::Goes {
            seeks: true, pace, ..
        }
        | Act::Perches { pace, .. } = doing.act
        {
            if self.route.waits() {
                // The wait is not its own time.
                doing.until += LOOKS_EVERY;
            }
            // It goes round: longer than it thought.
            if let Some(long) = self.route.long.take() {
                let long = i32::try_from(long).unwrap_or(i32::MAX);
                doing.until = doing.until.max(ask.now + takes(ask, long, pace));
            }
        }
        // One that was answered had it, however late it thinks of it.
        let answered = matches!(doing.act, Act::Asks) && self.answer.is_some();
        let goes = if doing.until <= ask.now && !answered {
            match doing.act {
                Act::Stands
                | Act::Looks { .. }
                | Act::LooksAt { .. }
                | Act::Flees { .. }
                | Act::Circles { .. }
                | Act::Crawls(_)
                | Act::Follows { .. } => Goes::Done,
                Act::Goes { .. }
                | Act::Approaches { .. }
                | Act::Reaches { .. }
                | Act::Asks
                | Act::Perches { .. }
                | Act::Attacks(_) => Goes::Failed,
            }
        } else {
            self.go_on_at(&mut doing.act, ask, input)
        };
        if goes != Goes::Done {
            return goes;
        }
        if let Some(Step::GoTo {
            blocks,
            beside: true,
            ..
        }) = deed.steps.get(doing.step)
        {
            turn(input, ask.around.beside(ask.state.pos, blocks), 0);
        }
        if let (Some(Step::GoToPlace { .. }), Some(place)) =
            (deed.steps.get(doing.step), self.place)
        {
            turn_to(input, ask.state.pos, place);
        }
        doing.step += 1;
        self.next_step(doing, deed, ask, input)
    }

    /// The step it is at, one more look at it.
    fn go_on_at(&mut self, act: &mut Act, ask: &Ask<'_>, input: &mut MoveInput) -> Goes {
        let at = ask.state.pos;
        match act {
            // Out of the fluid first, for one that does not live there.
            Act::Stands | Act::Looks { .. } | Act::LooksAt { .. }
                if ask.wet == Wet::Swims && !ask.around.lives_in(ask.wet) =>
            {
                Goes::Failed
            }
            Act::Stands => Goes::On,
            Act::Looks { next } => {
                if *next <= ask.now {
                    input.yaw = self.draws.yaw();
                    *next = ask.now + ticks_between(&mut self.draws, TURNS_S);
                }
                Goes::On
            }
            Act::LooksAt { who } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Done;
                };
                turn(input, towards(at, known.met.feet), OFF_LOOK);
                Goes::On
            }
            Act::Goes { to, seeks, pace } => {
                let (to, pace) = (*to, *pace);
                if pace.flies() {
                    return if has_landed(ask, to) {
                        Goes::Done
                    } else {
                        self.fly(ask, input, to, pace)
                    };
                }
                if pace.swims() {
                    return if has_swum(ask, to) {
                        Goes::Done
                    } else {
                        self.swim(ask, input, to, pace)
                    };
                }
                let there = aside(at, to) <= ARRIVED;
                if *seeks {
                    let level = to.y.abs_diff(at.y) <= SUB_BLOCK_UNITS.unsigned_abs();
                    if there && level && !ask.around.is_out_of(to, ask.wet) {
                        return Goes::Done;
                    }
                    self.head(ask, input, (place(to), to), pace)
                } else if there {
                    Goes::Done
                } else {
                    go(ask, input, to, pace)
                }
            }
            Act::Approaches { who, near, pace } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Failed;
                };
                let feet = known.met.feet;
                if apart(feet, at) <= *near {
                    return Goes::Done;
                }
                self.head(ask, input, (beside(feet, *near), feet), *pace)
            }
            Act::Reaches { stack, near, pace } => {
                // Another had the last of it.
                let lies = ask.over.lying.and_then(|lying| lying.get(*stack));
                let Some(there) = lies.map(|lies| lies.body.at) else {
                    return Goes::Failed;
                };
                if apart(there, at) <= *near {
                    return Goes::Done;
                }
                self.head(ask, input, (beside(there, *near), there), *pace)
            }
            Act::Asks => match self.answer.take() {
                None => Goes::On,
                Some(true) => {
                    self.sought = None;
                    Goes::Done
                }
                Some(false) => Goes::Failed,
            },
            Act::Flees { who, far, pace } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Done;
                };
                let feet = known.met.feet;
                if apart(feet, at) >= *far {
                    return Goes::Done;
                }
                self.run(ask, input, (feet, *far), *pace)
            }
            Act::Circles {
                middle,
                radius,
                left,
                pace,
            } => self.circle(ask, input, (*middle, *radius, *left), *pace),
            Act::Perches { perch, foot, pace } => self.perch(ask, input, (*perch, *foot), *pace),
            Act::Crawls(way) => self.crawl(ask, input, way),
            Act::Attacks(attack) => self.attack_on(attack, ask, input),
            Act::Follows {
                who,
                least,
                most,
                pace,
                keeps,
            } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Done;
                };
                let feet = known.met.feet;
                self.keep_to(ask, input, (feet, *least, *most, *pace), keeps)
            }
        }
    }

    /// Keeps from `least` to `most` blocks away from `feet`, as `keeps` says it does so far.
    fn keep_to(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (feet, least, most, pace): (SubBlockPos, f32, f32, Pace),
        keeps: &mut Keeps,
    ) -> Goes {
        if is_in_the_air(ask) && !pace.flies() {
            return Goes::On;
        }
        let at = ask.state.pos;
        let (far, middle) = (apart(feet, at), (least + most) / 2.0);
        let now = match *keeps {
            _ if far < least => Keeps::Leaves,
            _ if far > most => Keeps::Comes,
            Keeps::Comes if far > middle => Keeps::Comes,
            _ => Keeps::Stands,
        };
        if now != *keeps {
            self.route = Route::default();
            *keeps = now;
        }
        match now {
            Keeps::Comes => self.head(ask, input, (beside(feet, middle), feet), pace),
            // Shut in with it, it stays.
            Keeps::Leaves if self.run(ask, input, (feet, least), pace) == Goes::On => Goes::On,
            Keeps::Stands if ask.wet == Wet::Swims && !ask.around.lives_in(ask.wet) => Goes::Failed,
            Keeps::Stands | Keeps::Leaves => {
                input.buttons = 0;
                turn(input, towards(at, feet), OFF_LOOK);
                Goes::On
            }
        }
    }

    /// It stands in the body of one whose feet are at `over`: it goes out of it, unless it just did.
    pub(super) fn stands_in(&mut self, over: Option<SubBlockPos>, now: u64) {
        if let Some(from) = over
            && now >= self.aside.again
        {
            self.aside = Aside {
                from: Some((from, now + ASIDE_FOR)),
                again: now + ASIDE_AGAIN,
            };
        }
    }

    /// Goes on out of the body it stands in, if what it does lets it: it stands there, awake.
    pub(super) fn step_aside(&mut self, ask: &Ask<'_>, input: &mut MoveInput) {
        let Some((from, until)) = self.aside.from else {
            return;
        };
        let stands = self.doing.is_none_or(|doing| {
            matches!(
                doing.act,
                Act::Stands | Act::Looks { .. } | Act::LooksAt { .. }
            )
        });
        if !stands || ask.state.movement.clinging() {
            self.aside.from = None;
        } else if is_in_the_air(ask) {
            // It comes down first.
        } else if ask.now >= until
            || self.is_asleep(ask.rules)
            || flee(ask, input, from, Pace::Walk) != Goes::On
        {
            self.aside.from = None;
            input.buttons = 0;
        }
    }

    /// Runs from `feet` until it is `far` blocks away: where it is open, else by a way out.
    fn run(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (from, far): (SubBlockPos, f32),
        pace: Pace,
    ) -> Goes {
        if pace.flies() {
            return self.fly_from(ask, input, from, pace);
        }
        if pace.swims() {
            return self.swim_from(ask, input, from, pace);
        }
        if is_in_the_air(ask) {
            return Goes::On;
        }
        let far = units(far);
        let goal = Goal::Away { from, far };
        if let Some(goes) = self.follow(ask, input, goal, pace) {
            return goes;
        }
        match flee(ask, input, from, pace) {
            Goes::Failed => self.seek(ask, input, goal),
            goes => {
                self.gains(ask, goal, i64::from(far) - aside(from, ask.state.pos));
                goes
            }
        }
    }

    /// Begins `step` of a deed that is about `about`.
    fn begin_step(
        &mut self,
        step: &Step,
        about: &mut Option<Other>,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Begun {
        let now = ask.now;
        let at = ask.state.pos;
        self.route = Route::default();
        self.soon = LOOKS_EVERY;
        let begun = |goes: Goes, act: Act, until: u64| match goes {
            Goes::On => Begun::Acts(act, until),
            Goes::Done => Begun::Done,
            Goes::Failed => Begun::Failed,
        };
        let lasting =
            |draws: &mut Draws, s: &Between| now + ticks_between(draws, (s.least, s.most));
        if step.pace().is_some_and(Pace::swims) && ask.wet == Wet::Dry {
            return Begun::Failed;
        }
        match step {
            Step::Stand { s } | Step::Act { s, .. } => {
                Begun::Acts(Act::Stands, lasting(&mut self.draws, s))
            }
            Step::LookAround { s } => {
                let until = lasting(&mut self.draws, s);
                input.yaw = self.draws.yaw();
                let next = now + ticks_between(&mut self.draws, TURNS_S);
                Begun::Acts(Act::Looks { next }, until)
            }
            Step::LookAt { who, s } => {
                let until = lasting(&mut self.draws, s);
                let Some(known) = self.inner.find_for(about, who, ask) else {
                    return Begun::Failed;
                };
                turn(input, towards(at, known.met.feet), 0);
                let who = known.met.who;
                Begun::Acts(Act::LooksAt { who }, until)
            }
            Step::Wander { within, pace } if pace.flies() => {
                let least = i64::from(units(within / 3.0));
                let to = self.landing(ask, None, (*within, room_over(ask)), |feet| {
                    aside(at, feet) >= least
                });
                self.begin_to(to, ask, input, *pace)
            }
            Step::Wander {
                within,
                pace: Pace::Climb,
            } => self.begin_crawl(ask, input, *within),
            Step::Wander { within, pace } if pace.swims() => {
                let to = self.place_in(ask, (*within, false));
                self.begin_to(to, ask, input, *pace)
            }
            Step::Wander { within, pace } => {
                let Some((yaw, far)) = self.way_out(ask, *within, *pace) else {
                    return Begun::Failed;
                };
                let (east, south) = ahead(yaw, far);
                let to = SubBlockPos {
                    x: at.x.saturating_add(east),
                    z: at.z.saturating_add(south),
                    ..at
                };
                input.yaw = yaw;
                input.buttons = held_for(*pace);
                let (pace, seeks) = (*pace, false);
                Begun::Acts(Act::Goes { to, seeks, pace }, now + takes(ask, far, pace))
            }
            Step::GoTo {
                blocks,
                within,
                clings: Some(clings),
                pace,
                ..
            } => self.begin_perch(ask, input, (blocks, *within), *clings, *pace),
            Step::GoTo {
                blocks,
                within,
                beside: true,
                pace,
                ..
            } => {
                let is_dry = |feet: SubBlockPos| ask.around.wet(feet) == Some(Wet::Dry);
                if let Some(yaw) = ask.around.beside(at, blocks).filter(|_| is_dry(at)) {
                    turn(input, Some(yaw), 0);
                    return Begun::Done;
                }
                let fits =
                    |feet: SubBlockPos| ask.around.beside(feet, blocks).is_some() && is_dry(feet);
                let to = self.place_of(ask, None, (*within, *pace), fits);
                self.begin_to(to, ask, input, *pace)
            }
            Step::Circle {
                radius,
                high,
                s,
                pace,
            } => {
                let until = lasting(&mut self.draws, s);
                let mut act = self.begin_circle(ask, input.yaw, (*radius, *high), *pace);
                let goes = self.go_on_at(&mut act, ask, input);
                begun(goes, act, until)
            }
            Step::GoTo {
                blocks,
                within,
                beside: false,
                pace,
                ..
            } => {
                let is_in = ask.around.stands_in(at, blocks);
                let is_out = ask.around.is_out_of(under(at), ask.wet);
                if ask.around.stands_on(at, blocks) && !is_out && !(is_in && pace.swims()) {
                    return Begun::Done;
                }
                let to = if is_in {
                    self.place_in(ask, (*within, true))
                } else if pace.swims() {
                    self.place_under(ask, blocks, *within)
                } else {
                    self.place_of(ask, Some(blocks), (*within, *pace), |_| true)
                };
                self.begin_to(to, ask, input, *pace)
            }
            Step::ToCover { within, pace } => {
                if !ask.is_under_sky() {
                    return Begun::Done;
                }
                let Around {
                    world,
                    blocks,
                    body,
                    ..
                } = ask.around;
                let is_cover = |feet: SubBlockPos| {
                    !ask.falls_to(feet) && !overlaps_solid(world, blocks, body.aabb(feet))
                };
                let to = self.place_of(ask, None, (*within, *pace), is_cover);
                self.begin_to(to, ask, input, *pace)
            }
            Step::Follow {
                who,
                least,
                most,
                s,
                pace,
            } => {
                let until = lasting(&mut self.draws, s);
                let Some(known) = self.inner.find_for(about, who, ask) else {
                    return Begun::Failed;
                };
                let mut act = Act::Follows {
                    who: known.met.who,
                    least: *least,
                    most: *most,
                    pace: *pace,
                    keeps: Keeps::Stands,
                };
                let goes = self.go_on_at(&mut act, ask, input);
                begun(goes, act, until)
            }
            Step::GoHome { pace } => {
                let Some(home) = self.inner.home else {
                    return Begun::Failed;
                };
                if apart(home, at) <= AT_HOME {
                    return Begun::Done;
                }
                self.begin_to(Some(home), ask, input, *pace)
            }
            Step::GoToPlace { pace } => {
                let Some(place) = self.place else {
                    return Begun::Failed;
                };
                let to = place_by(ask, place, *pace);
                let begun = self.begin_to(to, ask, input, *pace);
                if matches!(begun, Begun::Done) {
                    turn_to(input, at, place);
                }
                begun
            }
            Step::Attack {
                who,
                by,
                s,
                blows,
                pace,
            } => {
                let until = lasting(&mut self.draws, s);
                let Some(known) = self.inner.find_for(about, who, ask) else {
                    return Begun::Failed;
                };
                let whom = (known.met.who, *by, *blows, *pace);
                let (goes, act) = self.begin_attack(ask, input, whom);
                begun(goes, act, until)
            }
            Step::Call(call) => {
                self.say(*call, ask);
                Begun::Done
            }
            Step::Approach { who, stops, pace } => {
                let Some(known) = self.inner.find_for(about, who, ask) else {
                    return Begun::Failed;
                };
                let (who, feet) = (known.met.who, known.met.feet);
                if apart(feet, at) <= *stops {
                    return Begun::Done;
                }
                let act = Act::Approaches {
                    who,
                    near: *stops,
                    pace: *pace,
                };
                let goes = self.head(ask, input, (beside(feet, *stops), feet), *pace);
                begun(goes, act, now + PURSUIT)
            }
            Step::Flee { from, to, pace } => {
                let Some(known) = self.inner.find_for(about, from, ask) else {
                    return Begun::Failed;
                };
                let (who, feet) = (known.met.who, known.met.feet);
                if apart(feet, at) >= *to {
                    return Begun::Done;
                }
                let act = Act::Flees {
                    who,
                    far: *to,
                    pace: *pace,
                };
                let goes = self.run(ask, input, (feet, *to), *pace);
                begun(goes, act, now + FLIGHT)
            }
            Step::Adds { gauge, amount } => {
                let gauges = &ask.rules.gauges;
                gauges.add(&mut self.inner.needs, *gauge, *amount, now);
                Begun::Done
            }
            Step::Gives(table) => {
                self.gives.push(table.clone());
                Begun::Done
            }
            Step::ToItem {
                items,
                within,
                pace,
            } => {
                let Some((stack, there)) = self.stack_near(ask, items, (*within, false)) else {
                    return Begun::Failed;
                };
                self.sought = Some(stack);
                let near = eats_from(ask);
                if apart(there, at) <= near {
                    return Begun::Done;
                }
                let pace = *pace;
                let act = Act::Reaches { stack, near, pace };
                let goes = self.head(ask, input, (beside(there, near), there), pace);
                begun(goes, act, now + PURSUIT)
            }
            Step::EatItem { items } => {
                // The one it came to, or another that lies there too.
                let reach = eats_from(ask) + REACHES_MORE;
                let Some((stack, there)) = self.stack_near(ask, items, (reach, true)) else {
                    return Begun::Failed;
                };
                turn(input, towards(at, there), 0);
                self.asks_again();
                self.eats = Some(stack);
                Begun::Acts(Act::Asks, now + ANSWERED)
            }
            Step::Works { blocks, most, does } => {
                let in_way = *does == WorksOn::Opens;
                let mut cells = ask.around.against(at, input.yaw, blocks, in_way);
                cells.truncate(*most);
                if cells.is_empty() {
                    return Begun::Failed;
                }
                self.asks_again();
                self.works = Some((cells, *does));
                Begun::Acts(Act::Asks, now + ANSWERED)
            }
            Step::Brings(brings) => {
                self.brings.push(*brings);
                Begun::Done
            }
            Step::Breed => {
                let mate = self.inner.find(&Whom::Mate, ask).map(|known| known.met);
                let beside = mate.filter(|met| apart(met.feet, at) <= BREEDS_WITHIN);
                match beside.and_then(|met| met.who.creature()) {
                    Some(mate) => {
                        self.breeds = Some(mate);
                        Begun::Done
                    }
                    None => Begun::Failed,
                }
            }
        }
    }

    /// The nearest stack of `items` that lies `within` so many blocks, and where. The last it went to comes first when it is
    /// there for it, `again`, and after all others when it looks for one: it had none of it.
    fn stack_near(
        &self,
        ask: &Ask<'_>,
        items: &BTreeSet<ItemTypeId>,
        (within, again): (f32, bool),
    ) -> Option<(LyingId, SubBlockPos)> {
        let lying = ask.over.lying?;
        let at = ask.state.pos;
        let (cell, aside) = (at.block(), within.ceil() as i32);
        let corner = |by: i32| {
            BlockPos::new(
                cell.x.saturating_add(by * aside),
                cell.y.saturating_add(by * aside.min(PLACES_ASIDE)),
                cell.z.saturating_add(by * aside),
            )
        };
        let there = lying.within(corner(-1), corner(1)).into_iter();
        there
            .filter_map(|id| Some((id, lying.get(id)?)))
            .filter(|(_, lies)| lies.kind.is_some_and(|kind| items.contains(&kind)))
            .map(|(id, lies)| (apart(lies.body.at, at), id, lies.body.at))
            .filter(|(far, ..)| *far <= within)
            .min_by(|(far, id, _), (farther, than, _)| {
                let after = |id: &LyingId| (self.sought == Some(*id)) != again;
                (after(id).cmp(&after(than)))
                    .then(far.total_cmp(farther))
                    .then(id.cmp(than))
            })
            .map(|(_, id, there)| (id, there))
    }

    /// Begins to go to `to` and nowhere else, if there is such a place.
    fn begin_to(
        &mut self,
        to: Option<SubBlockPos>,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        pace: Pace,
    ) -> Begun {
        let Some(to) = to else {
            return Begun::Failed;
        };
        if (pace.flies() && has_landed(ask, to)) || (pace.swims() && has_swum(ask, to)) {
            return Begun::Done;
        }
        let far = i32::try_from(aside(ask.state.pos, to)).unwrap_or(i32::MAX);
        let until = ask.now + takes(ask, far, pace);
        let seeks = true;
        match self.head(ask, input, (place(to), to), pace) {
            Goes::On => Begun::Acts(Act::Goes { to, seeks, pace }, until),
            Goes::Done => Begun::Done,
            Goes::Failed => Begun::Failed,
        }
    }

    /// A heading that is open where it begins, and how far to go that way, in units.
    fn way_out(&mut self, ask: &Ask<'_>, within: f32, pace: Pace) -> Option<(u16, i32)> {
        (0..WAYS_TRIED).find_map(|_| {
            let yaw = self.draws.yaw();
            // No shorter than a third of it: a step of nothing is no walk.
            let far = within * (1.0 + 2.0 * self.draws.share()) / 3.0;
            let far = (far * SUB_BLOCK_UNITS as f32) as i32;
            is_open(ask, yaw, (pace, far)).then_some((yaw, far))
        })
    }

    /// A column drawn `within` blocks of `at`.
    pub(super) fn drawn_near(&mut self, at: SubBlockPos, within: f32) -> BlockPos {
        // The root spreads them evenly: as many far as near, for the room there is.
        let far = within * self.draws.share().sqrt();
        let (east, south) = ahead(self.draws.yaw(), units(far));
        SubBlockPos::new(at.x.saturating_add(east), at.y, at.z.saturating_add(south)).block()
    }

    /// The nearest it finds that `fits` on a block of `kinds`, or any without them, `within` blocks around it: the
    /// middle of its cell. One whose way is open where it begins goes before a nearer one to be gone round to. It
    /// looks at places drawn, not at all of them. One that flies comes down where it finds.
    pub(super) fn place_of(
        &mut self,
        ask: &Ask<'_>,
        kinds: Option<&BTreeSet<BlockType>>,
        (within, pace): (f32, Pace),
        fits: impl Fn(SubBlockPos) -> bool,
    ) -> Option<SubBlockPos> {
        if pace.flies() {
            // Any at all is some cover, which is come to from beside it.
            let room = kinds.map_or(SUB_BLOCK_UNITS, |_| room_over(ask));
            return self.landing(ask, kinds, (within, room), fits);
        }
        let at = ask.state.pos;
        let mut found = Vec::new();
        for _ in 0..PLACES_TRIED {
            let column = self.drawn_near(at, within);
            let floor = ask.around.floor_of(column, kinds, PLACES_ASIDE);
            found.extend(floor.filter(|&feet| fits(feet)));
        }
        let mut found: Vec<_> = (found.into_iter())
            .map(|feet| (aside(at, feet), (feet.x, feet.y, feet.z)))
            .collect();
        found.sort_unstable();
        found.dedup();
        let found = found.into_iter().take(WAYS_TRIED);
        let mut found = found.map(|(far, (x, y, z))| (far, SubBlockPos::new(x, y, z)));
        let (_, nearest) = found.clone().next()?;
        let open = found.find(|&(far, to)| {
            let far = i32::try_from(far).unwrap_or(i32::MAX);
            towards(at, to).is_some_and(|yaw| is_open(ask, yaw, (pace, far)))
        });
        Some(open.map_or(nearest, |(_, to)| to))
    }
}

/// Whether it holds what it held: a jump is not judged half way.
pub(super) fn is_in_the_air(ask: &Ask<'_>) -> bool {
    ask.wet == Wet::Dry && !ask.state.movement.on_ground
}

/// Where one that goes at `pace` stands to be at `cell`: in it, or on the nearest floor beside it when it is a block.
fn place_by(ask: &Ask<'_>, cell: BlockPos, pace: Pace) -> Option<SubBlockPos> {
    let (around, at) = (&ask.around, ask.state.pos);
    if pace.swims() {
        let feet = middle_of(cell);
        return (around.wet(feet) == Some(Wet::Swims)).then_some(feet);
    }
    if let Some(feet) = around.floor_of(cell, None, 0) {
        return Some(feet);
    }
    let beside = [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter();
    beside
        .filter_map(|(x, z)| {
            around.floor_of(BlockPos::new(cell.x + x, cell.y, cell.z + z), None, 1)
        })
        .filter(|&feet| around.wet(feet) != Some(Wet::Swims))
        .min_by_key(|&feet| (aside(at, feet), feet.x, feet.z))
}

/// The middle of the floor of `cell`.
fn middle_of(cell: BlockPos) -> SubBlockPos {
    let (corner, half) = (SubBlockPos::from_block(cell), SUB_BLOCK_UNITS / 2);
    SubBlockPos::new(corner.x + half, corner.y, corner.z + half)
}

/// Turns one that stands beside `cell` to it.
fn turn_to(input: &mut MoveInput, at: SubBlockPos, cell: BlockPos) {
    if at.block() != cell {
        turn(input, towards(at, middle_of(cell)), 0);
    }
}

/// To be at `to`.
fn place(to: SubBlockPos) -> Goal {
    let near = SUB_BLOCK_UNITS / 2;
    Goal::Near { at: to, near }
}

/// How near a stack one eats of it, from its feet, in blocks: before its body, not under it.
fn eats_from(ask: &Ask<'_>) -> f32 {
    ask.around.body.half_width as f32 / SUB_BLOCK_UNITS as f32 + 0.6
}

/// To be `near` blocks from `feet`: a little nearer, as a place gone to is not come to exactly.
fn beside(feet: SubBlockPos, near: f32) -> Goal {
    let half = SUB_BLOCK_UNITS / 2;
    let near = (units(near) - half).max(half);
    Goal::Near { at: feet, near }
}

pub(super) fn units(blocks: f32) -> i32 {
    // `as` saturates.
    (blocks * SUB_BLOCK_UNITS as f32) as i32
}

/// The heading from `at` to `there`; `None` right over or under it.
pub(super) fn towards(at: SubBlockPos, there: SubBlockPos) -> Option<u16> {
    let (x, z) = (there.x.saturating_sub(at.x), there.z.saturating_sub(at.z));
    ((x, z) != (0, 0)).then(|| yaw_to(x, z))
}

/// How far `to` is from the heading `yaw`, whichever way.
fn off(to: u16, yaw: u16) -> u16 {
    to.wrapping_sub(yaw).cast_signed().unsigned_abs()
}

/// Turns it `to` there once it is more than `least` off.
pub(super) fn turn(input: &mut MoveInput, to: Option<u16>, least: u16) {
    if let Some(to) = to
        && off(to, input.yaw) > least
    {
        input.yaw = to;
    }
}

/// Goes on at `pace` to `to`, straight and no other way.
fn go(ask: &Ask<'_>, input: &mut MoveInput, to: SubBlockPos, pace: Pace) -> Goes {
    if is_in_the_air(ask) {
        return Goes::On;
    }
    let at = ask.state.pos;
    turn(input, towards(at, to), OFF_COURSE);
    if hold(ask, input, (pace, aside(at, to)), false) {
        Goes::On
    } else {
        Goes::Failed
    }
}

/// Runs from `feet`: straight away, or to the nearest side that is open.
fn flee(ask: &Ask<'_>, input: &mut MoveInput, feet: SubBlockPos, pace: Pace) -> Goes {
    let hold = |input: &mut MoveInput| hold(ask, input, (pace, i64::MAX), false);
    // On top of it, any way is away.
    let away = towards(feet, ask.state.pos).unwrap_or(input.yaw);
    let goes = input.buttons & MoveInput::FORWARD != 0;
    if goes && off(away, input.yaw) <= OFF_FLIGHT && hold(input) {
        return Goes::On;
    }
    for aside in FLIGHTS {
        input.yaw = away.wrapping_add_signed(aside);
        if hold(input) {
            return Goes::On;
        }
    }
    Goes::Failed
}

/// Whether the way towards `yaw` is open where it begins, over nothing that it avoids.
fn is_open(ask: &Ask<'_>, yaw: u16, (pace, far): (Pace, i32)) -> bool {
    match ask.around.way(ask.state, yaw, (pace, far), ask.wet) {
        Way::Open(to) | Way::Jump(to) => !ask.around.avoids(ask.state.pos, to),
        Way::Into(_) | Way::Wall | Way::Shut => false,
    }
}

/// The most ticks a way of `far` units takes at `pace`: twice what it should, and three times in a fluid; more in the
/// air, for the way up and down. Past it, it is stuck.
pub(super) fn takes(ask: &Ask<'_>, far: i32, pace: Pace) -> u64 {
    let speed = ask.around.speed_of(ask.state.pos, pace).max(1);
    let slow = if ask.wet == Wet::Swims { 3 } else { 2 };
    let up = if pace.flies() { UP_AND_DOWN } else { 0 };
    u64::from(far.unsigned_abs() / speed.unsigned_abs()) * slow + FAILED_REST + up
}

/// The keys held to go somewhere at `pace`.
pub(super) fn held_for(pace: Pace) -> u8 {
    match pace {
        Pace::Walk | Pace::Swim => MoveInput::FORWARD,
        // Its keys are those of the way it goes over a block ([`super::clings`]).
        Pace::Climb => 0,
        Pace::Run | Pace::SwimFast => MoveInput::FORWARD | MoveInput::SPRINT,
        Pace::Fly => MoveInput::FLY | MoveInput::FORWARD,
        Pace::FlyFast => MoveInput::FLY | MoveInput::FORWARD | MoveInput::SPRINT,
    }
}

/// The speed `body` comes to at `pace`, on ordinary ground or in the air, in units per tick. One that swims goes as fast as
/// its fluid lets it ([`Around::speed_of`]): out of any, as on the ground.
pub(in crate::creatures) fn pace_of(body: &BodyMotion, pace: Pace) -> i32 {
    let (accel, momentum) = match pace {
        Pace::Walk | Pace::Swim => (body.walk.accel, body.walk.momentum),
        Pace::Run | Pace::SwimFast => (body.walk.sprint_accel, body.walk.momentum),
        Pace::Fly => (body.fly.accel, body.fly.momentum),
        Pace::FlyFast => (body.fly.sprint_accel, body.fly.momentum),
        Pace::Climb => return body.cling.speed,
    };
    top_speed(accel, momentum)
}

/// The speed that a body comes to which adds `accel` to it in a tick and keeps `momentum` of it, in units per tick.
pub(super) fn top_speed(accel: i32, momentum: i32) -> i32 {
    const WHOLE: i64 = 1 << 16;
    // What it adds in a tick over what it loses of it.
    let lost = (WHOLE - i64::from(momentum)).max(1);
    i32::try_from(i64::from(accel) * WHOLE / lost).unwrap_or(i32::MAX)
}
