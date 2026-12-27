//! What a gauge holds as time passes (ADR 0086): a value, how fast it goes and the tick both were
//! true at ([`Flow`]). Nothing counts: a gauge read at every tick and one read after an hour hold
//! the same, so it costs only when what makes it go changes, or when a value a rule asks about is
//! reached, at a tick known in advance ([`Gauges::step`]).
//!
//! A value is counted in parts, [`PARTS`] to a thousandth: a rate in thousandths a second then moves
//! it by whole parts each tick, and nothing is lost to rounding however often the rate changes.
//! Integers only (INV-05).

use game_content::gauges::{
    AfterDeath, AtMin, GaugeBounds, GaugeTable, GaugeTest, MAX_GAUGE_VALUE, PackGauges, ShownTo,
};
use game_protocol::MoveInput;
use game_voxel::{BlockId, BlockRegistry, SubBlockPos};

use crate::physics::body::{BodyMotion, Modes};
use crate::physics::player::MoveState;
use crate::physics::swim::{fluid_at, fluid_contact};
use crate::{TICK_HZ, VoxelWorld};

/// Parts in a thousandth of a gauge's value.
const PARTS: i64 = TICK_HZ as i64;

/// The most a gauge may go up or down in a second, in thousandths, all its changes together.
const FASTEST: i64 = MAX_GAUGE_VALUE as i64;

/// What a player is doing, as far as a gauge may ask.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Doing(u16);

impl Doing {
    pub const WALKING: Self = Self(1);
    pub const SPRINTING: Self = Self(1 << 1);
    pub const SNEAKING: Self = Self(1 << 2);
    pub const SWIMMING: Self = Self(1 << 3);
    pub const FLYING: Self = Self(1 << 4);
    pub const STILL: Self = Self(1 << 5);
    pub const IN_FLUID: Self = Self(1 << 6);
    pub const BREATHLESS: Self = Self(1 << 7);
    /// The player builds without paying for blocks.
    pub const BUILDS_FREELY: Self = Self(1 << 8);
    /// The player is where nothing harms: what a harm takes as time passes takes nothing.
    pub const SAFE: Self = Self(1 << 9);

    /// This, and `other` if `also`.
    #[must_use]
    pub const fn with(self, other: Self, also: bool) -> Self {
        if also { Self(self.0 | other.0) } else { self }
    }

    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// What a body does and the fluid it is in at the end of a tick that brought its feet from `before` to `feet`, held as `body`
/// says (its posture's box and eyes). `breathable`: whether a fluid may be breathed. `None` while a
/// cell it is in is not loaded: what it did before still holds.
///
/// Whether it builds freely is the caller's to add.
pub fn doing(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: &BodyMotion,
    (before, feet): (SubBlockPos, SubBlockPos),
    movement: &MoveState,
    breathable: impl Fn(BlockId) -> bool,
) -> Option<(Doing, Option<BlockId>)> {
    const WAYS: u8 = MoveInput::FORWARD | MoveInput::BACK | MoveInput::LEFT | MoveInput::RIGHT;
    let fluid = fluid_contact(world, registry, body.aabb(feet))?;
    let eyes = SubBlockPos {
        y: feet.y.saturating_add(body.eyes),
        ..feet
    };
    let held = |button: u8| movement.prev_buttons & button != 0;
    let flying = movement.flying();
    // Asked to go somewhere, and going there: not against a wall, nor carried by what it stands on.
    let goes = held(WAYS) && (feet.x, feet.z) != (before.x, before.z);
    let doing = Doing::default()
        .with(Doing::WALKING, goes && movement.on_ground && !flying)
        .with(Doing::SPRINTING, goes && held(MoveInput::SPRINT))
        .with(
            Doing::SNEAKING,
            held(MoveInput::SNEAK) && body.can.has(Modes::SNEAK) && !flying,
        )
        .with(
            Doing::SWIMMING,
            fluid.is_some() && !movement.on_ground && !flying,
        )
        .with(Doing::FLYING, flying)
        .with(Doing::STILL, feet == before)
        .with(Doing::IN_FLUID, fluid.is_some())
        .with(
            Doing::BREATHLESS,
            fluid_at(world, registry, eyes)?.is_some_and(|fluid| !breathable(fluid)),
        );
    Some((doing, fluid.map(|contact| contact.fluid)))
}

/// A gauge's value as time passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Flow {
    /// The value at `since`, in parts.
    parts: i64,
    /// How much it goes up in a second, in thousandths: parts a tick.
    rate: i32,
    /// The tick of the world's clock both were true at.
    since: u64,
}

