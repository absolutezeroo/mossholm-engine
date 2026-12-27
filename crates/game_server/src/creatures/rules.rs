//! What a creature's file says ([`game_content::creatures`]), made ready for its mind: each name is a number of
//! this world's, so that nothing is looked up as it thinks. The content was checked: what names nothing here
//! is left out, and a deed that needs it with it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_content::creatures::{
    self as files, Between, Creature, CreatureSenses, CreatureTest, CreatureWays, Feeling, Pace,
};
use game_content::gauges::GaugeBounds;
use game_protocol::ActName;
use game_sim::HOUR;
use game_voxel::{BlockId, BlockRegistry, SUB_BLOCK_UNITS, registry::BlockType};

use super::KindId;
use super::way::Ground;

/// What one that sleeps plays.
const SLEEPS: &str = "sleep";

/// Those a file speaks of.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Whom {
    Player,
    Kinds(BTreeSet<KindId>),
    /// The one that moves this gauge the most.
    Cause(usize),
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
    },
    On(BTreeSet<BlockType>),
    InFluid,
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
    /// `asleep`: it sees nothing meanwhile.
    Act {
        name: ActName,
        s: Between,
        asleep: bool,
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
        pace: Pace,
    },
    Adds {
        gauge: usize,
        amount: i32,
    },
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
        }
    }

    /// Whether it takes its body somewhere.
    pub fn goes(&self) -> bool {
        matches!(
            self,
            Self::Wander { .. } | Self::Flee { .. } | Self::Approach { .. } | Self::GoTo { .. }
        )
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
}

/// Whom a kind's file speaks of: the others are not looked for.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Matters {
    pub players: bool,
    pub kinds: BTreeSet<KindId>,
}

/// What a kind of creature decides by.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Rules {
    pub gauges: game_sim::Gauges,
    /// The names of the gauges and their bounds, by number.
    pub measures: Vec<(Box<str>, GaugeBounds)>,
    pub senses: Option<CreatureSenses>,
    pub feels: Vec<Feels>,
    pub does: Vec<Deed>,
    pub matters: Matters,
    /// Shared with the searches of its ways.
    pub ground: Arc<Ground>,
    /// Whether what it does may be cut short by something else than its senses: it asks itself now and then.
    pub asks: bool,
}

impl Rules {
    /// Those of `creature`, among the `kinds` of the world and its `blocks`, of which `hurts` says those that harm
    /// who touches them.
    pub fn new(
        creature: &Creature,
        kinds: &BTreeMap<&str, KindId>,
        blocks: Option<&BlockRegistry>,
        hurts: &BTreeSet<BlockId>,
    ) -> Self {
        let measures: Vec<(Box<str>, GaugeBounds)> = (creature.gauges.iter())
            .map(|(name, rules)| (name.into(), rules.bounds()))
            .collect();
        let maker = Maker {
            measures: &measures,
            kinds,
            blocks,
        };
        let feels: Vec<Feels> = (creature.feels.iter())
            .filter_map(|feeling| maker.feels(feeling))
            .collect();
        let does: Vec<Deed> = (creature.does.iter())
            .filter_map(|deed| maker.deed(deed))
            .collect();
        let asks = does.iter().any(|deed| {
            deed.when.is_some()
                || deed.lasts.is_some()
                || Some(deed.rank) != does.first().map(|first| first.rank)
        });
        Self {
            gauges: game_sim::Gauges::new(&creature.gauges),
            senses: creature.senses,
            matters: matters(&feels, &does),
            ground: Arc::new(maker.ground(&creature.ways, hurts)),
            measures,
            feels,
            does,
            asks,
        }
    }
}

struct Maker<'a> {
    measures: &'a [(Box<str>, GaugeBounds)],
    kinds: &'a BTreeMap<&'a str, KindId>,
    blocks: Option<&'a BlockRegistry>,
}

