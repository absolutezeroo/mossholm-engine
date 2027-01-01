//! What a creature decides by itself (ADR 0097): which of its deeds it does, and the input its body is moved
//! by while it does it. A mind reads the world and writes a [`MoveInput`] and what is seen of it ([`Shown`]),
//! nothing else.
//!
//! It thinks only when it said it would ([`Thought::next`]): when a step is over, now and then while it goes
//! somewhere, when it is to look about it again, and when something woke it.
//!
//! A deed goes to its end. Only one of a higher rank cuts it, or its own `while`: two deeds of one rank whose
//! worths cross never take turns.

mod attack;
mod clings;
mod flight;
mod route;
mod says;
mod steps;
mod strokes;
mod touched;

use std::collections::BTreeSet;
use std::fmt::Write as _;

use game_protocol::{ActName, CreatureId, LyingId, MoveInput};
use game_sim::{DAY_HOURS, GaugesHeld, PlayerState, Sway, TICK_HZ, doing};
use game_voxel::{BlockId, BlockPos, SubBlockPos};
use game_worldgen::splitmix64;

use super::brings::Brings;
use super::herd::{GATHERS_EVERY, Herd};
use super::over::Over;
use super::rules::{Deed, Moves, Rests, Rules, Step, Test, Worth};
use super::senses::{Inner, Met, Other, Sensing, apart};
use super::traits::{by_traits, paces};
use super::way::{Around, Wet};
use crate::edit::WorksOn;
pub(super) use attack::{Quarry, between};
use flight::is_aloft;
pub(super) use route::Asked;
use route::Route;
pub(super) use says::Heard;
use says::Says;
pub(super) use steps::pace_of;
use steps::{Act, Aside, Goes, Keeps};

/// Every how many ticks one that goes somewhere looks where it is going.
pub(super) const LOOKS_EVERY: u64 = 4;
/// The same for one whose body moves by itself: it falls, or drifts.
const FELT_EVERY: u64 = 10;
/// How long one waits that finds nothing to do.
const IDLE: u64 = 20;
/// Every how many ticks one without senses asks itself whether what it does still holds.
const ASKS_EVERY: u64 = TICK_HZ as u64;
/// The rest after a deed that did not come to its end, or had nothing to do, at least: it is not tried at
/// every tick.
const FAILED_REST: u64 = 2 * TICK_HZ as u64;
/// The same when there was no way to where it wanted to go: every place around it was looked at.
const NO_WAY_REST: u64 = 10 * TICK_HZ as u64;
/// After how many times in a row that it did not come home it makes another.
const GIVES_HOME_UP: u8 = 3;
/// How many deeds are tried at one thought, when the first cannot be begun.
const TRIED: usize = 3;
/// A deed worth less than this is not begun.
const LEAST_WORTH: f32 = 0.1;

/// Numbers drawn one after the other, a row of its own for each creature.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Draws(u64);

impl Draws {
    pub fn new(seed: u64) -> Self {
        Self(splitmix64(seed))
    }

    fn next(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }

    /// Under `most`; 0 when that is 0.
    pub fn below(&mut self, most: u32) -> u32 {
        u32::try_from(self.next() % u64::from(most.max(1))).unwrap_or(0)
    }

    /// From `least` to `most`, both included.
    pub fn within(&mut self, least: i32, most: i32) -> i32 {
        let wide = most.abs_diff(least).saturating_add(1);
        least.saturating_add_unsigned(self.below(wide))
    }

    /// How many of a group, from the least to the most.
    pub fn between(&mut self, (least, most): (u8, u8)) -> u32 {
        u32::from(least) + self.below(u32::from(most.saturating_sub(least)) + 1)
    }

    /// From 0 to 1, 1 excluded.
    pub fn share(&mut self) -> f32 {
        // 24 bits: what an `f32` holds exactly.
        (self.next() >> 40) as f32 / (1_u32 << 24) as f32
    }

    /// Between two lengths of time in seconds, in ticks, one at least.
    pub fn ticks(&mut self, (least, most): (f32, f32)) -> u64 {
        let s = least + (most - least) * self.share();
        ticks(s).max(1)
    }

    pub fn yaw(&mut self) -> u16 {
        // The high bits: `as` keeps the low ones of what is left.
        (self.next() >> 48) as u16
    }
}

/// Whether `hour` is from the first to the second, midnight between them or not.
pub(super) fn is_between(hour: u32, (from, to): (u32, u32)) -> bool {
    let since = |hour: u32| (hour + DAY_HOURS - from % DAY_HOURS) % DAY_HOURS;
    // To the first hour again is a whole day.
    let long = match since(to) {
        0 => DAY_HOURS,
        long => long,
    };
    since(hour) < long
}

fn ticks(s: f32) -> u64 {
    // `as` saturates, and makes 0 of what is no number.
    (s * TICK_HZ as f32).round() as u64
}

/// What became of a deed that is told (`told` in its file).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Phase {
    Began,
    /// To its end, or for as long as its `while` held.
    Done,
    Failed,
    /// Another took its place.
    Cut,
    /// Asked for, and not begun.
    Refused,
}