impl Flow {
    /// One of `value` thousandths that does not move, at `now`.
    #[must_use]
    pub const fn at_rest(value: i32, now: u64) -> Self {
        Self::moving(value, 0, now)
    }

    /// One of `value` thousandths at `now`, going up by `rate` thousandths a second.
    #[must_use]
    pub const fn moving(value: i32, rate: i32, now: u64) -> Self {
        Self {
            parts: value as i64 * PARTS,
            rate,
            since: now,
        }
    }

    /// How much it goes up in a second, in thousandths.
    #[must_use]
    pub const fn rate(&self) -> i32 {
        self.rate
    }

    /// Its value at `now`, in thousandths, rounded down; a `now` before it began counts as that
    /// moment.
    #[must_use]
    pub fn value(&self, now: u64, bounds: GaugeBounds) -> i32 {
        let value = self.parts_at(now, bounds).div_euclid(PARTS);
        // Within the bounds, which are `i32`s.
        i32::try_from(value).unwrap_or(bounds.max)
    }

    fn parts_at(&self, now: u64, bounds: GaugeBounds) -> i64 {
        let ticks = i64::try_from(now.saturating_sub(self.since)).unwrap_or(i64::MAX);
        let (min, max) = in_parts(bounds);
        self.parts
            .saturating_add(i64::from(self.rate).saturating_mul(ticks))
            // Not `clamp`, which panics on bounds out of order.
            .min(max)
            .max(min)
    }

    /// The first tick after `now` at which being at `mark` parts or above is no longer what it is
    /// at `now`, if its rate ever leads there.
    fn crosses(&self, mark: i64, now: u64, bounds: GaugeBounds) -> Option<u64> {
        let value = self.parts_at(now, bounds);
        let (min, max) = in_parts(bounds);
        let rate = i64::from(self.rate);
        let ticks = if value < mark && rate > 0 && mark <= max {
            // Up to it.
            (mark - value + rate - 1) / rate
        } else if value >= mark && rate < 0 && mark > min {
            // Just under it.
            (value - mark) / -rate + 1
        } else {
            return None;
        };
        u64::try_from(ticks)
            .ok()
            .and_then(|ticks| now.checked_add(ticks))
    }
}

fn in_parts(bounds: GaugeBounds) -> (i64, i64) {
    (i64::from(bounds.min) * PARTS, i64::from(bounds.max) * PARTS)
}

/// The rules of the packs' gauges, each named by its number ([`GaugeTable`]).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Gauges(Vec<Gauge>);

#[derive(Clone, PartialEq, Eq, Debug)]
struct Gauge {
    bounds: GaugeBounds,
    /// What a new player has of it, in thousandths.
    first: i32,
    changes: Vec<Change>,
    gives: Vec<Given>,
    /// Its player dies at its lowest value.
    kills: bool,
    /// Its player has what it had as it comes back from death.
    kept: bool,
    drains_free_builders: bool,
    /// Whether its player is told of it.
    told: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Change {
    /// In a second, in thousandths.
    each_s: i32,
    when: Option<Test>,
    /// The kind of harm it is, `pack:name`.
    harm: Option<Box<str>>,
}

/// A status its player has as long as `when` holds.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Given {
    /// `pack:name`.
    status: Box<str>,
    when: Test,
}

