//! What a list gives, worked out rather than drawn: how often nothing, how many of each item on average, and every
//! outcome with how often it comes. It goes through the lists the server draws from, and asks what an entry asks
//! by the same rule ([`When::unmet`](super::When)), so that the two cannot disagree on what is read.
//!
//! The draws of a list are apart from one another, but for its `last`: what is read after one is read as often as it
//! did not give. What the improvements of a tool add is left out ([`Asked::more`](super::Asked) is taken as none).

use std::collections::BTreeMap;

use game_content::blocks::ALWAYS;
use game_sim::placements_in;
use game_voxel::ItemTypeId;
use game_voxel::registry::BlockType;

use super::{Asked, Drawn, Entry, Given, LootRules, MAX_DEPTH, What};

/// The most outcomes told apart: past them only the averages are worked out, which stay exact.
pub(super) const MAX_OUTCOMES: usize = 1_024;
/// The most pairs of outcomes put together in one step: what bounds the time it takes.
const MAX_PAIRS: usize = 1 << 16;

/// What comes out of a block that goes. Every share is from 0 (never) to 1 (always).
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Odds {
    /// How often nothing at all comes.
    pub nothing: f64,
    pub items: BTreeMap<ItemTypeId, Share>,
}

/// What there is of an item.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Share {
    /// How many, on average.
    pub mean: f64,
    /// How often at least one comes.
    pub any: f64,
}

/// Everything that may come out as a whole, each with how often.
type Outcomes = BTreeMap<Drawn, f64>;

/// A block that goes, what it gives being read from a list.
struct Reading<'a> {
    rules: &'a LootRules,
    asked: &'a Asked<'a>,
    block: BlockType,
}

/// Where what a block gives is read.
enum Read<'a> {
    /// Nowhere: always this, or nothing.
    Always(Option<(ItemTypeId, u32)>),
    List(Reading<'a>, usize),
}

impl LootRules {
    /// What [`draw`](Self::draw) gives of `asked`, over as many blocks as one likes.
    pub(super) fn odds(&self, asked: &Asked<'_>, table: Option<&str>) -> Odds {
        match self.read_of(asked, table) {
            Read::List(reading, list) => reading.odds(list),
            Read::Always(given) => Odds {
                nothing: if given.is_some() { 0.0 } else { 1.0 },
                items: (given.into_iter())
                    .map(|(item, count)| {
                        let (mean, any) = (f64::from(count), 1.0);
                        (item, Share { mean, any })
                    })
                    .collect(),
            },
        }
    }

    /// Each thing it may give as a whole, the most frequent first; `None` when they are past [`MAX_OUTCOMES`].
    pub(super) fn outcomes(
        &self,
        asked: &Asked<'_>,
        table: Option<&str>,
    ) -> Option<Vec<(Drawn, f64)>> {
        let (reading, list) = match self.read_of(asked, table) {
            Read::List(reading, list) => (reading, list),
            Read::Always(given) => return Some(vec![(given.into_iter().collect(), 1.0)]),
        };
        let outcomes = reading.outcomes(list, 0, &mut BTreeMap::new())?;
        let mut all: Vec<(Drawn, f64)> = outcomes.into_iter().collect();
        // Stable: of two as frequent, that of the first items first.
        all.sort_by(|(_, one), (_, other)| other.total_cmp(one));
        Some(all)
    }

    fn read_of<'a>(&'a self, asked: &'a Asked<'a>, table: Option<&str>) -> Read<'a> {
        let Some(block) = asked.registry.block_type(asked.block) else {
            return Read::Always(None);
        };
        let reading = Reading {
            rules: self,
            asked,
            block,
        };
        let list = match table {
            Some(table) => self.tables.get(table).copied(),
            None => match self.blocks.get(&block) {
                Some(Given::List(list)) => Some(*list),
                Some(Given::Nothing) => None,
                None => return Read::Always(reading.itself()),
            },
        };
        list.map_or(Read::Always(None), |list| Read::List(reading, list))
    }
}