impl Phase {
    /// As scripts read it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Began => "began",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cut => "cut",
            Self::Refused => "refused",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct DeedNews {
    /// Among the deeds of its kind.
    pub deed: usize,
    pub phase: Phase,
    /// The one its steps were about, if any.
    pub about: Option<Other>,
}

/// A deed that is asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Wanted {
    /// Among the deeds of its kind.
    deed: usize,
    /// Whom it is about.
    about: Option<Other>,
    /// Where it is to be done.
    place: Option<BlockPos>,
}

/// What it is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Doing {
    /// Among the deeds of its kind.
    deed: usize,
    /// Among the steps of the deed.
    step: usize,
    /// The one among others that its steps are about, once one of them chose it.
    about: Option<Other>,
    /// The tick it was begun.
    since: u64,
    /// The tick the step is over, done or not.
    until: u64,
    act: Act,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Mind {
    doing: Option<Doing>,
    /// The tick each deed may be begun again at, in the order of its kind.
    rests: Vec<u64>,
    draws: Draws,
    inner: Inner,
    route: Route,
    /// The number of the last way it asked for.
    asked: u32,
    /// In how many ticks one that goes somewhere looks where it is going.
    soon: u64,
    /// The tick it last looked who is of its group.
    gathered: Option<u64>,
    says: Says,
    aside: Aside,
    /// How many blows of the attack it is at struck, and whom of those it attacked it knows to be dead.
    hits: u8,
    killed: Option<Other>,
    /// The tick it may begin a blow again at, whatever it does until then.
    next_blow: u64,
    /// How many times in a row it did not come home.
    astray: u8,
    /// Nothing is between it and who it is after, as was last looked at: asked of one that throws.
    clear: bool,
    /// The blow that lands at this thought: among the strikes of its kind, and on whom.
    deals: Option<(usize, Other)>,
    /// A deed that somebody's use of something on it, or a script, asks for.
    wanted: Option<Wanted>,
    /// The cell the last deed asked for that it began is about.
    place: Option<BlockPos>,
    /// What became of the told deeds since the last thought.
    news: Vec<DeedNews>,
    /// The tables it gave from since then.
    gives: Vec<Box<str>>,
    /// The one it is to have young with, once all have thought.
    breeds: Option<CreatureId>,
    /// The stack it is to have one of, whether it had it once that is known, and the last it went to without having any: another
    /// is tried first.
    eats: Option<LyingId>,
    /// Those it has come around it.
    brings: Vec<Brings>,
    /// What it asks of the blocks against it, each as it saw it.
    works: Option<(Vec<(BlockPos, BlockId)>, WorksOn)>,
    /// The number of what it asked for last, and what came of it.
    awaits: u32,
    answer: Option<bool>,
    sought: Option<LyingId>,
}

/// Who is near a creature, gathered as it is to look about it.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct About {
    /// Those that matter to it, each with how far it is.
    pub near: Vec<(f32, Met)>,
    /// In how many ticks it looks again.
    pub again: u64,
    pub herd: Herd,
    /// The feet of one whose body it stands in.
    pub over: Option<SubBlockPos>,
}

/// What is seen of what one does, besides how its body moves.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Shown {
    pub act: Option<ActName>,
    pub looks_at: Option<Other>,
}

/// What a mind came to.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Thought {
    pub input: MoveInput,
    pub shown: Shown,
    /// A way to be looked for.
    pub asks: Option<Asked>,
    /// A call it makes, by its number, and who it is about.
    pub calls: Option<(usize, Option<Met>)>,
    /// A blow it strikes now, by its number, and whom it is for.
    pub deals: Option<(usize, Other)>,
    /// When it is to think again, unless something wakes it before.
    pub next: u64,
    /// What became of its told deeds.
    pub told: Vec<DeedNews>,
    /// The tables it gives from now.
    pub gives: Vec<Box<str>>,
    /// The one it has young with now, if they still may.
    pub breeds: Option<CreatureId>,
    /// Those that are to come around it.
    pub brings: Vec<Brings>,
    /// The stack that lies beside it, of which it asks for one.
    pub eats: Option<LyingId>,
    /// The cells of what it breaks or uses.
    pub works: Option<(Vec<(BlockPos, BlockId)>, WorksOn)>,
}

/// What a mind is asked with: its rules, its body and the world around it at one tick.
#[derive(Clone, Copy)]
pub(super) struct Ask<'a> {
    pub rules: &'a Rules,
    pub around: Around<'a>,
    pub state: &'a PlayerState,
    pub now: u64,
    pub over: Over<'a>,
    pub wet: Wet,
    /// The light where it is, from 0 to 15, for a kind that asks.
    pub lit: Option<u8>,
}