impl Change {
    fn holds(&self, doing: Doing, values: &[i64]) -> bool {
        (self.when.as_ref()).is_none_or(|when| when.holds(doing, values))
    }
}

/// A [`GaugeTest`] that names gauges by their number.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Test {
    Doing(Doing),
    /// The gauge of this number is at the first or above, and under the second, in parts.
    Gauge(usize, Option<i64>, Option<i64>),
    All(Vec<Test>),
    Any(Vec<Test>),
    Not(Box<Test>),
}

impl Test {
    /// `None` for one that names a gauge `table` has not: `load_gauges` lets none through.
    fn new(test: &GaugeTest, table: &GaugeTable) -> Option<Self> {
        let each = |tests: &[GaugeTest]| {
            tests
                .iter()
                .map(|test| Self::new(test, table))
                .collect::<Option<Vec<_>>>()
        };
        Some(match test {
            GaugeTest::Walking => Self::Doing(Doing::WALKING),
            GaugeTest::Sprinting => Self::Doing(Doing::SPRINTING),
            GaugeTest::Sneaking => Self::Doing(Doing::SNEAKING),
            GaugeTest::Swimming => Self::Doing(Doing::SWIMMING),
            GaugeTest::Flying => Self::Doing(Doing::FLYING),
            GaugeTest::Still => Self::Doing(Doing::STILL),
            GaugeTest::InFluid => Self::Doing(Doing::IN_FLUID),
            GaugeTest::Breathless => Self::Doing(Doing::BREATHLESS),
            GaugeTest::Gauge {
                name,
                at_least,
                under,
            } => {
                let parts = |value: Option<i32>| value.map(|value| i64::from(value) * PARTS);
                Self::Gauge(table.number(name)?, parts(*at_least), parts(*under))
            }
            GaugeTest::All(tests) => Self::All(each(tests)?),
            GaugeTest::Any(tests) => Self::Any(each(tests)?),
            GaugeTest::Not(test) => Self::Not(Box::new(Self::new(test, table)?)),
        })
    }

    /// Whether it holds for a player `doing` this whose gauges hold `values`, in parts.
    fn holds(&self, doing: Doing, values: &[i64]) -> bool {
        match self {
            Self::Doing(what) => doing.has(*what),
            Self::Gauge(number, at_least, under) => values.get(*number).is_some_and(|value| {
                at_least.is_none_or(|mark| *value >= mark) && under.is_none_or(|mark| *value < mark)
            }),
            Self::All(tests) => tests.iter().all(|test| test.holds(doing, values)),
            Self::Any(tests) => tests.iter().any(|test| test.holds(doing, values)),
            Self::Not(test) => !test.holds(doing, values),
        }
    }

    /// Calls `visit` with the number and the mark of each value a gauge is compared to.
    fn marks(&self, visit: &mut impl FnMut(usize, i64)) {
        match self {
            Self::Doing(_) => {}
            Self::Gauge(number, at_least, under) => {
                for mark in [at_least, under].into_iter().flatten() {
                    visit(*number, *mark);
                }
            }
            Self::All(tests) | Self::Any(tests) => {
                for test in tests {
                    test.marks(visit);
                }
            }
            Self::Not(test) => test.marks(visit),
        }
    }
}

/// The gauges of one player, by number.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct GaugesHeld {
    flows: Vec<Flow>,
    /// What the rates were last worked out for.
    doing: Doing,
    /// Whether each status the gauges give is held, in the order of [`Gauges::given`]; empty until worked
    /// out.
    given: Vec<bool>,
    /// When they are to be worked out again if nothing else changes.
    due: Option<u64>,
    /// What else decides how they go ([`Self::set_sway`]).
    sway: Sway,
}

/// What decides how a player's gauges go beside their own rules: its statuses, all together.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Sway {
    pub moves: Vec<Move>,
    /// The part of each harm that is not taken, in hundredths, by the harm's name.
    pub resists: Vec<(Box<str>, u8)>,
}

