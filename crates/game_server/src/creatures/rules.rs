//! What a creature's file says ([`game_content::creatures`]), made ready for its mind: each name is a number of
//! this world's, so that nothing is looked up as it thinks. The content was checked: what names nothing here
//! is left out, and a deed that needs it with it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_content::creatures::{
    self as files, Between, Clings, Creature, CreatureSenses, CreatureStrike, CreatureTest,
    Feeling, Pace, TakesGauge,
};
use game_content::gauges::GaugeBounds;
use game_content::items::ItemRegistry;
use game_protocol::ActName;
use game_sim::{HOUR, TICK_HZ};
use game_voxel::{BlockRegistry, ItemTypeId, SUB_BLOCK_UNITS, registry::BlockType};

use super::brings::Brings;
use super::senses::reach;
use super::way::Ground;
use super::{KindId, Passing, Perils};
use crate::edit::WorksOn;

/// What one that sleeps plays, and one that hides.
const SLEEPS: &str = "sleep";
const HIDES: &str = "hide";
/// How high above the ground one holds on to a block, in blocks, unless its file says.
const CLINGS_UP: Between = Between::new(2.0, 6.0);

/// Those a file speaks of.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Whom {
    Player,
    Kinds(BTreeSet<KindId>),
    /// The one that moves this gauge the most.
    Cause(usize),
    /// The one that leads its group.
    Leader,
    /// The nearest of its group.
    Group,
    /// The one it came with or was born of.
    Parent,
    /// The nearest that came with it or was born of it.
    Young,
    /// The nearest it may have young with now.
    Mate,
    /// The one that harmed it last.
    Striker,
    /// A player it trusts so much at least, in thousandths.
    Trusted(i32),
    /// A player it trusts less than this, in thousandths.
    Stranger(i32),
    /// A player who has one of these in hand.
    Holding(BTreeSet<ItemTypeId>),
}

/// Something a player may do to one with what is in hand.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Takes {
    pub name: Box<str>,
    /// `None`: an empty hand.
    pub of: Option<BTreeSet<ItemTypeId>>,
    /// How many of the item go; 0: it stays, and is worn.
    pub takes: u16,
    pub when: Option<Test>,
    /// In thousandths, as all that follows.
    pub trusts: i32,
    /// Each with what it moves by.
    pub gauges: Vec<(usize, i32)>,
    pub trust: i32,
    /// Among its deeds.
    pub does: Option<usize>,
    /// The table of what comes of it.
    pub gives: Option<Box<str>>,
    /// What comes in hand in place of what goes.
    pub leaves: Option<ItemTypeId>,
    /// What it becomes at once.
    pub becomes: Option<KindId>,
    /// How much sooner it grows, in ticks.
    pub ages: u64,
}

impl Takes {
    /// Whether it is about `item`, or an empty hand.
    pub fn is_of(&self, item: Option<ItemTypeId>) -> bool {
        match (&self.of, item) {
            (None, None) => true,
            (Some(of), Some(item)) => of.contains(&item),
            _ => false,
        }
    }
}

/// What a strike throws.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Throws {
    /// Its projectile, by its whole name.
    pub projectile: Box<str>,
    /// In thousandths of a block a second.
    pub speed: u32,
    /// In thousandths of a degree, as `apart`.
    pub spread: u32,
    pub shots: u8,
    pub apart: i32,
}

/// A way a kind strikes.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Strike {
    /// The act it plays meanwhile too.
    pub name: ActName,
    /// The kind of harm.
    pub harm: Box<str>,
    /// In thousandths.
    pub amount: i32,
    /// What leaves it in place of a blow: then the two above say nothing.
    pub throws: Option<Throws>,
    /// From one body to the other, in blocks.
    pub reach: f32,
    /// In thousandths of a block a second.
    pub push: u16,
    /// In ticks: from its beginning until it lands, and until the next one.
    pub lands: u64,
    pub every: u64,
}

/// What a blow that takes something does to what one feels.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct WhenStruck {
    /// In thousandths, as what follows.
    pub trust: i32,
    /// Each with what it moves by.
    pub gauges: Vec<(usize, i32)>,
    pub back: Option<StruckBack>,
}

/// What it does to who struck it from near.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct StruckBack {
    /// The kind of harm.
    pub harm: Box<str>,
    /// In thousandths.
    pub amount: i32,
    /// From one body to the other, in blocks.
    pub within: f32,
}

/// Those a kind keeps to.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Group {
    /// In blocks.
    pub within: f32,
    /// Itself counted; 2 at least.
    pub most: usize,
    pub kinds: BTreeSet<KindId>,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Call {
    pub name: ActName,
    /// In blocks, by one that hears at 1.
    pub reaches: f32,
    pub about: Option<Whom>,
}

/// A call it makes by itself.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Voice {
    /// Among its calls.
    pub call: usize,
    pub when: Option<Test>,
    pub every: Between,
}