impl Ask<'_> {
    /// Whether `test` holds for the creature whose mind holds `inner`.
    pub fn holds(&self, test: &Test, inner: &Inner) -> bool {
        match test {
            Test::Gauge {
                number,
                at_least,
                under,
            } => {
                let value = self.gauge(*number, inner);
                at_least.is_none_or(|least| value >= least) && under.is_none_or(|most| value < most)
            }
            Test::Hours { from, to } => is_between(self.over.hour, (*from, *to)),
            Test::Knows { who, within, lit } => inner.find(who, self).is_some_and(|known| {
                let near = |within: f32| apart(known.met.feet, self.state.pos) <= within;
                let seen_in = |(least, most): (u8, u8)| {
                    inner
                        .light_on(known)
                        .is_some_and(|light| (least..=most).contains(&light))
                };
                within.is_none_or(near) && lit.is_none_or(seen_in)
            }),
            Test::On(kinds) => self.around.stands_on(self.state.pos, kinds),
            Test::InFluid => self.wet != Wet::Dry,
            Test::HoldsOn => self.state.movement.clinging(),
            // Alone, it is one.
            Test::GroupOf(count) => inner.band.count.max(1) >= *count,
            Test::Lit { least, most } => {
                (self.lit).is_some_and(|lit| (*least..=*most).contains(&lit))
            }
            Test::HarmedWithin(ticks) => {
                (inner.harmed).is_some_and(|harmed| self.now.saturating_sub(harmed.at) <= *ticks)
            }
            Test::HomeWithin(blocks) => {
                (inner.home).is_some_and(|home| apart(home, self.state.pos) <= *blocks)
            }
            Test::UnderSky => self.is_under_sky(),
            Test::Weather(names) => (self.over.weather).is_some_and(|name| names.contains(name)),
            Test::All(tests) => tests.iter().all(|test| self.holds(test, inner)),
            Test::Any(tests) => tests.iter().any(|test| self.holds(test, inner)),
            Test::Not(test) => !self.holds(test, inner),
        }
    }

    /// Whether nothing is over the head of its body, its feet at `feet`.
    fn falls_to(&self, feet: SubBlockPos) -> bool {
        let Around { world, blocks, .. } = self.around;
        let eyes = SubBlockPos {
            y: feet.y.saturating_add(self.around.body.eyes),
            ..feet
        };
        self.over.falls_to((world, blocks), eyes.block())
    }

    pub fn is_under_sky(&self) -> bool {
        self.falls_to(self.state.pos)
    }

    /// In thousandths.
    fn gauge(&self, number: usize, inner: &Inner) -> i32 {
        let value = self.rules.gauges.value(&inner.needs, number, self.now);
        value.unwrap_or_default()
    }

    /// From 0 to 1.
    fn worth(&self, worth: &Worth, inner: &Inner) -> f32 {
        let share = match worth {
            Worth::Share { gauge, zero, one } => {
                let value = self.gauge(*gauge, inner);
                // Apart: the file was checked.
                (value as f32 - *zero as f32) / (*one as f32 - *zero as f32)
            }
            Worth::Near { who, blocks } => inner.find(who, self).map_or(0.0, |known| {
                1.0 - apart(known.met.feet, self.state.pos) / blocks
            }),
        };
        share.clamp(0.0, 1.0)
    }

    /// All that `deed` is worth now, from 0 to 1.
    fn worth_of(&self, deed: &Deed, inner: &Inner) -> f32 {
        deed.by.iter().map(|by| self.worth(by, inner)).product()
    }
}

impl Mind {
    /// Of one that has `needs`, its draws from `seed`.
    pub fn new(seed: u64, needs: GaugesHeld) -> Self {
        Self {
            doing: None,
            rests: Vec::new(),
            draws: Draws::new(seed),
            inner: Inner::new(needs),
            route: Route::default(),
            asked: 0,
            soon: LOOKS_EVERY,
            gathered: None,
            says: Says::default(),
            aside: Aside::default(),
            hits: 0,
            killed: None,
            next_blow: 0,
            astray: 0,
            clear: false,
            deals: None,
            wanted: None,
            place: None,
            news: Vec::new(),
            gives: Vec::new(),
            breeds: None,
            eats: None,
            brings: Vec::new(),
            works: None,
            awaits: 0,
            answer: None,
            sought: None,
        }
    }

    /// Whether it is to look about it at the tick `now`, and may: what it is to be given then takes time to
    /// gather.
    pub fn looks(&self, rules: &Rules, now: u64) -> bool {
        rules.senses.is_some() && self.inner.looks <= now
    }

    /// Whether it is to look at the tick `now` who is of its group, and not only where they are.
    pub fn gathers(&self, now: u64) -> bool {
        (self.gathered).is_none_or(|gathered| gathered + GATHERS_EVERY <= now)
    }

    /// Its group, as it last knew of it.
    pub fn herd(&self) -> Herd {
        let band = &self.inner.band;
        Herd {
            leader: band.leader.as_ref().map(|known| known.met),
            mate: band.mate.as_ref().map(|known| known.met),
            parent: band.parent.as_ref().map(|known| known.met),
            young: band.young.as_ref().map(|known| known.met),
            partner: band.partner.as_ref().map(|known| known.met),
            count: band.count,
            is_new: false,
        }
    }

