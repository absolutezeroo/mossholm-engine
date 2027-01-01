//! Statuses that gauges give and that end themselves, for the content report: one that pushes its own gauge out of
//! what gives it goes on and off many times a second. Each is played for a minute, alone, by a player who does one
//! thing, from every value its rules compare a gauge to.
//!
//! The server works gauges out from tick to tick in `game_sim`, which this crate may not use: what is played here is
//! the same rules counted plainly, without what a pack cannot know of (other statuses, modes, paces). A test of
//! `game_server` plays the same files by both: a change of the rules there is made here too.

use std::collections::{BTreeMap, BTreeSet};

use crate::gauges::{AtMin, GaugeRules, GaugeStatus, GaugeTest, PackGauges};
use crate::harms::PackHarms;

use super::{Cannot, PackStatuses, StatusRules};

#[cfg(test)]
mod tests;

/// Ticks in a second, and so parts in a thousandth of a value: a rate in thousandths a second is parts a tick.
const TICKS: i64 = 30;
/// How long each is played, in seconds.
const PLAYED_S: i64 = 60;
/// Given more often than this meanwhile, it swings.
const MOST_GIVEN: u32 = 3;

/// What is left of a doing that a status keeps its player from.
static WALKING: GaugeTest = GaugeTest::Walking;
static IN_FLUID: GaugeTest = GaugeTest::InFluid;

/// A status that goes on and off.
struct Swing<'a> {
    /// How many times it was given.
    times: u32,
    /// The gauge looked at, and its value the first time it was given, then ended, in thousandths.
    gauge: &'a str,
    given_at: i32,
    ended_at: i32,
    /// What its player does.
    doing: Option<&'a GaugeTest>,
}

impl PackStatuses {
    /// One line for each status that one of `gauges` gives and that goes on and off by itself. `harms`: which is a kind of which.
    #[must_use]
    pub fn swing_notes(&self, gauges: &PackGauges, harms: &PackHarms) -> Vec<String> {
        let mut notes = Vec::new();
        for (giver, rules) in gauges.iter() {
            for given in &rules.gives {
                let Some(status) = self.0.get(&given.status) else {
                    continue;
                };
                let Some(swing) = worst(given, (status, harms), gauges) else {
                    continue;
                };
                let doing = (swing.doing).map_or(String::new(), |doing| {
                    format!(" while `{}`", written(doing))
                });
                let shown = |value: i32| f64::from(value) / 1000.0;
                notes.push(format!(
                    "status `{}`, which the gauge `{giver}` gives, goes on and off {} times in a minute{doing}: \
                     given with `{}` at {}, ended with it at {}; its `until` may say a value further off",
                    given.status,
                    swing.times,
                    swing.gauge,
                    shown(swing.given_at),
                    shown(swing.ended_at),
                ));
            }
        }
        notes
    }
}

/// The swing of `status`, given as `given` says, that goes on and off the most; the first of those as often.
fn worst<'a>(
    given: &'a GaugeStatus,
    (status, harms): (&StatusRules, &PackHarms),
    gauges: &'a PackGauges,
) -> Option<Swing<'a>> {
    let played = Played {
        given,
        status,
        harms,
        gauges: asked(given, gauges),
    };
    let mut doings: Vec<Option<&GaugeTest>> = vec![None];
    let mut starts: BTreeSet<(&str, i64)> = BTreeSet::new();
    let of_gauges = (played.gauges.values()).copied().flat_map(changes);
    for test in of_gauges.chain(given.tests()) {
        test.walk(1, &mut |test, _| {
            if is_doing(test) && !doings.contains(&Some(test)) {
                doings.push(Some(test));
            }
        });
    }
    for test in given.tests() {
        test.walk(1, &mut |test, _| {
            let GaugeTest::Gauge {
                name,
                at_least,
                under,
            } = test
            else {
                return;
            };
            let name = name.as_str();
            let Some(rules) = played.gauges.get(name) else {
                return;
            };
            for mark in [at_least, under].into_iter().flatten() {
                starts.extend([(name, i64::from(*mark)), (name, i64::from(*mark) - 1)]);
            }
            starts.extend([(name, rules.min.into()), (name, rules.max.into())]);
        });
    }
    let mut worst: Option<Swing<'a>> = None;
    for doing in doings {
        for &(gauge, value) in &starts {
            let swing = played.minute(gauge, value, doing);
            if let Some(swing) = swing
                && worst.as_ref().is_none_or(|worst| swing.times > worst.times)
            {
                worst = Some(swing);
            }
        }
    }
    worst
}