/// What a call does to one that hears it.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Heeds {
    pub call: ActName,
    pub of: BTreeSet<KindId>,
    pub gauge: usize,
    /// In thousandths.
    pub adds: i32,
    pub when: Option<Test>,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Feels {
    pub of: Whom,
    pub gauge: usize,
    /// In blocks.
    pub within: f32,
    /// In thousandths.
    pub each_s: i32,
    pub at_once: i32,
    pub when: Option<Test>,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Test {
    /// In thousandths.
    Gauge {
        number: usize,
        at_least: Option<i32>,
        under: Option<i32>,
    },
    /// In the units of [`HOUR`].
    Hours {
        from: u32,
        to: u32,
    },
    Knows {
        who: Whom,
        within: Option<f32>,
        /// The least and the most light where that one is.
        lit: Option<(u8, u8)>,
    },
    On(BTreeSet<BlockType>),
    InFluid,
    HoldsOn,
    /// So many in its group at least, itself counted.
    GroupOf(usize),
    Lit {
        least: u8,
        most: u8,
    },
    /// In ticks.
    HarmedWithin(u64),
    /// In blocks.
    HomeWithin(f32),
    UnderSky,
    Weather(BTreeSet<Box<str>>),
    All(Vec<Test>),
    Any(Vec<Test>),
    Not(Box<Test>),
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Worth {
    /// 0 at `zero`, 1 at `one`, in thousandths.
    Share {
        gauge: usize,
        zero: i32,
        one: i32,
    },
    Near {
        who: Whom,
        blocks: f32,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Step {
    Wander {
        within: f32,
        pace: Pace,
    },
    Stand {
        s: Between,
    },
    LookAround {
        s: Between,
    },
    Act {
        name: ActName,
        s: Between,
        rests: Rests,
    },
    LookAt {
        who: Whom,
        s: Between,
    },
    Flee {
        from: Whom,
        to: f32,
        pace: Pace,
    },
    Approach {
        who: Whom,
        stops: f32,
        pace: Pace,
    },
    GoTo {
        blocks: BTreeSet<BlockType>,
        within: f32,
        /// On the ground beside one, not onto it.
        beside: bool,
        /// It holds on to one there, this far above the ground, in blocks.
        clings: Option<(Clings, Between)>,
        pace: Pace,
    },
    Adds {
        gauge: usize,
        amount: i32,
    },
    Follow {
        who: Whom,
        least: f32,
        most: f32,
        s: Between,
        pace: Pace,
    },
    ToCover {
        within: f32,
        pace: Pace,
    },
    Circle {
        radius: f32,
        high: Between,
        s: Between,
        pace: Pace,
    },
    /// One of its calls.
    Call(usize),
    GoHome {
        pace: Pace,
    },
    GoToPlace {
        pace: Pace,
    },
    Attack {
        who: Whom,
        /// Among its strikes.
        by: usize,
        s: Between,
        blows: Option<u8>,
        pace: Pace,
    },
    /// From this table.
    Gives(Box<str>),
    Breed,
    /// Does this to a block of these that stands against it, to so many at most.
    Works {
        blocks: BTreeSet<BlockType>,
        most: usize,
        does: WorksOn,
    },
    /// Has others come around it.
    Brings(Brings),
    /// To the nearest that lies of these, beside it: `eat_item` is this, then the next.
    ToItem {
        items: BTreeSet<ItemTypeId>,
        within: f32,
        pace: Pace,
    },
    /// One of these that lies beside it.
    EatItem {
        items: BTreeSet<ItemTypeId>,
    },
}

/// How one is that stays where it is and plays something.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Rests {
    #[default]
    Awake,
    /// It sees nothing, and hears as `asleep` of its `senses` says.
    Asleep,
    /// The same, and nobody finds it.
    Hidden,
}

impl Step {
    /// What the reasons call it.
    pub fn name(&self) -> &str {
        match self {
            Self::Wander { .. } => "wander",
            Self::Stand { .. } => "stand",
            Self::LookAround { .. } => "look_around",
            Self::Act { name, .. } => name.as_str(),
            Self::LookAt { .. } => "look_at",
            Self::Flee { .. } => "flee",
            Self::Approach { .. } => "approach",
            Self::GoTo { .. } => "go_to",
            Self::Adds { .. } => "adds",
            Self::Follow { .. } => "follow",
            Self::ToCover { .. } => "to_cover",
            Self::Circle { .. } => "circle",
            Self::Call(_) => "call",
            Self::GoHome { .. } => "go_home",
            Self::GoToPlace { .. } => "go_to_place",
            Self::Attack { .. } => "attack",
            Self::Gives(_) => "gives",
            Self::Breed => "breed",
            Self::Works {
                does: WorksOn::Breaks,
                ..
            } => "breaks",
            Self::Works {
                does: WorksOn::Opens,
                ..
            } => "opens",
            Self::Brings(_) => "brings",
            Self::ToItem { .. } | Self::EatItem { .. } => "eat_item",
        }
    }

    /// How it takes its body somewhere; `None` when it does not.
    pub fn pace(&self) -> Option<Pace> {
        match self {
            Self::Wander { pace, .. }
            | Self::Flee { pace, .. }
            | Self::Approach { pace, .. }
            | Self::GoTo { pace, .. }
            | Self::Follow { pace, .. }
            | Self::ToCover { pace, .. }
            | Self::Circle { pace, .. }
            | Self::GoHome { pace }
            | Self::GoToPlace { pace }
            | Self::ToItem { pace, .. }
            | Self::Attack { pace, .. } => Some(*pace),
            Self::Stand { .. }
            | Self::LookAround { .. }
            | Self::Act { .. }
            | Self::LookAt { .. }
            | Self::Adds { .. }
            | Self::Gives(_)
            | Self::Breed
            | Self::Works { .. }
            | Self::Brings(_)
            | Self::EatItem { .. }
            | Self::Call(_) => None,
        }
    }

    /// Whether it takes its body somewhere.
    pub fn goes(&self) -> bool {
        self.pace().is_some()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Deed {
    pub name: Box<str>,
    /// One at least.
    pub steps: Vec<Step>,
    pub rank: i8,
    pub weight: f32,
    pub by: Vec<Worth>,
    pub when: Option<Test>,
    pub lasts: Option<Test>,
    pub again_s: Option<Between>,
    /// Only one of its `takes`, or a script, begins it.
    pub asked: bool,
    /// Scripts hear when it begins and how it ends.
    pub told: bool,
}

/// Whom a kind's file speaks of: the others are not looked for.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Matters {
    pub players: bool,
    pub kinds: BTreeSet<KindId>,
    /// Those of its own that are looked for apart, once something it does asks where they are: its young, and the one it may
    /// have some with.
    pub young: bool,
    pub mate: bool,
}

/// What a kind of creature decides by.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Rules {
    pub gauges: game_sim::Gauges,
    /// The names of the gauges and their bounds, by number.
    pub measures: Vec<(Box<str>, GaugeBounds)>,
    pub senses: Option<CreatureSenses>,
    /// How far it may sense anything, in blocks: 0 without senses.
    pub reach: f32,
    /// The ticks it remembers one that it senses no more, and those the one that struck it, or that a call was about,
    /// counts as a cause.
    pub remembers: u64,
    pub blames: u64,
    pub feels: Vec<Feels>,
    pub group: Option<Group>,
    pub calls: Vec<Call>,
    pub voice: Vec<Voice>,
    pub heeds: Vec<Heeds>,
    pub does: Vec<Deed>,
    /// The first that fits is done.
    pub takes: Vec<Takes>,
    /// What may be seen of it besides what it does: the first that holds is.
    pub shows: Vec<(ActName, Test)>,
    /// The statuses it has for as long as each holds.
    pub statuses: Vec<(Box<str>, Test)>,
    pub matters: Matters,
    /// Shared with the searches of its ways.
    pub ground: Arc<Ground>,
    /// Whether what it does may be cut short by something else than its senses: it asks itself now and then.
    pub asks: bool,
    /// Whether anything it does asks how much light there is where it is: that takes work.
    pub lit: bool,
    /// The same where those are that it senses.
    pub lit_others: bool,
    /// The table it gives from as it dies.
    pub gives: Option<Box<str>>,
    /// How much of a push it does not feel, in percent.
    pub resists_push: u8,
    /// The part of each harm it does not take, in hundredths, by the harm's name.
    pub resists: Vec<(Box<str>, u8)>,
    pub strikes: Vec<Strike>,
    pub struck: WhenStruck,
    pub home: Option<Home>,
    pub grows: Option<Grows>,
    pub breeds: Option<Breeds>,
    pub traits: Vec<Trait>,
}

/// How a kind has young.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Breeds {
    pub with: BTreeSet<KindId>,
    pub when: Option<Test>,
    /// What a birth does to its gauges.
    pub gauges: Vec<(usize, i32)>,
    pub young: KindId,
    pub count: (u8, u8),
    /// None is born among so many...
    pub most: usize,
    /// ...within so many blocks.
    pub within: f32,
}

/// What differs from one of a kind to another.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Trait {
    pub name: Box<str>,
    /// What it multiplies by, in thousandths.
    pub from: i32,
    pub to: i32,
    /// How far from the middle of its parents one that is born may be, on either side.
    pub strays: i32,
    pub moves: Moves,
}

impl Trait {
    /// The one that `number` draws.
    pub fn drawn(&self, number: u64) -> i32 {
        let wide = u64::from(self.to.abs_diff(self.from)) + 1;
        let over = u32::try_from(number % wide).unwrap_or(0);
        self.from.saturating_add_unsigned(over)
    }
}

/// What a trait multiplies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Moves {
    /// What others do to this gauge.
    Feels(usize),
    /// How fast this gauge goes by itself.
    Needs(usize),
    Gives,
    Nothing,
}