impl Sway {
    /// What is left of `each_s` thousandths a second that are the harm `harm`; what is no harm, or
    /// gives, is left whole.
    fn left(&self, each_s: i32, harm: Option<&str>) -> i32 {
        let resisted = (self.resists.iter())
            .find(|(name, _)| each_s < 0 && Some(&**name) == harm)
            .map_or(0, |(_, percent)| (*percent).min(100));
        let left = i64::from(each_s) * i64::from(100 - resisted) / 100;
        i32::try_from(left).unwrap_or(each_s)
    }
}

/// What moves a gauge as time passes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Move {
    /// The gauge's number.
    pub gauge: usize,
    /// In a second, in thousandths.
    pub each_s: i32,
    /// The kind of harm it is, `pack:name`.
    pub harm: Option<Box<str>>,
}

/// One thing that moves a gauge as time passes, or would: for who asks why it goes as it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pull<'a> {
    pub by: PulledBy,
    /// What it would do in a second, in thousandths.
    pub each_s: i32,
    /// The kind of harm it is, `pack:name`.
    pub harm: Option<&'a str>,
    /// What is left of it: some may be resisted.
    pub comes: i32,
    /// Why nothing is.
    pub stopped: Option<Stopped>,
}

/// Where what moves a gauge comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PulledBy {
    /// Its own `changes`, by its place there.
    Change(usize),
    /// [`Sway::moves`], by its place there.
    Move(usize),
}

/// Why what would move a gauge does not.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stopped {
    /// Its `when` does not hold.
    When,
    /// Its player is where nothing harms.
    Safe,
    /// Its player builds freely, and the gauge spares those who do.
    BuildsFreely,
}

impl GaugesHeld {
    /// Each gauge's value as time passes, by number.
    #[must_use]
    pub fn flows(&self) -> &[Flow] {
        &self.flows
    }

    /// What the rates were last worked out for.
    #[must_use]
    pub const fn doing(&self) -> Doing {
        self.doing
    }

    /// From `now` on, `sway` counts in place of what did.
    pub fn set_sway(&mut self, sway: Sway, now: u64) {
        if self.sway != sway {
            self.sway = sway;
            self.due = Some(now);
        }
    }
}

impl Gauges {
    #[must_use]
    pub fn new(packs: &PackGauges) -> Self {
        let table = packs.table();
        Self(
            packs
                .iter()
                .map(|(_, rules)| Gauge {
                    bounds: rules.bounds(),
                    first: rules.first(),
                    changes: rules
                        .changes
                        .iter()
                        .filter_map(|change| {
                            let when = match &change.when {
                                None => None,
                                Some(when) => Some(Test::new(when, &table)?),
                            };
                            Some(Change {
                                each_s: change.each_s,
                                when,
                                harm: change.harm.as_deref().map(Into::into),
                            })
                        })
                        .collect(),
                    gives: (rules.gives.iter())
                        .filter_map(|given| {
                            Some(Given {
                                status: given.status.as_str().into(),
                                when: Test::new(&given.when, &table)?,
                            })
                        })
                        .collect(),
                    kills: rules.at_min == Some(AtMin::Die),
                    kept: rules.after_death == AfterDeath::Keep,
                    drains_free_builders: rules.drains_free_builders,
                    told: rules.shown_to == ShownTo::Owner,
                })
                .collect(),
        )
    }

    /// What a player who enters the world at `now` holds: of each gauge what `saved` gives for its
    /// number, brought within its bounds, or what a new player has.
    pub fn held(&self, now: u64, saved: impl Fn(usize) -> Option<i32>) -> GaugesHeld {
        GaugesHeld {
            flows: (0..)
                .zip(&self.0)
                .map(|(number, gauge)| {
                    let value = saved(number).unwrap_or(gauge.first);
                    let value = value.min(gauge.bounds.max).max(gauge.bounds.min);
                    Flow::at_rest(value, now)
                })
                .collect(),
            doing: Doing::default(),
            given: Vec::new(),
            // At once: the rates are not worked out yet.
            due: Some(now),
            sway: Sway::default(),
        }
    }