/// The gauges `given` asks about, and those their changes ask about in turn.
fn asked<'a>(given: &'a GaugeStatus, gauges: &'a PackGauges) -> BTreeMap<&'a str, &'a GaugeRules> {
    let mut found = BTreeMap::new();
    let mut names: Vec<&str> = given.tests().flat_map(names_in).collect();
    while let Some(name) = names.pop() {
        if found.contains_key(name) {
            continue;
        }
        if let Some(rules) = gauges.get(name) {
            found.insert(name, rules);
            names.extend(changes(rules).flat_map(names_in));
        }
    }
    found
}

fn changes(rules: &GaugeRules) -> impl Iterator<Item = &GaugeTest> {
    rules
        .changes
        .iter()
        .filter_map(|change| change.when.as_ref())
}

fn names_in(test: &GaugeTest) -> Vec<&str> {
    let mut names = Vec::new();
    test.walk(1, &mut |test, _| {
        if let GaugeTest::Gauge { name, .. } = test {
            names.push(name.as_str());
        }
    });
    names
}

/// Whether `test` is about what the player does.
fn is_doing(test: &GaugeTest) -> bool {
    !written(test).is_empty()
}

/// What its player does, as a file writes it; empty for what is no doing.
fn written(doing: &GaugeTest) -> &'static str {
    match doing {
        GaugeTest::Walking => "walking",
        GaugeTest::Sprinting => "sprinting",
        GaugeTest::Sneaking => "sneaking",
        GaugeTest::Swimming => "swimming",
        GaugeTest::Flying => "flying",
        GaugeTest::Gliding => "gliding",
        GaugeTest::Still => "still",
        GaugeTest::InFluid => "in_fluid",
        GaugeTest::Breathless => "breathless",
        GaugeTest::Gauge { .. } | GaugeTest::All(_) | GaugeTest::Any(_) | GaugeTest::Not(_) => "",
    }
}

/// A gauge as it goes, in parts.
struct Goes {
    value: i64,
    min: i64,
    max: i64,
}

impl Goes {
    fn add(&mut self, parts: i64) {
        // Not `clamp`, which panics on bounds out of order.
        self.value = (self.value + parts).min(self.max).max(self.min);
    }
}

struct Played<'a, 's> {
    given: &'a GaugeStatus,
    status: &'s StatusRules,
    harms: &'s PackHarms,
    gauges: BTreeMap<&'a str, &'a GaugeRules>,
}