/// Where a kind makes its home.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Home {
    /// The blocks it makes it on; `None`: any.
    pub on: Option<BTreeSet<BlockType>>,
}

/// What one becomes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Grows {
    pub into: KindId,
    /// The least and the most, in seconds.
    pub after_s: (f32, f32),
}

/// How much of each harm `creature` does not take: one that is a kind of another, as much as of that one at least, as with
/// what a status resists.
fn resists(creature: &Creature, perils: &Perils) -> Vec<(Box<str>, u8)> {
    let own = creature.resists.iter();
    let mut all: BTreeMap<&str, u8> = own.map(|(harm, part)| (harm.as_str(), *part)).collect();
    for (harm, of) in &perils.kinds_of {
        let most = of.iter().filter_map(|of| creature.resists.get(of)).max();
        if let Some(&most) = most {
            let own = all.entry(harm).or_insert(most);
            *own = most.max(*own);
        }
    }
    all.into_iter()
        .map(|(harm, part)| (harm.into(), part))
        .collect()
}

impl Rules {
    /// Those of `creature`, among the `kinds` of the world, its `items` and its `blocks`, of which `perils` says those that
    /// are no place for it; `loudest`: how far the loudest noise there is heard ([`super::senses::HowLoud`]).
    pub fn new(
        creature: &Creature,
        kinds: &BTreeMap<&str, KindId>,
        (blocks, items): (Option<&BlockRegistry>, Option<&ItemRegistry>),
        (perils, loudest): (&Perils, f32),
    ) -> Self {
        let measures: Vec<(Box<str>, GaugeBounds)> = (creature.gauges.iter())
            .map(|(name, rules)| (name.into(), rules.bounds()))
            .collect();
        let maker = Maker {
            measures: &measures,
            kinds,
            blocks,
            items,
            calls: &(creature.calls.keys())
                .map(String::as_str)
                .collect::<Vec<_>>(),
            strikes: &(creature.strikes.keys())
                .map(String::as_str)
                .collect::<Vec<_>>(),
        };
        let resists = resists(creature, perils);
        let feels: Vec<Feels> = (creature.feels.iter())
            .filter_map(|feeling| maker.feels(feeling))
            .collect();
        let does: Vec<Deed> = (creature.does.iter())
            .filter_map(|deed| maker.deed(deed))
            .collect();
        let takes: Vec<Takes> = (creature.takes.iter())
            .filter_map(|rule| maker.takes(rule, &does))
            .collect();
        let shows: Vec<(ActName, Test)> = (creature.shows.iter())
            .filter_map(|shows| Some((ActName::new(&shows.name)?, maker.test(&shows.when)?)))
            .collect();
        // All of them, or the numbers of its steps and voices would name others.
        let calls: Vec<Call> = (creature.calls.iter())
            .map(|(name, call)| maker.call(name, call))
            .collect::<Option<_>>()
            .unwrap_or_default();
        // The same.
        let strikes: Vec<Strike> = (creature.strikes.iter())
            .map(|(name, strike)| maker.strike(name, strike))
            .collect::<Option<_>>()
            .unwrap_or_default();
        let struck = creature.struck.as_ref().map(|struck| WhenStruck {
            trust: struck.trust,
            gauges: (struck.gauges.iter())
                .filter_map(|moved| maker.moved(moved))
                .collect(),
            back: struck.back.as_ref().map(|back| StruckBack {
                harm: back.harm.as_str().into(),
                amount: back.amount,
                within: back.within,
            }),
        });
        let statuses: Vec<(Box<str>, Test)> = (creature.statuses.iter())
            .filter_map(|has| Some((has.status.as_str().into(), maker.test(&has.when)?)))
            .collect();
        let home = creature.home.as_ref().map(|home| Home {
            on: (!home.on.is_empty()).then(|| maker.blocks(&home.on)),
        });
        let voice: Vec<Voice> = (creature.voice.iter())
            .filter_map(|voice| maker.voice(voice))
            .collect();
        let heeds: Vec<Heeds> = (creature.heeds.iter())
            .filter_map(|heeds| maker.heeds(heeds))
            .collect();
        let breeds = (creature.breeds.as_ref()).and_then(|breeds| maker.breeds(breeds));
        let traits: Vec<Trait> = (creature.traits.iter())
            .filter_map(|(name, one)| maker.one_trait(name, one))
            .collect();
        let asks = !voice.is_empty()
            || !shows.is_empty()
            || !statuses.is_empty()
            || breeds.is_some()
            || does.iter().any(|deed| {
                deed.when.is_some()
                    || deed.lasts.is_some()
                    || Some(deed.rank) != does.first().map(|first| first.rank)
            });
        // Without any, what it knows was told to it: as long as by default.
        let senses = creature.senses.unwrap_or_default();
        let mut rules = Self {
            gauges: game_sim::Gauges::new(&creature.gauges),
            reach: (creature.senses.as_ref()).map_or(0.0, |senses| reach(senses, loudest)),
            remembers: ticks(senses.remembers_s).max(1),
            blames: ticks(senses.blames_s).max(1),
            senses: creature.senses,
            ground: Arc::new(maker.ground(creature, perils, &resists)),
            group: creature.group.as_ref().map(|group| Group {
                within: group.within,
                most: group.most.max(2).into(),
                kinds: maker.kinds(&group.of),
            }),
            measures,
            feels,
            calls,
            voice,
            heeds,
            does,
            takes,
            shows,
            statuses,
            asks,
            gives: creature.gives.as_deref().map(Into::into),
            resists_push: creature.resists_push,
            resists,
            strikes,
            struck: struck.unwrap_or_default(),
            home,
            grows: (creature.grows.as_ref()).and_then(|grows| {
                Some(Grows {
                    into: *kinds.get(&*grows.into)?,
                    after_s: (grows.after_s.least, grows.after_s.most),
                })
            }),
            traits,
            breeds,
            ..Self::default()
        };
        // Bound first: what goes through its tests borrows it to the end of the statement.
        let own = |test: &Test| matches!(test, Test::Lit { .. });
        let others = |test: &Test| matches!(test, Test::Knows { lit: Some(_), .. });
        let lit = [
            rules.tests().any(|test| test.has(&own)),
            rules.tests().any(|test| test.has(&others)),
        ];
        [rules.lit, rules.lit_others] = lit;
        rules.matters = matters(&rules);
        rules
    }