    /// It looks about it at its next thought, unless it just did; whether it does.
    pub fn alarm(&mut self, now: u64) -> bool {
        let may = self.inner.looked + LOOKS_EVERY <= now;
        if may {
            self.inner.looks = now;
        }
        may
    }

    /// What a creature does from the tick `ask.now` on, its body holding `input`; `moves`: whether its body
    /// is being moved. `about`: those near it, when it looks about it now.
    pub fn think(
        &mut self,
        ask: &Ask<'_>,
        input: MoveInput,
        moves: bool,
        about: Option<About>,
    ) -> Thought {
        let (rules, now) = (ask.rules, ask.now);
        self.rests.resize(rules.does.len(), 0);
        let mut input = input;
        let held = input.yaw;
        self.move_gauges(ask);
        self.settles(ask);
        if let (Some(about), Some(senses)) = (about, &rules.senses) {
            let from = Sensing {
                world: ask.around.world,
                blocks: ask.around.blocks,
                feet: ask.state.pos,
                eyes: ask.around.body.eyes,
                yaw: input.yaw,
                asleep: self.is_asleep(rules),
            };
            if about.herd.is_new {
                self.gathered = Some(now);
            }
            self.inner.keep_to(&about.herd, now);
            self.inner.look(ask, (senses, from), about.near);
            self.inner.looks = now + about.again.max(ticks(senses.every_s));
            self.stands_in(about.over, now);
        }
        self.heeds(ask);
        self.do_what_is_wanted(ask, &mut input);
        if let Some(mut doing) = self.doing.take() {
            let lasts = |deed: &&Deed| {
                (deed.lasts.as_ref()).is_none_or(|lasts| ask.holds(lasts, &self.inner))
            };
            let before_others = self.news.len();
            let (goes, phase) = match rules.does.get(doing.deed).filter(lasts) {
                None => (Goes::Done, Phase::Done),
                // One of a higher rank cuts it once it is begun: one that cannot be costs it nothing.
                Some(deed) if self.begin_one(ask, Some(deed.rank), &mut input) => {
                    (Goes::Done, Phase::Cut)
                }
                Some(deed) => match self.go_on(&mut doing, deed, ask, &mut input) {
                    Goes::Failed => (Goes::Failed, Phase::Failed),
                    goes => (goes, Phase::Done),
                },
            };
            if goes == Goes::On {
                self.doing = Some(doing);
            } else {
                // Its end before the beginning of what takes its place.
                self.tell(rules, before_others, (doing.deed, phase, doing.about));
                self.rest(rules, doing.deed, goes, now);
            }
        }
        if self.doing.is_none() {
            input.buttons = 0;
            if !self.begin_one(ask, None, &mut input) {
                self.route = Route::default();
            }
        }
        self.step_aside(ask, &mut input);
        self.comes_down(ask, &mut input, held);
        self.keeps_hold(ask, &mut input, held);
        let deep = self.keeps_deep(ask, &mut input);
        self.speak_up(ask);
        // At the surface, unless it goes under it, or is at home there.
        let dives = ask.around.lives_in(ask.wet) || self.doing.is_some_and(|it| it.act.swims());
        if ask.wet == Wet::Swims && !dives && input.buttons & MoveInput::FLY == 0 {
            if input.modes & MoveInput::CLING != 0 {
                // Up its side: with both keys it would stay where it is.
                input.buttons &= !MoveInput::SNEAK;
            }
            input.buttons |= MoveInput::JUMP;
        }
        let aloft = is_aloft(ask);
        let next = self.next(rules, now, moves);
        let next = if aloft {
            next.min(now + LOOKS_EVERY)
        } else {
            next
        };
        let next = deep.map_or(next, |soon| next.min(now + soon));
        Thought {
            input,
            shown: self.shown(rules, aloft),
            asks: self.asks(),
            calls: self.says.now.take(),
            deals: self.deals.take(),
            next: next.max(now + 1),
            told: std::mem::take(&mut self.news),
            gives: std::mem::take(&mut self.gives),
            breeds: self.breeds.take(),
            eats: self.eats.take(),
            brings: std::mem::take(&mut self.brings),
            works: self.works.take(),
        }
    }

    /// Notes at `at` among the news what became of the deed of this number, if it is told.
    fn tell(
        &mut self,
        rules: &Rules,
        at: usize,
        (deed, phase, about): (usize, Phase, Option<Other>),
    ) {
        if rules.does.get(deed).is_some_and(|rules| rules.told) {
            let news = DeedNews { deed, phase, about };
            self.news.insert(at.min(self.news.len()), news);
        }
    }

    /// Begins one of its deeds, of a rank above `above` if it says one; whether it did. `input` is as it was if
    /// not.
    fn begin_one(&mut self, ask: &Ask<'_>, above: Option<i8>, input: &mut MoveInput) -> bool {
        for _ in 0..TRIED {
            let picked = self.pick(ask, above);
            let Some((index, deed)) =
                picked.and_then(|picked| Some((picked, ask.rules.does.get(picked)?)))
            else {
                return false;
            };
            let mut begun = MoveInput {
                buttons: 0,
                ..*input
            };
            // What it is at goes on if this one cannot be begun, by the way it goes.
            let route = std::mem::take(&mut self.route);
            if self.begin((index, deed), None, ask, &mut begun) == Goes::On {
                *input = begun;
                return true;
            }
            self.route = route;
            // Also one that had nothing to do: another has its turn before it is tried again.
            self.rest(ask.rules, index, Goes::Failed, ask.now);
        }
        false
    }