impl Reading<'_> {
    fn odds(&self, list: usize) -> Odds {
        let mut items = BTreeMap::new();
        for (item, mean) in self.means(list, 0, &mut BTreeMap::new()) {
            let any = 1.0 - self.missing(list, 0, Some(item), &mut BTreeMap::new());
            if mean > 0.0 {
                items.insert(item, Share { mean, any });
            }
        }
        Odds {
            nothing: self.missing(list, 0, None, &mut BTreeMap::new()),
            items,
        }
    }

    /// The entries of `list` that what they ask lets in.
    fn met(&self, list: usize, depth: u32) -> impl Iterator<Item = &Entry> {
        let lists = self.rules.lists.get(list).filter(|_| depth <= MAX_DEPTH);
        let entries = lists.map_or(&[][..], Vec::as_slice).iter();
        entries.filter(|entry| {
            let when = entry.when.as_ref();
            when.and_then(|when| when.unmet(self.asked, self.block))
                .is_none()
        })
    }

    /// The item of the block that goes, and how many of it were placed.
    fn itself(&self) -> Option<(ItemTypeId, u32)> {
        let item = self.rules.itself.get(&self.block)?;
        Some((*item, placements_in(self.asked.registry, self.asked.block)))
    }

    /// How often `list`, read once, gives none of `of`, or nothing at all. `known`: the lists already worked out.
    fn missing(
        &self,
        list: usize,
        depth: u32,
        of: Option<ItemTypeId>,
        known: &mut BTreeMap<usize, f64>,
    ) -> f64 {
        if let Some(&known) = known.get(&list) {
            return known;
        }
        // None of it so far: while it is read on, and once it stopped.
        let (mut reading, mut stopped) = (1.0, 0.0);
        for entry in self.met(list, depth) {
            let chance = chance_of(entry);
            let without = chance * self.entry_missing(entry, depth, of, known);
            if entry.last {
                stopped += reading * without;
                reading *= 1.0 - chance;
            } else {
                reading *= 1.0 - chance + without;
            }
        }
        known.insert(list, reading + stopped);
        reading + stopped
    }

    /// The same of what `entry` gives, once it does.
    fn entry_missing(
        &self,
        entry: &Entry,
        depth: u32,
        of: Option<ItemTypeId>,
        known: &mut BTreeMap<usize, f64>,
    ) -> f64 {
        let is_not = |item: ItemTypeId| f64::from(u8::from(of.is_some_and(|of| of != item)));
        let once = match entry.what {
            What::Itself => self.itself().map_or(1.0, |(item, _)| is_not(item)),
            What::Item(item) => is_not(item),
            What::List(list) => self.missing(list, depth + 1, of, known),
            What::OneOf(list) => {
                let mut without = 0.0;
                let mut all = 0.0;
                for choice in self.met(list, depth + 1) {
                    let weight = f64::from(choice.weight);
                    without += weight * self.entry_missing(choice, depth + 1, of, known);
                    all += weight;
                }
                if all > 0.0 { without / all } else { 1.0 }
            }
        };
        average(counts(entry).map(|count| once.powi(i32::from(count))))
    }

    /// How many of each item `list`, read once, gives on average.
    fn means(
        &self,
        list: usize,
        depth: u32,
        known: &mut BTreeMap<usize, BTreeMap<ItemTypeId, f64>>,
    ) -> BTreeMap<ItemTypeId, f64> {
        if let Some(known) = known.get(&list) {
            return known.clone();
        }
        let mut means = BTreeMap::new();
        let mut reading = 1.0;
        for entry in self.met(list, depth) {
            let chance = chance_of(entry);
            for (item, mean) in self.entry_means(entry, depth, known) {
                *means.entry(item).or_default() += reading * chance * mean;
            }
            if entry.last {
                reading *= 1.0 - chance;
            }
        }
        known.insert(list, means.clone());
        means
    }

    fn entry_means(
        &self,
        entry: &Entry,
        depth: u32,
        known: &mut BTreeMap<usize, BTreeMap<ItemTypeId, f64>>,
    ) -> BTreeMap<ItemTypeId, f64> {
        let times = average(counts(entry).map(f64::from));
        let mut once = match entry.what {
            What::Itself => (self.itself().into_iter())
                .map(|(item, count)| (item, f64::from(count)))
                .collect(),
            What::Item(item) => BTreeMap::from([(item, 1.0)]),
            What::List(list) => self.means(list, depth + 1, known),
            What::OneOf(list) => {
                let all: f64 = (self.met(list, depth + 1))
                    .map(|choice| f64::from(choice.weight))
                    .sum();
                let mut means: BTreeMap<ItemTypeId, f64> = BTreeMap::new();
                for choice in self.met(list, depth + 1) {
                    let share = f64::from(choice.weight) / all;
                    for (item, mean) in self.entry_means(choice, depth + 1, known) {
                        *means.entry(item).or_default() += share * mean;
                    }
                }
                means
            }
        };
        for mean in once.values_mut() {
            *mean *= times;
        }
        once
    }

    /// Every outcome of `list` read once; `None` when they are too many.
    fn outcomes(
        &self,
        list: usize,
        depth: u32,
        known: &mut BTreeMap<usize, Option<Outcomes>>,
    ) -> Option<Outcomes> {
        if let Some(known) = known.get(&list) {
            return known.clone();
        }
        let found = self.outcomes_of(list, depth, known);
        known.insert(list, found.clone());
        found
    }

    fn outcomes_of(
        &self,
        list: usize,
        depth: u32,
        known: &mut BTreeMap<usize, Option<Outcomes>>,
    ) -> Option<Outcomes> {
        let mut reading = Outcomes::from([(Drawn::new(), 1.0)]);
        let mut stopped = Outcomes::new();
        for entry in self.met(list, depth) {
            let chance = chance_of(entry);
            let gives = self.entry_outcomes(entry, depth, known)?;
            let gave = both(&reading, &gives)?;
            let mut goes_on = scaled(&reading, 1.0 - chance);
            add(
                if entry.last {
                    &mut stopped
                } else {
                    &mut goes_on
                },
                &gave,
                chance,
            );
            reading = goes_on;
            if reading.len() > MAX_OUTCOMES || stopped.len() > MAX_OUTCOMES {
                return None;
            }
        }
        add(&mut reading, &stopped, 1.0);
        reading.retain(|_, often| *often > 0.0);
        (reading.len() <= MAX_OUTCOMES).then_some(reading)
    }

    fn entry_outcomes(
        &self,
        entry: &Entry,
        depth: u32,
        known: &mut BTreeMap<usize, Option<Outcomes>>,
    ) -> Option<Outcomes> {
        let nothing = || Outcomes::from([(Drawn::new(), 1.0)]);
        let once = match entry.what {
            What::Itself => match self.itself() {
                Some(given) => Outcomes::from([(Drawn::from([given]), 1.0)]),
                None => nothing(),
            },
            What::Item(item) => Outcomes::from([(Drawn::from([(item, 1)]), 1.0)]),
            What::List(list) => self.outcomes(list, depth + 1, known)?,
            What::OneOf(list) => {
                let all: f64 = (self.met(list, depth + 1))
                    .map(|choice| f64::from(choice.weight))
                    .sum();
                let mut found = Outcomes::new();
                for choice in self.met(list, depth + 1) {
                    let gives = self.entry_outcomes(choice, depth + 1, known)?;
                    add(&mut found, &gives, f64::from(choice.weight) / all);
                }
                if found.is_empty() { nothing() } else { found }
            }
        };
        // So many times over, each as likely as the others.
        let each = 1.0 / counts(entry).len() as f64;
        let mut times = nothing();
        let mut found = Outcomes::new();
        let most = entry.most.max(entry.least);
        for count in 0..=most {
            if count >= entry.least {
                add(&mut found, &times, each);
            }
            if found.len() > MAX_OUTCOMES {
                return None;
            }
            if count < most {
                times = both(&times, &once)?;
            }
        }
        Some(found)
    }
}