    /// The part of the harm `harm` that it does not take, in hundredths.
    pub fn resists(&self, harm: &str) -> u8 {
        let mut all = self.resists.iter();
        all.find(|(name, _)| **name == *harm)
            .map_or(0, |(_, percent)| *percent)
    }

    /// Every test of its own, those inside others left there.
    fn tests(&self) -> impl Iterator<Item = &Test> {
        let deeds = (self.does.iter()).flat_map(|deed| deed.when.iter().chain(&deed.lasts));
        (self.feels.iter().flat_map(|feels| &feels.when))
            .chain(self.voice.iter().flat_map(|voice| &voice.when))
            .chain(self.heeds.iter().flat_map(|heeds| &heeds.when))
            .chain(self.takes.iter().flat_map(|takes| &takes.when))
            .chain(self.shows.iter().map(|(_, when)| when))
            .chain(self.statuses.iter().map(|(_, when)| when))
            .chain(self.breeds.iter().flat_map(|breeds| &breeds.when))
            .chain(deeds)
    }
}

impl Test {
    /// Whether `is` holds of it, or of one inside it.
    fn has(&self, is: &impl Fn(&Self) -> bool) -> bool {
        is(self)
            || match self {
                Self::All(tests) | Self::Any(tests) => tests.iter().any(|test| test.has(is)),
                Self::Not(test) => test.has(is),
                Self::Lit { .. }
                | Self::Gauge { .. }
                | Self::Hours { .. }
                | Self::Knows { .. }
                | Self::On(_)
                | Self::InFluid
                | Self::HoldsOn
                | Self::GroupOf(_)
                | Self::HarmedWithin(_)
                | Self::HomeWithin(_)
                | Self::UnderSky
                | Self::Weather(_) => false,
            }
    }
}