    /// The tick it is to think again at.
    fn next(&self, rules: &Rules, now: u64, moves: bool) -> u64 {
        let next = match self.doing {
            Some(doing) => match doing.act {
                Act::Stands | Act::LooksAt { .. } => doing.until,
                Act::Looks { next } => next.min(doing.until),
                // Where the other is, it learns as it looks about it.
                Act::Follows {
                    keeps: Keeps::Stands,
                    ..
                } => doing.until,
                Act::Attacks(attack) => {
                    let soon = now + self.soon.clamp(1, LOOKS_EVERY);
                    let again = Some(attack.next).filter(|next| *next > now);
                    let blow = attack.lands.or(again).unwrap_or(soon);
                    doing.until.min(soon).min(blow)
                }
                Act::Goes { .. }
                | Act::Flees { .. }
                | Act::Circles { .. }
                | Act::Approaches { .. }
                | Act::Reaches { .. }
                | Act::Asks
                | Act::Perches { .. }
                | Act::Crawls(_)
                | Act::Follows { .. } => doing.until.min(now + self.soon.clamp(1, LOOKS_EVERY)),
            },
            None => now + IDLE,
        };
        let next = if self.aside.is_under_way() {
            next.min(now + LOOKS_EVERY)
        } else {
            next
        };
        let next = if rules.senses.is_some() {
            next.min(self.inner.looks)
        } else if rules.asks {
            next.min(now + ASKS_EVERY)
        } else {
            next
        };
        // What it has by itself is given again before it ends, however seldom it looks about.
        let next = if rules.statuses.is_empty() {
            next
        } else {
            next.min(now + ASKS_EVERY)
        };
        if moves {
            next.min(now + FELT_EVERY)
        } else {
            next
        }
    }

    /// The deed it is at, among those of its kind.
    pub(super) fn current_deed(&self) -> Option<usize> {
        Some(self.doing?.deed)
    }

    /// What is to be told if the deed it is at is left now.
    pub(super) fn cut_short(&self, rules: &Rules) -> Option<DeedNews> {
        let doing = self.doing?;
        rules.does.get(doing.deed)?.told.then_some(DeedNews {
            deed: doing.deed,
            phase: Phase::Cut,
            about: doing.about,
        })
    }

    /// The deed it is at, among those of its kind, and the tick it began it.
    pub fn at_it(&self) -> Option<(usize, u64)> {
        self.doing.map(|doing| (doing.deed, doing.since))
    }

    /// Its gauge `number` at the tick `now`, in thousandths.
    pub fn gauge(&self, rules: &Rules, number: usize, now: u64) -> i32 {
        let value = rules.gauges.value(&self.inner.needs, number, now);
        value.unwrap_or_default()
    }

    /// A blow of `by` takes `amount` thousandths from its gauge `gauge` at the tick `now`, `clock` being the world's time;
    /// whether it took any: it knows of `by` from then on, if it can know of anybody, and feels what its file says.
    pub fn harm(
        &mut self,
        rules: &Rules,
        (gauge, amount): (usize, i32),
        by: Option<Met>,
        (now, clock): (u64, u64),
    ) -> bool {
        let before = self.gauge(rules, gauge, now);
        rules.gauges.harm(&mut self.inner.needs, gauge, amount, now);
        let took = self.gauge(rules, gauge, now) < before;
        if took {
            for &(gauge, by) in &rules.struck.gauges {
                rules.gauges.add(&mut self.inner.needs, gauge, by, now);
            }
            if let Some(Other::Player(player)) = by.map(|met| met.who)
                && rules.struck.trust != 0
            {
                self.inner.trust(player, rules.struck.trust, clock);
            }
            let by = by.filter(|_| rules.senses.is_some());
            if let Some(met) = by {
                for &moved in &rules.struck.gauges {
                    self.inner.blames(met.who, moved, now);
                }
            }
            self.inner.struck(by, now);
        }
        took
    }

    /// Its gauge `number` has `by` thousandths more, or fewer, from the tick `now` on.
    pub fn add(&mut self, rules: &Rules, number: usize, by: i32, now: u64) {
        rules.gauges.add(&mut self.inner.needs, number, by, now);
    }

    /// What each trait of its kind is for it from now on, in thousandths: how fast its gauges go with them is for
    /// [`Self::sway`] to say.
    pub fn takes_traits(&mut self, traits: Vec<i32>) {
        self.inner.traits = traits;
    }

    /// What each trait of its kind is for it.
    pub fn traits(&self) -> &[i32] {
        &self.inner.traits
    }

    /// What its traits leave, in thousandths, of what one of its kind gives.
    pub fn gives_so_much(&self, rules: &Rules) -> i32 {
        by_traits(rules, &self.inner.traits, Moves::Gives, 1000)
    }