    /// No gauge at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What the player who holds `held` is told of its gauges at `now`: number, value in
    /// thousandths, and how much it goes up in a second.
    pub fn told<'a>(
        &'a self,
        held: &'a GaugesHeld,
        now: u64,
    ) -> impl Iterator<Item = (usize, i32, i32)> + 'a {
        (0..)
            .zip(self.0.iter().zip(&held.flows))
            .filter(|(_, (gauge, _))| gauge.told)
            .map(move |(number, (gauge, flow))| (number, flow.value(now, gauge.bounds), flow.rate))
    }

    /// The value of the gauge `number` at `now`, in thousandths.
    #[must_use]
    pub fn value(&self, held: &GaugesHeld, number: usize, now: u64) -> Option<i32> {
        let (gauge, flow) = (self.0.get(number)?, held.flows.get(number)?);
        Some(flow.value(now, gauge.bounds))
    }

    /// Sets the gauge `number` to `value` thousandths at `now`, brought within its bounds; what it
    /// holds then, or nothing for a number that is no gauge's.
    pub fn set(&self, held: &mut GaugesHeld, number: usize, value: i32, now: u64) -> Option<i32> {
        let (gauge, flow) = (self.0.get(number)?, held.flows.get_mut(number)?);
        let value = value.min(gauge.bounds.max).max(gauge.bounds.min);
        *flow = Flow::moving(value, flow.rate, now);
        // The rules may ask about it.
        held.due = Some(now);
        Some(value)
    }

    /// Adds `amount` thousandths to the gauge `number` at `now`, as [`Self::set`] sets it. What it
    /// holds under a thousandth is kept.
    pub fn add(&self, held: &mut GaugesHeld, number: usize, amount: i32, now: u64) -> Option<i32> {
        let (gauge, flow) = (self.0.get(number)?, held.flows.get_mut(number)?);
        let (min, max) = in_parts(gauge.bounds);
        let parts = flow.parts_at(now, gauge.bounds) + i64::from(amount) * PARTS;
        flow.parts = parts.min(max).max(min);
        flow.since = now;
        held.due = Some(now);
        Some(flow.value(now, gauge.bounds))
    }

    /// The tick `now` of a player who is `doing` this: works out again how fast each gauge goes if
    /// what it depends on changed. `true` when a rate changed.
    ///
    /// Once the rates are known, the next time they may change by themselves is when a gauge reaches
    /// a value a rule compares it to.
    pub fn step(&self, held: &mut GaugesHeld, doing: Doing, now: u64) -> bool {
        if doing == held.doing && held.due.is_none_or(|due| now < due) {
            return false;
        }
        held.doing = doing;
        let values = self.values(held, now);
        let mut changed = false;
        let gauges = (0..).zip(self.0.iter().zip(&mut held.flows)).zip(&values);
        for ((number, (gauge, flow)), value) in gauges {
            let rate = gauge.rate(doing, &values, number, &held.sway);
            if rate != flow.rate {
                *flow = Flow {
                    parts: *value,
                    rate,
                    since: now,
                };
                changed = true;
            }
        }
        held.given = (self.0.iter())
            .flat_map(|gauge| gauge.gives.iter().map(move |given| (gauge, given)))
            .map(|(gauge, given)| !gauge.spares(doing) && given.when.holds(doing, &values))
            .collect();
        held.due = self.next_change(&held.flows, now);
        changed
    }

    /// What moves the gauge `number` of the player who holds `held` at `now`, and what would.
    #[must_use]
    pub fn pulls<'a>(&'a self, held: &'a GaugesHeld, number: usize, now: u64) -> Vec<Pull<'a>> {
        let Some(gauge) = self.0.get(number) else {
            return Vec::new();
        };
        let values = self.values(held, now);
        let pulls = gauge.pulls(held.doing, &values, number, &held.sway);
        pulls.collect()
    }

    /// The statuses the gauges give, each with whether the player who holds `held` has it since the last
    /// time its gauges were worked out; none before the first.
    pub fn given<'a>(&'a self, held: &GaugesHeld) -> impl Iterator<Item = (&'a str, bool)> {
        let given = self.0.iter().flat_map(|gauge| &gauge.gives);
        given
            .map(|given| &*given.status)
            .zip(held.given.iter().copied())
    }

    /// The value of each gauge at `now`, in parts.
    fn values(&self, held: &GaugesHeld, now: u64) -> Vec<i64> {
        self.0
            .iter()
            .zip(&held.flows)
            .map(|(gauge, flow)| flow.parts_at(now, gauge.bounds))
            .collect()
    }

    /// Takes `amount` thousandths from the gauge `number` at `now`, unless the player builds freely and
    /// the gauge spares those who do; whether it took any.
    pub fn harm(&self, held: &mut GaugesHeld, number: usize, amount: i32, now: u64) -> bool {
        let spared = (self.0.get(number)).is_none_or(|gauge| gauge.spares(held.doing));
        !spared && self.take(held, number, amount, now)
    }

    /// [`Self::harm`], whoever the player is.
    pub fn take(&self, held: &mut GaugesHeld, number: usize, amount: i32, now: u64) -> bool {
        amount > 0 && self.add(held, number, -amount, now).is_some()
    }

    /// Whether a gauge that kills is at its lowest value at `now`.
    #[must_use]
    pub fn emptied(&self, held: &GaugesHeld, now: u64) -> bool {
        self.killer(held, now).is_some()
    }

    /// The number of the first gauge that kills and is at its lowest value.
    fn killer(&self, held: &GaugesHeld, now: u64) -> Option<usize> {
        self.0.iter().zip(&held.flows).position(|(gauge, flow)| {
            gauge.kills && flow.parts_at(now, gauge.bounds) <= in_parts(gauge.bounds).0
        })
    }

    /// The kind of harm that brought to its lowest, by a change of its own, the gauge that kills:
    /// the change that takes the most among those that do and name one.
    #[must_use]
    pub fn killed_by<'a>(&'a self, held: &'a GaugesHeld, now: u64) -> Option<&'a str> {
        self.harm_of(held, self.killer(held, now)?, now)
    }

    /// The kind of harm that takes from a player as time passes, by a change that names one: of the first
    /// gauge with something left that goes down by one, the change that takes the most.
    #[must_use]
    pub fn drained_by<'a>(&'a self, held: &'a GaugesHeld, now: u64) -> Option<&'a str> {
        let gauges = (0..).zip(self.0.iter().zip(&held.flows));
        gauges
            .filter(|(_, (gauge, flow))| {
                flow.rate < 0 && flow.parts_at(now, gauge.bounds) > in_parts(gauge.bounds).0
            })
            .find_map(|(number, _)| self.harm_of(held, number, now))
    }

    /// The kind of harm by which the gauge `number` goes down by itself: the change that takes the most
    /// among those that do and name one.
    fn harm_of<'a>(&'a self, held: &'a GaugesHeld, number: usize, now: u64) -> Option<&'a str> {
        let gauge = self.0.get(number)?;
        if gauge.spares(held.doing) {
            return None;
        }
        let values = self.values(held, now);
        let own = (gauge.changes.iter())
            .filter(|change| change.holds(held.doing, &values))
            .map(|change| (change.each_s, change.harm.as_deref()));
        let moves = (held.sway.moves.iter())
            .filter(|moved| moved.gauge == number)
            .map(|moved| (moved.each_s, moved.harm.as_deref()));
        own.chain(moves)
            .filter_map(|(each_s, harm)| Some((held.sway.left(each_s, harm), harm?)))
            .filter(|(each_s, _)| *each_s < 0)
            .min()
            .map(|(_, harm)| harm)
    }

    /// Holds every gauge at what it is at `now`, until [`Self::come_back`].
    pub fn stop(&self, held: &mut GaugesHeld, now: u64) {
        for (gauge, flow) in self.0.iter().zip(&mut held.flows) {
            flow.parts = flow.parts_at(now, gauge.bounds);
            flow.rate = 0;
            flow.since = now;
        }
        held.due = None;
    }

    /// What a player has as it comes back from death at `now`: of each gauge what a new player has,
    /// unless it is kept.
    pub fn come_back(&self, held: &mut GaugesHeld, now: u64) {
        self.stop(held, now);
        for (gauge, flow) in self.0.iter().zip(&mut held.flows) {
            if !gauge.kept {
                *flow = Flow::at_rest(gauge.first, now);
            }
        }
        held.due = Some(now);
    }

    /// The first tick after `now` at which a gauge passes a value a rule or a status compares it to.
    fn next_change(&self, flows: &[Flow], now: u64) -> Option<u64> {
        let mut next: Option<u64> = None;
        let changes = self.0.iter().flat_map(|gauge| &gauge.changes);
        let given = self.0.iter().flat_map(|gauge| &gauge.gives);
        let tests = (changes.filter_map(|change| change.when.as_ref()))
            .chain(given.map(|given| &given.when));
        for when in tests {
            when.marks(&mut |number, mark| {
                let crossed = self
                    .0
                    .get(number)
                    .zip(flows.get(number))
                    .and_then(|(gauge, flow)| flow.crosses(mark, now, gauge.bounds));
                next = match (next, crossed) {
                    (Some(next), Some(crossed)) => Some(next.min(crossed)),
                    (next, crossed) => next.or(crossed),
                };
            });
        }
        next
    }
}