/// `s` seconds.
fn ticks(s: f32) -> u64 {
    // `as` saturates, and makes 0 of what is no number.
    (s * TICK_HZ as f32).round() as u64
}

struct Maker<'a> {
    measures: &'a [(Box<str>, GaugeBounds)],
    kinds: &'a BTreeMap<&'a str, KindId>,
    blocks: Option<&'a BlockRegistry>,
    items: Option<&'a ItemRegistry>,
    /// The names of its calls, in the order of their numbers.
    calls: &'a [&'a str],
    /// The same of its strikes.
    strikes: &'a [&'a str],
}

impl Maker<'_> {
    fn gauge(&self, name: &str) -> Option<usize> {
        self.measures.iter().position(|(gauge, _)| &**gauge == name)
    }

    fn whom(&self, who: &files::Who) -> Option<Whom> {
        Some(match who {
            files::Who::Player => Whom::Player,
            files::Who::OneOf(names) => Whom::Kinds(self.kinds(names)),
            files::Who::Cause(gauge) => Whom::Cause(self.gauge(gauge)?),
            files::Who::Leader => Whom::Leader,
            files::Who::Group => Whom::Group,
            files::Who::Parent => Whom::Parent,
            files::Who::Young => Whom::Young,
            files::Who::Mate => Whom::Mate,
            files::Who::Trusted(trust) => Whom::Trusted(*trust),
            files::Who::Stranger(trust) => Whom::Stranger(*trust),
            files::Who::Holding(names) => Whom::Holding(self.items(names)),
            files::Who::Striker => Whom::Striker,
        })
    }

    fn kinds(&self, names: &[String]) -> BTreeSet<KindId> {
        let named = names.iter().filter_map(|name| self.kinds.get(&**name));
        named.copied().collect()
    }

    fn items(&self, names: &[String]) -> BTreeSet<ItemTypeId> {
        let named = |name: &String| self.items?.id_of(name);
        names.iter().filter_map(named).collect()
    }

    /// `does`: its deeds, made ready.
    fn takes(&self, rule: &files::Takes, does: &[Deed]) -> Option<Takes> {
        let deed = |name: &String| does.iter().position(|deed| *deed.name == **name);
        Some(Takes {
            name: rule.name.as_str().into(),
            of: (!rule.of.is_empty()).then(|| self.items(&rule.of)),
            takes: rule.takes,
            when: self.maybe(rule.when.as_ref())?,
            trusts: rule.trusts,
            gauges: (rule.gauges.iter())
                .map(|moved| self.moved(moved))
                .collect::<Option<_>>()?,
            trust: rule.trust,
            does: rule.does.as_ref().and_then(deed),
            gives: rule.gives.as_deref().map(Into::into),
            leaves: (rule.leaves.as_ref()).and_then(|item| self.items?.id_of(item)),
            becomes: match &rule.becomes {
                None => None,
                Some(kind) => Some(*self.kinds.get(&**kind)?),
            },
            ages: ticks(rule.ages_s),
        })
    }

    fn breeds(&self, breeds: &files::Breeds) -> Option<Breeds> {
        Some(Breeds {
            with: self.kinds(&breeds.with),
            when: self.maybe(breeds.when.as_ref())?,
            gauges: (breeds.gauges.iter())
                .map(|moved| self.moved(moved))
                .collect::<Option<_>>()?,
            young: *self.kinds.get(breeds.young.as_deref()?)?,
            count: breeds.count,
            most: breeds.most.into(),
            within: breeds.within,
        })
    }

    fn one_trait(&self, name: &str, one: &files::CreatureTrait) -> Option<Trait> {
        Some(Trait {
            name: name.into(),
            from: one.from,
            to: one.to,
            strays: one.may_stray(),
            moves: match &one.moves {
                files::TraitMoves::Feels(gauge) => Moves::Feels(self.gauge(gauge)?),
                files::TraitMoves::Needs(gauge) => Moves::Needs(self.gauge(gauge)?),
                files::TraitMoves::Gives => Moves::Gives,
                files::TraitMoves::Nothing => Moves::Nothing,
            },
        })
    }

    fn moved(&self, TakesGauge { gauge, by }: &TakesGauge) -> Option<(usize, i32)> {
        Some((self.gauge(gauge)?, *by))
    }

    fn strike(&self, name: &str, strike: &CreatureStrike) -> Option<Strike> {
        Some(Strike {
            name: ActName::new(name)?,
            harm: strike.harm.as_str().into(),
            amount: strike.amount,
            throws: strike.throws.as_ref().map(|throws| Throws {
                projectile: throws.projectile.as_str().into(),
                speed: u32::try_from(throws.speed).unwrap_or(0),
                spread: u32::try_from(throws.spread).unwrap_or(0),
                shots: throws.shots,
                apart: throws.apart,
            }),
            reach: strike.reach,
            push: u16::try_from(strike.push).unwrap_or(0),
            lands: ticks(strike.lands_s),
            every: ticks(strike.every_s).max(1),
        })
    }

    fn call_of(&self, name: &str) -> Option<usize> {
        self.calls.iter().position(|call| *call == name)
    }

    fn call(&self, name: &str, call: &files::CreatureCall) -> Option<Call> {
        Some(Call {
            name: ActName::new(name)?,
            reaches: call.reaches,
            // About nobody, when it is about what is not there.
            about: call.about.as_ref().and_then(|who| self.whom(who)),
        })
    }

    fn voice(&self, voice: &files::Voice) -> Option<Voice> {
        Some(Voice {
            call: self.call_of(&voice.call)?,
            when: self.maybe(voice.when.as_ref())?,
            every: voice.every_s,
        })
    }

    fn heeds(&self, heeds: &files::Heeds) -> Option<Heeds> {
        let files::Who::OneOf(of) = &heeds.of else {
            // Its group is named by its kinds once its file is read.
            return None;
        };
        Some(Heeds {
            call: ActName::new(&heeds.call)?,
            of: self.kinds(of),
            gauge: self.gauge(&heeds.gauge)?,
            adds: heeds.adds,
            when: self.maybe(heeds.when.as_ref())?,
        })
    }

    fn blocks(&self, names: &[String]) -> BTreeSet<BlockType> {
        let named = |name: &String| self.blocks?.type_of(name);
        names.iter().filter_map(named).collect()
    }

    fn ground(&self, creature: &Creature, perils: &Perils, resists: &[(Box<str>, u8)]) -> Ground {
        let ways = &creature.ways;
        // What all of it does nothing to is no peril.
        let takes = |harm: &String| {
            let mut all = resists.iter();
            !all.any(|(name, part)| **name == **harm && *part == 100)
        };
        let hurts = perils.hurts.iter();
        Ground {
            hurts: hurts
                .filter(|(_, by)| by.is_empty() || by.iter().any(takes))
                .map(|(id, _)| *id)
                .collect(),
            airless: perils.airless.clone(),
            never: self.blocks(&ways.never),
            avoids: self.blocks(&ways.avoids),
            likes: self.blocks(&ways.likes),
            fluids: ways.fluids,
            // `as` saturates.
            drops: (ways.drops).map(|blocks| (blocks * SUB_BLOCK_UNITS as f32) as i32),
            flies: ways.flies,
            deep: ways.deep,
            straight: ways.straight,
        }
    }

    fn feels(&self, feeling: &Feeling) -> Option<Feels> {
        Some(Feels {
            of: self.whom(&feeling.of)?,
            gauge: self.gauge(&feeling.gauge)?,
            within: feeling.within,
            each_s: feeling.each_s,
            at_once: feeling.at_once,
            when: self.maybe(feeling.when.as_ref())?,
        })
    }

    /// `None` when it asks about what is not there; none at all is no such case.
    fn maybe(&self, test: Option<&CreatureTest>) -> Option<Option<Test>> {
        match test {
            None => Some(None),
            Some(test) => self.test(test).map(Some),
        }
    }

    fn test(&self, test: &CreatureTest) -> Option<Test> {
        let all = |tests: &[CreatureTest]| -> Option<Vec<Test>> {
            tests.iter().map(|test| self.test(test)).collect()
        };
        Some(match test {
            CreatureTest::Gauge {
                name,
                at_least,
                under,
            } => Test::Gauge {
                number: self.gauge(name)?,
                at_least: *at_least,
                under: *under,
            },
            CreatureTest::Hours { from, to } => Test::Hours {
                from: hours(*from),
                to: hours(*to),
            },
            CreatureTest::Knows { who, within, lit } => Test::Knows {
                who: self.whom(who)?,
                within: *within,
                lit: *lit,
            },
            CreatureTest::On(names) => Test::On(self.blocks(names)),
            CreatureTest::InFluid => Test::InFluid,
            CreatureTest::HoldsOn => Test::HoldsOn,
            CreatureTest::GroupOf(count) => Test::GroupOf((*count).into()),
            CreatureTest::Lit { least, most } => Test::Lit {
                least: *least,
                most: *most,
            },
            // `as` saturates.
            CreatureTest::HarmedWithin(s) => {
                Test::HarmedWithin((s * TICK_HZ as f32).round() as u64)
            }
            CreatureTest::HomeWithin(blocks) => Test::HomeWithin(*blocks),
            CreatureTest::UnderSky => Test::UnderSky,
            CreatureTest::Weather(names) => {
                Test::Weather(names.iter().map(|name| name.as_str().into()).collect())
            }
            CreatureTest::All(tests) => Test::All(all(tests)?),
            CreatureTest::Any(tests) => Test::Any(all(tests)?),
            CreatureTest::Not(test) => Test::Not(Box::new(self.test(test)?)),
        })
    }

    fn worth(&self, worth: &files::Worth) -> Option<Worth> {
        let share = |gauge: &str, ends: fn(GaugeBounds) -> (i32, i32)| {
            let gauge = self.gauge(gauge)?;
            let (zero, one) = ends(self.measures.get(gauge)?.1);
            Some(Worth::Share { gauge, zero, one })
        };
        match worth {
            files::Worth::Low(gauge) => share(gauge, |bounds| (bounds.max, bounds.min)),
            files::Worth::High(gauge) => share(gauge, |bounds| (bounds.min, bounds.max)),
            files::Worth::Between { gauge, zero, one } => Some(Worth::Share {
                gauge: self.gauge(gauge)?,
                zero: *zero,
                one: *one,
            }),
            files::Worth::Near { who, blocks } => Some(Worth::Near {
                who: self.whom(who)?,
                blocks: *blocks,
            }),
        }
    }

    fn deed(&self, deed: &files::Deed) -> Option<Deed> {
        Some(Deed {
            name: deed.name.as_str().into(),
            steps: self.steps(deed)?,
            rank: deed.rank,
            weight: deed.weight,
            by: (deed.by.iter())
                .map(|worth| self.worth(worth))
                .collect::<Option<_>>()?,
            when: self.maybe(deed.when.as_ref())?,
            lasts: self.maybe(deed.lasts.as_ref())?,
            again_s: deed.again_s,
            asked: deed.asked,
            told: deed.told,
        })
    }

    fn steps(&self, deed: &files::Deed) -> Option<Vec<Step>> {
        let mut steps = Vec::new();
        for step in deed.steps() {
            if let files::Step::EatItem {
                items,
                within,
                pace,
            } = step
            {
                steps.push(Step::ToItem {
                    items: self.items(items),
                    within: *within,
                    pace: *pace,
                });
            }
            steps.push(self.step(step)?);
        }
        Some(steps)
    }

    fn step(&self, step: &files::Step) -> Option<Step> {
        Some(match step {
            files::Step::Wander { within, pace } => Step::Wander {
                within: *within,
                pace: *pace,
            },
            files::Step::Stand { s } => Step::Stand { s: *s },
            files::Step::LookAround { s } => Step::LookAround { s: *s },
            files::Step::Act { name, s } => Step::Act {
                name: ActName::new(name)?,
                s: *s,
                rests: Rests::Awake,
            },
            files::Step::Sleep { s } => Step::Act {
                name: ActName::new(SLEEPS)?,
                s: *s,
                rests: Rests::Asleep,
            },
            files::Step::Hide { s } => Step::Act {
                name: ActName::new(HIDES)?,
                s: *s,
                rests: Rests::Hidden,
            },
            files::Step::GoHome { pace } => Step::GoHome { pace: *pace },
            files::Step::GoToPlace { pace } => Step::GoToPlace { pace: *pace },
            files::Step::Attack {
                who,
                by,
                s,
                blows,
                pace,
            } => Step::Attack {
                who: self.whom(who)?,
                by: self.strikes.iter().position(|strike| strike == by)?,
                s: *s,
                blows: *blows,
                pace: *pace,
            },
            files::Step::LookAt { who, s } => Step::LookAt {
                who: self.whom(who)?,
                s: *s,
            },
            files::Step::Flee { from, to, pace } => Step::Flee {
                from: self.whom(from)?,
                to: *to,
                pace: *pace,
            },
            files::Step::Approach { who, stops, pace } => Step::Approach {
                who: self.whom(who)?,
                stops: *stops,
                pace: *pace,
            },
            files::Step::GoTo {
                blocks,
                within,
                beside,
                clings,
                up,
                pace,
            } => Step::GoTo {
                blocks: self.blocks(blocks),
                within: *within,
                beside: *beside,
                clings: clings.map(|clings| (clings, up.unwrap_or(CLINGS_UP))),
                pace: *pace,
            },
            files::Step::Adds { gauge, amount } => Step::Adds {
                gauge: self.gauge(gauge)?,
                amount: *amount,
            },
            files::Step::Follow {
                who,
                least,
                most,
                s,
                pace,
            } => Step::Follow {
                who: self.whom(who)?,
                least: *least,
                most: *most,
                s: *s,
                pace: *pace,
            },
            files::Step::ToCover { within, pace } => Step::ToCover {
                within: *within,
                pace: *pace,
            },
            files::Step::Circle {
                radius,
                high,
                s,
                pace,
            } => Step::Circle {
                radius: *radius,
                high: *high,
                s: *s,
                pace: *pace,
            },
            files::Step::Call(call) => Step::Call(self.call_of(call)?),
            files::Step::Gives(table) => Step::Gives(table.as_str().into()),
            files::Step::Breed => Step::Breed,
            files::Step::Breaks { blocks, most } => Step::Works {
                blocks: self.blocks(blocks),
                most: (*most).into(),
                does: WorksOn::Breaks,
            },
            files::Step::Opens { blocks } => Step::Works {
                blocks: self.blocks(blocks),
                most: 1,
                does: WorksOn::Opens,
            },
            files::Step::Brings {
                creature,
                count,
                most,
                away,
                leaves,
            } => Step::Brings(Brings {
                kind: *self.kinds.get(&**creature)?,
                count: *count,
                most: (*most).into(),
                away: *away,
                passing: Passing::new(leaves.beyond, ticks(leaves.after_s)),
            }),
            files::Step::EatItem { items, .. } => Step::EatItem {
                items: self.items(items),
            },
        })
    }
}