    /// The number of what it asked for and waits for: one of a stack beside it, or something of a block.
    pub fn waits_for_answer(&self) -> Option<u32> {
        let waits = self.doing.is_some_and(|doing| doing.act == Act::Asks);
        (waits && self.answer.is_none()).then_some(self.awaits)
    }

    /// It asks for something more, and has no answer yet.
    fn asks_again(&mut self) {
        self.awaits = self.awaits.wrapping_add(1);
        self.answer = None;
    }

    /// Whether it had it, or did it.
    pub fn is_answered(&mut self, done: bool) {
        self.answer = Some(done);
    }

    /// Whether it is ready to have young, by its file.
    pub fn is_ready(&self, ask: &Ask<'_>) -> bool {
        let breeds = ask.rules.breeds.as_ref();
        breeds.is_some_and(|breeds| {
            (breeds.when.as_ref()).is_none_or(|when| ask.holds(when, &self.inner))
        })
    }

    /// It knows of nobody to have young with, until it looks again.
    pub fn parts(&mut self) {
        self.inner.band.partner = None;
    }

    /// What the statuses of its body change of its gauges, beside its traits, from the tick `now` on.
    pub fn sway(&mut self, rules: &Rules, mut sway: Sway, now: u64) {
        sway.paces = paces(rules, &self.inner.traits);
        for (harm, own) in &rules.resists {
            match sway.resists.iter_mut().find(|(name, _)| name == harm) {
                Some((_, percent)) => *percent = percent.saturating_add(*own).min(100),
                None => sway.resists.push((harm.clone(), *own)),
            }
        }
        rules.gauges.set_sway(&mut self.inner.needs, sway, now);
        let doing = self.inner.needs.doing();
        rules.gauges.step(&mut self.inner.needs, doing, now);
    }

    /// Whether a gauge that kills is empty at the tick `now`.
    pub fn is_dead(&self, rules: &Rules, now: u64) -> bool {
        rules.gauges.emptied(&self.inner.needs, now)
    }

    /// Its gauges go by what its body does.
    fn move_gauges(&mut self, ask: &Ask<'_>) {
        if ask.rules.gauges.is_empty() {
            return;
        }
        let (at, vel) = (ask.state.pos, ask.state.vel);
        let before = SubBlockPos {
            x: at.x.saturating_sub(vel.x),
            y: at.y.saturating_sub(vel.y),
            z: at.z.saturating_sub(vel.z),
        };
        let Around {
            world,
            blocks,
            body,
            ground,
        } = ask.around;
        let found = doing(
            world,
            blocks,
            body,
            (before, at),
            &ask.state.movement,
            |fluid| !ground.airless.contains(&fluid),
        );
        let moves = found.map_or_else(|| self.inner.needs.doing(), |(moves, _)| moves);
        ask.rules.gauges.step(&mut self.inner.needs, moves, ask.now);
    }