impl Maker<'_> {
    fn gauge(&self, name: &str) -> Option<usize> {
        self.measures.iter().position(|(gauge, _)| &**gauge == name)
    }

    fn whom(&self, who: &files::Who) -> Option<Whom> {
        Some(match who {
            files::Who::Player => Whom::Player,
            files::Who::OneOf(names) => {
                let kinds = names
                    .iter()
                    .filter_map(|name| self.kinds.get(name.as_str()));
                Whom::Kinds(kinds.copied().collect())
            }
            files::Who::Cause(gauge) => Whom::Cause(self.gauge(gauge)?),
        })
    }

    fn blocks(&self, names: &[String]) -> BTreeSet<BlockType> {
        let named = |name: &String| self.blocks?.type_of(name);
        names.iter().filter_map(named).collect()
    }

    fn ground(&self, ways: &CreatureWays, hurts: &BTreeSet<BlockId>) -> Ground {
        Ground {
            hurts: hurts.clone(),
            never: self.blocks(&ways.never),
            avoids: self.blocks(&ways.avoids),
            likes: self.blocks(&ways.likes),
            fluids: ways.fluids,
            // `as` saturates.
            drops: (ways.drops).map(|blocks| (blocks * SUB_BLOCK_UNITS as f32) as i32),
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
            CreatureTest::Knows { who, within } => Test::Knows {
                who: self.whom(who)?,
                within: *within,
            },
            CreatureTest::On(names) => Test::On(self.blocks(names)),
            CreatureTest::InFluid => Test::InFluid,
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
            steps: deed
                .steps()
                .map(|step| self.step(step))
                .collect::<Option<_>>()?,
            rank: deed.rank,
            weight: deed.weight,
            by: (deed.by.iter())
                .map(|worth| self.worth(worth))
                .collect::<Option<_>>()?,
            when: self.maybe(deed.when.as_ref())?,
            lasts: self.maybe(deed.lasts.as_ref())?,
            again_s: deed.again_s,
        })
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
                asleep: false,
            },
            files::Step::Sleep { s } => Step::Act {
                name: ActName::new(SLEEPS)?,
                s: *s,
                asleep: true,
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
                pace,
            } => Step::GoTo {
                blocks: self.blocks(blocks),
                within: *within,
                pace: *pace,
            },
            files::Step::Adds { gauge, amount } => Step::Adds {
                gauge: self.gauge(gauge)?,
                amount: *amount,
            },
        })
    }
}

/// An hour of a file, from 0 to 24.
pub(super) fn hours(hour: f32) -> u32 {
    // `as` saturates, and makes 0 of what is no number.
    (hour * HOUR as f32).round() as u32
}

fn matters(feels: &[Feels], does: &[Deed]) -> Matters {
    fn test(matters: &mut Matters, of: &Test) {
        match of {
            Test::Knows { who, .. } => whom(matters, who),
            Test::All(tests) | Test::Any(tests) => {
                tests.iter().for_each(|of| test(matters, of));
            }
            Test::Not(of) => test(matters, of),
            Test::Gauge { .. } | Test::Hours { .. } | Test::On(_) | Test::InFluid => {}
        }
    }
    fn whom(matters: &mut Matters, who: &Whom) {
        match who {
            Whom::Player => matters.players = true,
            Whom::Kinds(kinds) => matters.kinds.extend(kinds),
            // Among those it feels something for.
            Whom::Cause(_) => {}
        }
    }
    let mut matters = Matters::default();
    for feels in feels {
        whom(&mut matters, &feels.of);
        feels.when.iter().for_each(|of| test(&mut matters, of));
    }
    for deed in does {
        (deed.when.iter().chain(&deed.lasts)).for_each(|of| test(&mut matters, of));
        for worth in &deed.by {
            if let Worth::Near { who, .. } = worth {
                whom(&mut matters, who);
            }
        }
        for step in &deed.steps {
            match step {
                Step::LookAt { who, .. } | Step::Approach { who, .. } => whom(&mut matters, who),
                Step::Flee { from, .. } => whom(&mut matters, from),
                Step::Wander { .. }
                | Step::Stand { .. }
                | Step::LookAround { .. }
                | Step::Act { .. }
                | Step::GoTo { .. }
                | Step::Adds { .. } => {}
            }
        }
    }
    matters
}