/// An hour of a file, from 0 to 24.
pub(super) fn hours(hour: f32) -> u32 {
    // `as` saturates, and makes 0 of what is no number.
    (hour * HOUR as f32).round() as u32
}

/// Whom `rules` speak of.
fn matters(rules: &Rules) -> Matters {
    fn test(matters: &mut Matters, of: &Test) {
        match of {
            Test::Knows { who, .. } => whom(matters, who),
            Test::All(tests) | Test::Any(tests) => {
                tests.iter().for_each(|of| test(matters, of));
            }
            Test::Not(of) => test(matters, of),
            Test::Gauge { .. }
            | Test::Hours { .. }
            | Test::On(_)
            | Test::InFluid
            | Test::HoldsOn
            | Test::GroupOf(_)
            | Test::Lit { .. }
            | Test::HarmedWithin(_)
            | Test::HomeWithin(_)
            | Test::UnderSky
            | Test::Weather(_) => {}
        }
    }
    fn whom(matters: &mut Matters, who: &Whom) {
        match who {
            Whom::Young => matters.young = true,
            Whom::Mate => matters.mate = true,
            Whom::Player | Whom::Trusted(_) | Whom::Stranger(_) | Whom::Holding(_) => {
                matters.players = true;
            }
            Whom::Kinds(kinds) => matters.kinds.extend(kinds),
            // To know where that one goes from then on. A creature that struck it is known by the blow.
            Whom::Striker => matters.players = true,
            // Among those it feels something for, and those looked for apart.
            Whom::Cause(_) | Whom::Leader | Whom::Group | Whom::Parent => {}
        }
    }
    let mut matters = Matters {
        // Whoever a call is about, or strikes it, may be a player: it is to know where that one goes from then on.
        players: (rules.heeds.iter()).any(|heeds| heeds.adds > 0)
            || (rules.struck.gauges.iter()).any(|(_, by)| *by > 0),
        ..Matters::default()
    };
    rules.tests().for_each(|of| test(&mut matters, of));
    (rules.feels.iter()).for_each(|feels| whom(&mut matters, &feels.of));
    let about = rules.calls.iter().flat_map(|call| &call.about);
    about.for_each(|who| whom(&mut matters, who));
    for deed in &rules.does {
        for worth in &deed.by {
            if let Worth::Near { who, .. } = worth {
                whom(&mut matters, who);
            }
        }
        for step in &deed.steps {
            match step {
                Step::LookAt { who, .. }
                | Step::Approach { who, .. }
                | Step::Attack { who, .. }
                | Step::Follow { who, .. } => whom(&mut matters, who),
                Step::Flee { from, .. } => whom(&mut matters, from),
                Step::Breed => matters.mate = true,
                Step::Wander { .. }
                | Step::Stand { .. }
                | Step::LookAround { .. }
                | Step::Act { .. }
                | Step::GoTo { .. }
                | Step::Works { .. }
                | Step::Brings(_)
                | Step::Circle { .. }
                | Step::Adds { .. }
                | Step::Gives(_)
                | Step::ToCover { .. }
                | Step::GoHome { .. }
                | Step::GoToPlace { .. }
                | Step::ToItem { .. }
                | Step::EatItem { .. }
                | Step::Call(_) => {}
            }
        }
    }
    matters
}