    fn step_of<'a>(&self, rules: &'a Rules) -> Option<&'a Step> {
        let doing = self.doing?;
        rules.does.get(doing.deed)?.steps.get(doing.step)
    }

    fn rests(&self, rules: &Rules) -> Rests {
        match self.step_of(rules) {
            Some(Step::Act { rests, .. }) => *rests,
            _ => Rests::Awake,
        }
    }

    /// Whether it sees nothing and hears as one asleep does, hidden or not.
    pub fn is_asleep(&self, rules: &Rules) -> bool {
        self.rests(rules) != Rests::Awake
    }

    /// Whether nobody finds it.
    pub fn is_hidden(&self, rules: &Rules) -> bool {
        self.rests(rules) == Rests::Hidden
    }

    /// Where its home is.
    pub fn home(&self) -> Option<SubBlockPos> {
        self.inner.home
    }

    /// It makes its home where it is, if it wants one and has none, on what it makes it on.
    fn settles(&mut self, ask: &Ask<'_>) {
        let Some(home) = &ask.rules.home else {
            return;
        };
        let state = ask.state;
        let suits =
            || (home.on.as_ref()).is_none_or(|blocks| ask.around.stands_on(state.pos, blocks));
        let settled =
            ask.around.lives_in(ask.wet) || (state.movement.on_ground && ask.wet == Wet::Dry);
        if self.inner.home.is_none() && settled && suits() {
            self.inner.home = Some(state.pos);
        }
    }

    /// Who struck it last, and those a call or a blow made it feel something for, as long as they matter to it at the tick
    /// `now`, `ticks` after they did it at the latest: each once. It is told where they are.
    pub fn blamed(&self, ticks: u64, now: u64) -> BTreeSet<Other> {
        let harmed = self.inner.harmed;
        let harmed = harmed.filter(|harmed| harmed.at + ticks >= now);
        (harmed.and_then(|harmed| harmed.by).into_iter())
            .chain(self.inner.blamed(ticks, now))
            .collect()
    }

    /// Which of what its kind may show is seen of it, if any: its number.
    pub fn mark(&self, ask: &Ask<'_>) -> Option<usize> {
        let mut shows = ask.rules.shows.iter();
        shows.position(|(_, when)| ask.holds(when, &self.inner))
    }

    /// The statuses it has by itself as it is now.
    pub fn has<'a>(&'a self, ask: &'a Ask<'_>) -> impl Iterator<Item = &'a str> {
        let all = ask.rules.statuses.iter();
        all.filter(|(_, when)| ask.holds(when, &self.inner))
            .map(|(status, _)| &**status)
    }

    /// What it plays at rest is not seen while it is `aloft`: it comes down first.
    fn shown(&self, rules: &Rules, aloft: bool) -> Shown {
        let act = match self.step_of(rules) {
            Some(Step::Act { .. }) if aloft => None,
            Some(Step::Act { name, .. }) => Some(name.clone()),
            Some(Step::Attack { by, .. }) => {
                let swings = matches!(self.doing, Some(Doing { act: Act::Attacks(attack), .. }) if attack.swings);
                let strike = rules.strikes.get(*by).filter(|_| swings);
                strike.map(|strike| strike.name.clone())
            }
            _ => None,
        };
        let looks_at = match self.doing.map(|doing| doing.act) {
            Some(Act::LooksAt { who } | Act::Approaches { who, .. } | Act::Follows { who, .. }) => {
                Some(who)
            }
            Some(Act::Attacks(attack)) => Some(attack.who),
            _ => None,
        };
        Shown { act, looks_at }
    }

    /// The deed `deed` is over: when it may be begun again.
    fn rest(&mut self, rules: &Rules, deed: usize, how: Goes, now: u64) {
        let rested = rules.does.get(deed);
        let again = (rested.and_then(|deed| deed.again_s))
            .map_or(0, |again| ticks(again.at(self.draws.share())));
        // One that flees is not left to stand; one that first goes somewhere, and flees from there, waits as any other.
        let flees = |step: &Step| matches!(step, Step::Flee { .. });
        let may_wait = rested.is_some_and(|deed| !deed.steps.first().is_some_and(flees));
        let rest = match how {
            Goes::Failed if may_wait && self.route.is_nowhere() => again.max(NO_WAY_REST),
            Goes::Failed => again.max(FAILED_REST),
            _ => again,
        };
        // No way back to it, or none that it found several times in a row: it makes another where it is.
        let homes = |step: &Step| matches!(step, Step::GoHome { .. });
        if self.inner.home.is_some() && rested.is_some_and(|deed| deed.steps.iter().any(homes)) {
            self.astray = match how {
                Goes::Failed => self.astray.saturating_add(1),
                _ => 0,
            };
            if self.astray >= GIVES_HOME_UP || (self.astray > 0 && self.route.is_nowhere()) {
                (self.inner.home, self.astray) = (None, 0);
            }
        }
        if let Some(until) = self.rests.get_mut(deed) {
            *until = now + rest;
        }
    }

    /// Which deed it begins, if any: of the highest rank among those it may begin, one drawn by its weight;
    /// with `above`, only among those of a higher rank than that. One that swims goes somewhere: when nothing
    /// that it may do does, a walk without an aim, rested or not.
    fn pick(&mut self, ask: &Ask<'_>, above: Option<i8>) -> Option<usize> {
        let does = &ask.rules.does;
        let goes = |deed: &Deed| deed.steps.iter().any(Step::goes);
        let is_out = ask.wet == Wet::Swims && !ask.around.lives_in(ask.wet);
        let swims = is_out && does.iter().any(goes);
        let mut may: Vec<(usize, &Deed, f32)> = Vec::new();
        for ((index, deed), rested) in does.iter().enumerate().zip(&self.rests) {
            // Beside those found, one of their rank; above the one to cut, a higher one.
            let too_low = match (may.first(), above) {
                (Some((_, first, _)), _) => deed.rank < first.rank,
                (None, Some(above)) => deed.rank <= above,
                (None, None) => false,
            };
            if too_low
                || deed.asked
                || *rested > ask.now
                || (swims && !deed.steps.first().is_some_and(Step::goes))
            {
                continue;
            }
            let Some(weight) = self.weight(deed, ask) else {
                continue;
            };
            if may
                .first()
                .is_some_and(|(_, first, _)| deed.rank > first.rank)
            {
                may.clear();
            }
            may.push((index, deed, weight));
        }
        if may.is_empty() && swims && above.is_none() {
            let wanders = |deed: &Deed| {
                !deed.asked && matches!(deed.steps.first(), Some(Step::Wander { .. }))
            };
            may.extend(
                (does.iter().enumerate())
                    .filter(|(_, deed)| wanders(deed))
                    .map(|(index, deed)| (index, deed, deed.weight)),
            );
        }
        let (last, ..) = may.last()?;
        let last = *last;
        let all: f32 = may.iter().map(|(_, _, weight)| weight).sum();
        let mut drawn = self.draws.share() * all;
        for (index, _, weight) in &may {
            drawn -= weight;
            if drawn < 0.0 {
                return Some(*index);
            }
        }
        Some(last)
    }

    /// What `deed` weighs now; `None` when it may not begin.
    fn weight(&self, deed: &Deed, ask: &Ask<'_>) -> Option<f32> {
        let begins = |test: &Test| ask.holds(test, &self.inner);
        // One that would end at once is not begun.
        if !(deed.when.as_ref()).is_none_or(begins) || !(deed.lasts.as_ref()).is_none_or(begins) {
            return None;
        }
        let worth = ask.worth_of(deed, &self.inner);
        (worth >= LEAST_WORTH).then_some(deed.weight * worth)
    }
}