impl Gauge {
    /// Whether nothing takes from it while its player is `doing` this.
    const fn spares(&self, doing: Doing) -> bool {
        doing.has(Doing::BUILDS_FREELY) && !self.drains_free_builders
    }

    /// What moves it, itself being the gauge `number`, or would, and what comes of each.
    fn pulls<'a>(
        &'a self,
        doing: Doing,
        values: &[i64],
        number: usize,
        sway: &'a Sway,
    ) -> impl Iterator<Item = Pull<'a>> {
        let own = (0..).zip(&self.changes).map(move |(at, change)| {
            let holds = change.holds(doing, values);
            let by = PulledBy::Change(at);
            (by, change.each_s, change.harm.as_deref(), holds)
        });
        let moves = (0..).zip(&sway.moves);
        let moves = (moves.filter(move |(_, moved)| moved.gauge == number)).map(|(at, moved)| {
            (
                PulledBy::Move(at),
                moved.each_s,
                moved.harm.as_deref(),
                true,
            )
        });
        let (spared, safe) = (self.spares(doing), doing.has(Doing::SAFE));
        own.chain(moves).map(move |(by, each_s, harm, holds)| {
            let takes = each_s <= 0;
            let stopped = if !holds {
                Some(Stopped::When)
            } else if takes && safe && harm.is_some() {
                Some(Stopped::Safe)
            } else if takes && spared {
                Some(Stopped::BuildsFreely)
            } else {
                None
            };
            Pull {
                by,
                each_s,
                harm,
                comes: if stopped.is_some() {
                    0
                } else {
                    sway.left(each_s, harm)
                },
                stopped,
            }
        })
    }

    /// How much it goes up in a second, in thousandths, itself being the gauge `number`.
    fn rate(&self, doing: Doing, values: &[i64], number: usize, sway: &Sway) -> i32 {
        let pulls = self.pulls(doing, values, number, sway);
        let rate: i64 = pulls.map(|pull| i64::from(pull.comes)).sum();
        i32::try_from(rate.clamp(-FASTEST, FASTEST)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