impl<'a> Played<'a, '_> {
    /// A minute of it from `value` of `gauge`, in thousandths, the others being what a new player has.
    fn minute(
        &self,
        gauge: &'a str,
        value: i64,
        doing: Option<&'a GaugeTest>,
    ) -> Option<Swing<'a>> {
        let mut goes: BTreeMap<&str, Goes> = (self.gauges.iter())
            .map(|(name, rules)| {
                let first = if *name == gauge {
                    value
                } else {
                    i64::from(rules.first())
                };
                let (min, max) = (i64::from(rules.min) * TICKS, i64::from(rules.max) * TICKS);
                let mut goes = Goes { value: 0, min, max };
                goes.value = (first * TICKS).min(max).max(min);
                (*name, goes)
            })
            .collect();
        let (mut has, mut times) = (false, 0_u32);
        let (mut given_at, mut ended_at) = (None, None);
        for _ in 0..PLAYED_S * TICKS {
            let does = if has { self.left_of(doing) } else { doing };
            let now = holds(&self.given.when, does, &goes)
                || (has
                    && (self.given.until.as_ref()).is_some_and(|until| !holds(until, does, &goes)));
            if now != has {
                has = now;
                let value = goes.get(gauge)?.value.div_euclid(TICKS);
                let value = i32::try_from(value).ok();
                if has {
                    times += 1;
                    given_at = given_at.or(value);
                    self.start(&mut goes);
                } else {
                    ended_at = ended_at.or(value);
                }
            }
            let does = if has { self.left_of(doing) } else { doing };
            let rates: Vec<i64> = (self.gauges.iter())
                .map(|(name, rules)| self.rate(name, rules, has, does, &goes))
                .collect();
            for (goes, rate) in goes.values_mut().zip(rates) {
                goes.add(rate);
            }
            let dead = (self.gauges.values().zip(goes.values()))
                .any(|(rules, goes)| rules.at_min == Some(AtMin::Die) && goes.value <= goes.min);
            if dead {
                break;
            }
        }
        (times > MOST_GIVEN).then_some(Swing {
            times,
            gauge,
            given_at: given_at?,
            ended_at: ended_at?,
            doing,
        })
    }

    /// What its player still does of `doing` while it has the status.
    fn left_of(&self, doing: Option<&'a GaugeTest>) -> Option<&'a GaugeTest> {
        let cannot = |what: Cannot| self.status.cannot.contains(&what);
        match doing? {
            GaugeTest::Sprinting if cannot(Cannot::Sprint) => Some(&WALKING),
            GaugeTest::Sneaking if cannot(Cannot::Sneak) => Some(&WALKING),
            GaugeTest::Swimming if cannot(Cannot::Swim) => Some(&IN_FLUID),
            GaugeTest::Flying if cannot(Cannot::Fly) => None,
            GaugeTest::Gliding if cannot(Cannot::Glide) => None,
            other => Some(other),
        }
    }

    /// What it adds at once as it is given.
    fn start(&self, goes: &mut BTreeMap<&str, Goes>) {
        for moved in &self.status.gauges {
            if let Some(goes) = goes.get_mut(moved.gauge.as_str()) {
                goes.add(self.left(moved.once, moved.harm.as_deref()) * TICKS);
            }
        }
    }

    /// Parts a tick.
    fn rate(
        &self,
        name: &str,
        rules: &GaugeRules,
        has: bool,
        doing: Option<&GaugeTest>,
        goes: &BTreeMap<&str, Goes>,
    ) -> i64 {
        let left = |amount: i32, harm: Option<&str>| {
            if has {
                self.left(amount, harm)
            } else {
                amount.into()
            }
        };
        let own = (rules.changes.iter())
            .filter(|change| (change.when.as_ref()).is_none_or(|when| holds(when, doing, goes)))
            .map(|change| left(change.each_s, change.harm.as_deref()));
        let moves = (self.status.gauges.iter())
            .filter(|moved| has && moved.gauge == name)
            .map(|moved| left(moved.each_s, moved.harm.as_deref()));
        own.chain(moves).sum()
    }

    /// What the status itself leaves of `amount`, when it goes down by `harm`.
    fn left(&self, amount: i32, harm: Option<&str>) -> i64 {
        // It, and those it is a kind of: the loader refuses a loop, and none is without end here.
        let family = std::iter::successors(harm.filter(|_| amount < 0), |harm| {
            self.harms.get(harm)?.kind_of.as_deref()
        });
        let resisted = (family.take(1 + self.harms.iter().len()))
            .filter_map(|harm| self.status.resists.get(harm))
            .max()
            .map_or(0, |percent| i64::from((*percent).min(100)));
        i64::from(amount) * (100 - resisted) / 100
    }
}

/// Whether `test` holds for a player who does `doing`, and nothing that it does not bring ([`is_also`]).
fn holds(test: &GaugeTest, doing: Option<&GaugeTest>, goes: &BTreeMap<&str, Goes>) -> bool {
    match test {
        GaugeTest::Gauge {
            name,
            at_least,
            under,
        } => goes.get(name.as_str()).is_some_and(|goes| {
            at_least.is_none_or(|mark| goes.value >= i64::from(mark) * TICKS)
                && under.is_none_or(|mark| goes.value < i64::from(mark) * TICKS)
        }),
        GaugeTest::All(tests) => tests.iter().all(|test| holds(test, doing, goes)),
        GaugeTest::Any(tests) => tests.iter().any(|test| holds(test, doing, goes)),
        GaugeTest::Not(test) => !holds(test, doing, goes),
        does => doing.is_some_and(|doing| doing == does || is_also(doing, does)),
    }
}

/// Whether who does `doing` does `other` as well, on the ground or in a fluid: who sprints walks.
fn is_also(doing: &GaugeTest, other: &GaugeTest) -> bool {
    matches!(
        (doing, other),
        (GaugeTest::Sprinting, GaugeTest::Walking)
            | (
                GaugeTest::Swimming | GaugeTest::Breathless,
                GaugeTest::InFluid
            )
    )
}