/// Why it does what it does, in words, for who writes creatures: English, as every tool's.
impl Mind {
    /// A line for what it does, for each of its gauges, those it knows of and its other deeds. `name` says who
    /// one is.
    pub fn why(&self, ask: &Ask<'_>, name: impl Fn(Other) -> String) -> Vec<String> {
        let rules = ask.rules;
        let mut lines = vec![match (self.doing, self.step_of(rules)) {
            (Some(doing), Some(step)) => {
                let deed = rules.does.get(doing.deed).map_or("?", |deed| &*deed.name);
                let since = seconds(ask.now.saturating_sub(doing.since));
                let left = seconds(doing.until.saturating_sub(ask.now));
                let step = step.name();
                let about =
                    (doing.about).map_or_else(String::new, |who| format!(" about {}", name(who)));
                let way = (self.route.told()).map_or_else(String::new, |way| format!(", {way}"));
                format!("does {deed} for {since}: {step}{about}{way}, {left} left at most")
            }
            _ => "does nothing".to_owned(),
        }];
        for (number, (gauge, _)) in rules.measures.iter().enumerate() {
            let value = ask.gauge(number, &self.inner) as f32 / 1000.0;
            lines.push(format!("{gauge} {value:.1}"));
        }
        let far = |met: &Met| apart(met.feet, ask.state.pos);
        let band = &self.inner.band;
        if let Some(leader) = &band.leader {
            lines.push(format!(
                "follows {} at {:.0} blocks, {} together",
                name(leader.met.who),
                far(&leader.met),
                band.count
            ));
        } else if band.count > 1 {
            lines.push(format!("leads a group of {}", band.count));
        } else if rules.group.is_some() {
            lines.push("alone of its group".to_owned());
        }
        if rules.breeds.is_some() {
            let mate = band.partner.as_ref();
            lines.push(match mate.filter(|_| self.is_ready(ask)) {
                Some(mate) => format!(
                    "may have young with {} at {:.0} blocks",
                    name(mate.met.who),
                    far(&mate.met)
                ),
                None if !self.is_ready(ask) => "has no young: its `when` does not hold".to_owned(),
                None if rules.matters.mate => {
                    "is ready to have young: none beside it is, or they are too many".to_owned()
                }
                None => "is ready to have young: the other comes".to_owned(),
            });
        }
        for (one, times) in rules.traits.iter().zip(&self.inner.traits) {
            let (times, from, to) = (*times as f32, one.from as f32, one.to as f32);
            lines.push(format!(
                "{} {:.2}, of {:.2} to {:.2}",
                one.name,
                times / 1000.0,
                from / 1000.0,
                to / 1000.0
            ));
        }
        if let Some(home) = self.inner.home {
            let far = apart(home, ask.state.pos);
            lines.push(format!("has its home at {far:.0} blocks"));
        }
        for known in &self.inner.knows {
            let ago = seconds(ask.now.saturating_sub(known.at));
            let how = if known.told { "told of" } else { "sensed" };
            lines.push(format!(
                "knows {} at {:.0} blocks, {how} {ago} ago",
                name(known.met.who),
                far(&known.met)
            ));
        }
        self.why_trusts(ask, &name, &mut lines);
        let current = self.doing.map(|doing| doing.deed);
        for ((index, deed), rested) in rules
            .does
            .iter()
            .enumerate()
            .zip((self.rests.iter().copied()).chain(std::iter::repeat(0)))
        {
            if current == Some(index) {
                continue;
            }
            let mut line = format!("{} (rank {}): ", deed.name, deed.rank);
            let unmet =
                |test: Option<&Test>| test.is_some_and(|test| !ask.holds(test, &self.inner));
            // Writing to a `String` never fails.
            let _ = if deed.asked {
                write!(line, "begins when it is asked")
            } else if rested > ask.now {
                write!(line, "rests {}", seconds(rested - ask.now))
            } else if unmet(deed.when.as_ref()) {
                write!(line, "its `when` does not hold")
            } else if unmet(deed.lasts.as_ref()) {
                write!(line, "its `while` does not hold")
            } else {
                let worth = ask.worth_of(deed, &self.inner);
                if worth < LEAST_WORTH {
                    write!(line, "worth {worth:.2}, too little")
                } else {
                    write!(line, "may begin, weighs {:.2}", deed.weight * worth)
                }
            };
            lines.push(line);
        }
        lines
    }
}

/// So many ticks, in seconds.
fn seconds(ticks: u64) -> String {
    format!("{:.1} s", ticks as f32 / TICK_HZ as f32)
}

#[cfg(test)]
mod tests;