fn chance_of(entry: &Entry) -> f64 {
    f64::from(entry.chance) / f64::from(ALWAYS)
}

/// How many times an entry gives, each as likely: the server draws as many more as there are above the least.
fn counts(entry: &Entry) -> impl ExactSizeIterator<Item = u16> + Clone {
    // Not a range of its two ends: one whose ends are crossed gives its least, as when it is drawn.
    let most = entry.most.max(entry.least);
    let least = entry.least;
    (0..=most - least).map(move |more| least + more)
}

fn average(values: impl ExactSizeIterator<Item = f64>) -> f64 {
    let count = values.len() as f64;
    values.sum::<f64>() / count
}

/// What comes of both, apart from one another; `None` when it is too much to work out.
fn both(one: &Outcomes, other: &Outcomes) -> Option<Outcomes> {
    if one.len().saturating_mul(other.len()) > MAX_PAIRS {
        return None;
    }
    let mut found = Outcomes::new();
    for (drawn, often) in one {
        for (more, as_often) in other {
            let mut drawn = drawn.clone();
            for (&item, &count) in more {
                let sum = drawn.entry(item).or_default();
                *sum = sum.saturating_add(count);
            }
            *found.entry(drawn).or_default() += often * as_often;
        }
    }
    (found.len() <= MAX_OUTCOMES).then_some(found)
}

fn scaled(outcomes: &Outcomes, by: f64) -> Outcomes {
    let each = outcomes.iter().filter(|_| by > 0.0);
    each.map(|(drawn, often)| (drawn.clone(), often * by))
        .collect()
}

fn add(to: &mut Outcomes, more: &Outcomes, by: f64) {
    for (drawn, often) in more {
        *to.entry(drawn.clone()).or_default() += often * by;
    }
}

#[cfg(test)]
mod tests;
