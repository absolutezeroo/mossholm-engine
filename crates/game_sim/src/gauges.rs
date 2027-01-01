//! What a gauge holds as time passes (ADR 0086): a value, how fast it goes and the tick both were
//! true at ([`Flow`]). Nothing counts: a gauge read at every tick and one read after an hour hold
//! the same, so it costs only when what makes it go changes, or when a value a rule asks about is
//! reached, at a tick known in advance ([`Gauges::step`]).
//!
//! A value is counted in parts, [`PARTS`] to a thousandth: a rate in thousandths a second then moves
//! it by whole parts each tick, and nothing is lost to rounding however often the rate changes.
//! Integers only (INV-05).

use game_content::gauges::{
    AfterDeath, AtMin, GaugeBounds, GaugeTable, GaugeTest, MAX_GAUGE_VALUE, MaxMoves, PackGauges,
    ShownTo,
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

/// The least that stays between a gauge's bounds once statuses lowered its highest value, in thousandths,
/// unless its file leaves less: lowering it never brings the gauge to its lowest value, which may kill.
const LEAST_ROOM: i64 = 1000;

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
    /// The player's mode keeps harm from taking anything from it (ADR 0099).
    pub const UNHARMED: Self = Self(1 << 8);
    /// The player is where nothing harms: what a harm takes as time passes takes nothing.
    pub const SAFE: Self = Self(1 << 9);
    /// The player's mode keeps its gauges from going down by themselves (ADR 0099).
    pub const UNDRAINED: Self = Self(1 << 10);
    pub const GLIDING: Self = Self(1 << 11);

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
/// What its mode and the place spare it is the caller's to add.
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
        .with(Doing::GLIDING, movement.gliding())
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

/// Whether something may be done that is for a gauge under the value `under`, of a player who has `value` of
/// it and may have `max` at most: nobody is under what it cannot reach, so one who is full never may.
#[must_use]
pub const fn is_under(value: i32, under: i32, max: i32) -> bool {
    value < under && value < max
}

/// The value that is as far between the bounds `to` as `parts` is between `from`, which have the same lowest
/// one. What is over the lowest stays over it.
fn as_full(parts: i64, from: GaugeBounds, to: GaugeBounds) -> i64 {
    let ((min, old), (_, new)) = (in_parts(from), in_parts(to));
    let over = parts - min;
    if over <= 0 || old <= min {
        return parts;
    }
    // Wider than what it multiplies: two gauges' rooms in parts do not fit in 64 bits.
    let share = i128::from(over) * i128::from(new - min) / i128::from(old - min);
    min + i64::try_from(share).unwrap_or(new - min).max(1)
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
    /// It stays as full as it was when its highest value moves.
    shares: bool,
    in_every_mode: bool,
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

/// A status its player has as long as `when` holds, and then until `until` does.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Given {
    /// `pack:name`.
    status: Box<str>,
    when: Test,
    /// Without it, as soon as `when` no longer holds.
    until: Option<Test>,
}

impl Given {
    /// Whether its player has it now, who `had` it until now or not.
    fn holds(&self, had: bool, doing: Doing, values: &[i64]) -> bool {
        let stays = || (self.until.as_ref()).is_some_and(|until| !until.holds(doing, values));
        self.when.holds(doing, values) || (had && stays())
    }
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
            GaugeTest::Gliding => Self::Doing(Doing::GLIDING),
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
    /// Between which values each is: those of its file, but for what `sway` moves.
    bounds: Vec<GaugeBounds>,
    /// The flows are what was saved, which may be over bounds that the statuses saved with them have not
    /// moved yet.
    entering: bool,
    /// What the rates were last worked out for.
    doing: Doing,
    /// Whether each status the gauges give is held, in the order of [`Gauges::given`]; empty until worked
    /// out.
    given: Vec<bool>,
    /// The tick all of it was last worked out at.
    worked_out: Option<u64>,
    /// When they are to be worked out again if nothing else changes.
    due: Option<u64>,
    /// What else decides how they go ([`Gauges::set_sway`]).
    sway: Sway,
}

/// What decides how a player's gauges go beside their own rules: its statuses, all together.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Sway {
    pub moves: Vec<Move>,
    /// How much the highest value of a gauge goes up, or down under 0, in thousandths, by the gauge's number.
    /// Those of one gauge add up.
    pub raises: Vec<(usize, i32)>,
    /// The part of each harm that is not taken, in hundredths, by the harm's name.
    pub resists: Vec<(Box<str>, u8)>,
    /// What the changes of a gauge's own rules that are no harm are multiplied by, in thousandths, by the gauge's
    /// number. One that is not there goes as its rules say.
    pub paces: Vec<(usize, i32)>,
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

    /// `each_s` thousandths a second of the own rules of the gauge `number`, at its pace.
    fn paced(&self, number: usize, each_s: i32) -> i32 {
        let pace = self.paces.iter().find(|(gauge, _)| *gauge == number);
        pace.map_or(each_s, |(_, pace)| {
            let paced = i64::from(each_s) * i64::from(*pace) / 1000;
            i32::try_from(paced).unwrap_or(each_s)
        })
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

/// A harm that takes from a gauge as time passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Drain<'a> {
    /// The gauge's number.
    pub gauge: usize,
    /// The kind of harm it is, `pack:name`.
    pub harm: &'a str,
    /// What it takes in a second, in thousandths, over 0: what is left of it, some being resisted.
    pub takes: i32,
    /// The tick from which it takes nothing more, if all goes on so: the gauge has nothing left, or it is full and gets
    /// back as much as it loses.
    pub until: Option<u64>,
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
    /// Its player's mode spares it.
    Mode,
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

    /// The tick at which what moves the gauges was last worked out: it is the same until another.
    #[must_use]
    pub const fn worked_out(&self) -> Option<u64> {
        self.worked_out
    }

    /// Between which values the gauge `number` is, what moves its highest one counted.
    #[must_use]
    pub fn bounds(&self, number: usize) -> Option<GaugeBounds> {
        self.bounds.get(number).copied()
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
                                until: match &given.until {
                                    None => None,
                                    Some(until) => Some(Test::new(until, &table)?),
                                },
                            })
                        })
                        .collect(),
                    kills: rules.at_min == Some(AtMin::Die),
                    kept: rules.after_death == AfterDeath::Keep,
                    shares: rules.when_max_moves == MaxMoves::Share,
                    in_every_mode: rules.in_every_mode,
                    told: rules.shown_to == ShownTo::Owner,
                })
                .collect(),
        )
    }

    /// What a player who enters the world at `now` holds: of each gauge what `saved` gives for its
    /// number, or what a new player has. What was saved is brought within the gauge's bounds once
    /// [`Self::set_sway`] says what moves them, at the first [`Self::step`] at the latest; it reads as if
    /// it were until then.
    pub fn held(&self, now: u64, saved: impl Fn(usize) -> Option<i32>) -> GaugesHeld {
        GaugesHeld {
            flows: (0..)
                .zip(&self.0)
                .map(|(number, gauge)| {
                    let value = saved(number).unwrap_or(gauge.first);
                    let value = value.min(MAX_GAUGE_VALUE).max(gauge.bounds.min);
                    Flow::at_rest(value, now)
                })
                .collect(),
            bounds: self.0.iter().map(|gauge| gauge.bounds).collect(),
            entering: true,
            doing: Doing::default(),
            given: Vec::new(),
            worked_out: None,
            // At once: the rates are not worked out yet.
            due: Some(now),
            sway: Sway::default(),
        }
    }

    /// From `now` on, `sway` counts in place of what did. `true` when it moved the highest value of a gauge:
    /// the gauge then has what its file says (`when_max_moves`), never more than it may.
    pub fn set_sway(&self, held: &mut GaugesHeld, sway: Sway, now: u64) -> bool {
        let entering = std::mem::take(&mut held.entering);
        if held.sway == sway && !entering {
            return false;
        }
        let mut moved = false;
        let flows = held.flows.iter_mut().zip(&mut held.bounds);
        for ((number, gauge), (flow, bounds)) in (0..).zip(&self.0).zip(flows) {
            let to = gauge.bounds_under(number, &sway);
            if to == *bounds && !entering {
                continue;
            }
            // Read before they move: what is over the old ones was never had.
            let parts = if entering {
                flow.parts
            } else {
                flow.parts_at(now, *bounds)
            };
            let parts = if gauge.shares && !entering {
                as_full(parts, *bounds, to)
            } else {
                parts
            };
            let (min, max) = in_parts(to);
            flow.parts = parts.min(max).max(min);
            flow.since = now;
            moved |= to != *bounds;
            *bounds = to;
        }
        held.sway = sway;
        held.due = Some(now);
        moved
    }

    /// Each gauge with what `held` has of it and between which values.
    fn holding<'a>(
        &'a self,
        held: &'a GaugesHeld,
    ) -> impl Iterator<Item = (&'a Gauge, &'a Flow, GaugeBounds)> {
        let flows = held.flows.iter().zip(&held.bounds);
        (self.0.iter().zip(flows)).map(|(gauge, (flow, bounds))| (gauge, flow, *bounds))
    }

    /// No gauge at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What the player who holds `held` is told of its gauges at `now`: number, value in
    /// thousandths, how much it goes up in a second, and its highest value.
    pub fn told<'a>(
        &'a self,
        held: &'a GaugesHeld,
        now: u64,
    ) -> impl Iterator<Item = (usize, i32, i32, i32)> + 'a {
        (0..)
            .zip(self.holding(held))
            .filter(|(_, (gauge, ..))| gauge.told)
            .map(move |(number, (_, flow, bounds))| {
                (number, flow.value(now, bounds), flow.rate, bounds.max)
            })
    }

    /// The value of the gauge `number` at `now`, in thousandths.
    #[must_use]
    pub fn value(&self, held: &GaugesHeld, number: usize, now: u64) -> Option<i32> {
        let flow = held.flows.get(number)?;
        Some(flow.value(now, held.bounds(number)?))
    }

    /// Sets the gauge `number` to `value` thousandths at `now`, brought within its bounds; what it
    /// holds then, or nothing for a number that is no gauge's.
    pub fn set(&self, held: &mut GaugesHeld, number: usize, value: i32, now: u64) -> Option<i32> {
        let (gauge, bounds) = (self.0.get(number)?, held.bounds(number)?);
        let flow = held.flows.get_mut(number)?;
        let value = value.min(bounds.max).max(bounds.min);
        *flow = Flow::moving(value, flow.rate, now);
        gauge.stay_emptied(flow);
        // The rules may ask about it.
        held.due = Some(now);
        Some(value)
    }

    /// Adds `amount` thousandths to the gauge `number` at `now`, as [`Self::set`] sets it. What it
    /// holds under a thousandth is kept.
    pub fn add(&self, held: &mut GaugesHeld, number: usize, amount: i32, now: u64) -> Option<i32> {
        let (gauge, bounds) = (self.0.get(number)?, held.bounds(number)?);
        let flow = held.flows.get_mut(number)?;
        let (min, max) = in_parts(bounds);
        let parts = flow.parts_at(now, bounds) + i64::from(amount) * PARTS;
        flow.parts = parts.min(max).max(min);
        flow.since = now;
        gauge.stay_emptied(flow);
        held.due = Some(now);
        Some(flow.value(now, bounds))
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
        if std::mem::take(&mut held.entering) {
            for (flow, bounds) in held.flows.iter_mut().zip(&held.bounds) {
                flow.parts = flow.parts_at(now, *bounds);
                flow.since = now;
            }
        }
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
        let had = std::mem::take(&mut held.given);
        // None was had before the first time.
        let had = had.into_iter().chain(std::iter::repeat(false));
        held.given = (self.0.iter())
            .flat_map(|gauge| gauge.gives.iter().map(move |given| (gauge, given)))
            .zip(had)
            .map(|((gauge, given), had)| !gauge.keeps(doing) && given.holds(had, doing, &values))
            .collect();
        held.worked_out = Some(now);
        held.due = self.next_change(held, now);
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

    /// The harms that take from the gauges of the player who holds `held` as time passes, as of `now`, when what
    /// moves them was just worked out. Those of one kind on one gauge are told one by one.
    #[must_use]
    pub fn drains<'a>(&'a self, held: &'a GaugesHeld, now: u64) -> Vec<Drain<'a>> {
        let values = self.values(held, now);
        let mut drains = Vec::new();
        for (number, (gauge, flow, bounds)) in (0..).zip(self.holding(held)) {
            let rate = i64::from(flow.rate);
            let (value, (min, max)) = (flow.parts_at(now, bounds), in_parts(bounds));
            let ticks = match rate {
                ..0 => Some((value - min - rate - 1) / -rate),
                0 => (value >= max).then_some(0),
                1.. => Some((max - value + rate - 1) / rate),
            };
            let until = ticks
                .and_then(|ticks| u64::try_from(ticks).ok())
                .and_then(|ticks| now.checked_add(ticks));
            let harms = gauge.pulls(held.doing, &values, number, &held.sway);
            drains.extend(harms.filter(|pull| pull.comes < 0).filter_map(|pull| {
                Some(Drain {
                    gauge: number,
                    harm: pull.harm?,
                    takes: pull.comes.saturating_neg(),
                    until,
                })
            }));
        }
        drains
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
        self.holding(held)
            .map(|(_, flow, bounds)| flow.parts_at(now, bounds))
            .collect()
    }

    /// Takes `amount` thousandths from the gauge `number` at `now`, unless its mode spares
    /// the player and the gauge goes by it; whether it took any.
    pub fn harm(&self, held: &mut GaugesHeld, number: usize, amount: i32, now: u64) -> bool {
        let spared = (self.0.get(number)).is_none_or(|gauge| gauge.unharmed(held.doing));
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

    /// Whether its player is told of the gauge `number`.
    #[must_use]
    pub fn is_told(&self, number: usize) -> bool {
        self.0.get(number).is_some_and(|gauge| gauge.told)
    }

    /// The number of the first gauge that kills and is at its lowest value at `now`.
    #[must_use]
    pub fn killer(&self, held: &GaugesHeld, now: u64) -> Option<usize> {
        self.holding(held).position(|(gauge, flow, bounds)| {
            gauge.kills && flow.parts_at(now, bounds) <= in_parts(bounds).0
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
        let gauges = (0..).zip(self.holding(held));
        gauges
            .filter(|(_, (_, flow, bounds))| {
                flow.rate < 0 && flow.parts_at(now, *bounds) > in_parts(*bounds).0
            })
            .find_map(|(number, _)| self.harm_of(held, number, now))
    }

    /// The kind of harm by which the gauge `number` goes down by itself: the change that takes the most
    /// among those that do and name one.
    fn harm_of<'a>(&'a self, held: &'a GaugesHeld, number: usize, now: u64) -> Option<&'a str> {
        let gauge = self.0.get(number)?;
        if gauge.unharmed(held.doing) {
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
        for (flow, bounds) in held.flows.iter_mut().zip(&held.bounds) {
            flow.parts = flow.parts_at(now, *bounds);
            flow.rate = 0;
            flow.since = now;
        }
        held.entering = false;
        held.due = None;
    }

    /// What a player has as it comes back from death at `now`: of each gauge what a new player has,
    /// unless it is kept.
    pub fn come_back(&self, held: &mut GaugesHeld, now: u64) {
        self.stop(held, now);
        // None of what they gave is carried over.
        held.given.fill(false);
        for (gauge, flow) in self.0.iter().zip(&mut held.flows) {
            if !gauge.kept {
                *flow = Flow::at_rest(gauge.first, now);
            }
        }
        held.due = Some(now);
    }

    /// The first tick after `now` at which a gauge passes a value a rule or a status compares it to.
    fn next_change(&self, held: &GaugesHeld, now: u64) -> Option<u64> {
        let mut next: Option<u64> = None;
        let changes = self.0.iter().flat_map(|gauge| &gauge.changes);
        let given = self.0.iter().flat_map(|gauge| &gauge.gives);
        let tests = (changes.filter_map(|change| change.when.as_ref()))
            .chain(given.flat_map(|given| std::iter::once(&given.when).chain(&given.until)));
        for when in tests {
            when.marks(&mut |number, mark| {
                let crossed = (held.flows.get(number))
                    .zip(held.bounds(number))
                    .and_then(|(flow, bounds)| flow.crosses(mark, now, bounds));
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
    /// Between which values it is, itself being the gauge `number`, while `sway` counts.
    fn bounds_under(&self, number: usize, sway: &Sway) -> GaugeBounds {
        let raises = sway.raises.iter().filter(|(gauge, _)| *gauge == number);
        let raised: i64 = raises.map(|(_, by)| i64::from(*by)).sum();
        let (min, max) = (i64::from(self.bounds.min), i64::from(self.bounds.max));
        let least = (min + LEAST_ROOM).min(max);
        let max = (max + raised).min(i64::from(MAX_GAUGE_VALUE)).max(least);
        GaugeBounds {
            // Between two `i32`s.
            max: i32::try_from(max).unwrap_or(self.bounds.max),
            ..self.bounds
        }
    }

    /// `flow`, just written, stays at its lowest where that kills, until [`Gauges::step`] works its rate
    /// out again: the death is looked for a tick later, when a gauge that goes up by itself would
    /// already hold something.
    fn stay_emptied(&self, flow: &mut Flow) {
        if self.kills && flow.parts <= in_parts(self.bounds).0 {
            flow.rate = 0;
        }
    }

    /// Whether no harm takes from it while its player is `doing` this.
    const fn unharmed(&self, doing: Doing) -> bool {
        doing.has(Doing::UNHARMED) && !self.in_every_mode
    }

    /// Whether it does not go down by itself, nor give its statuses, while its player is `doing` this.
    const fn keeps(&self, doing: Doing) -> bool {
        doing.has(Doing::UNDRAINED) && !self.in_every_mode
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
            let harm = change.harm.as_deref();
            let each_s = match harm {
                None => sway.paced(number, change.each_s),
                Some(_) => change.each_s,
            };
            (by, each_s, harm, holds)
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
        let (unharmed, kept) = (self.unharmed(doing), self.keeps(doing));
        let safe = doing.has(Doing::SAFE);
        own.chain(moves).map(move |(by, each_s, harm, holds)| {
            let takes = each_s <= 0;
            let stopped = if !holds {
                Some(Stopped::When)
            } else if takes && safe && harm.is_some() {
                Some(Stopped::Safe)
            } else if takes && (if harm.is_some() { unharmed } else { kept }) {
                Some(Stopped::Mode)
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
