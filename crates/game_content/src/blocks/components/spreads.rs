//! Blocks that cover what is around them (ADR 0060): the `spreads` component, written on the cover.
//! Which blocks it takes, how far from it and after how long; tests, those of a `responds` rule, may
//! ask something of the cover and of the cell it is to take. Checked here and read as the server's own
//! data ([`SpreadRule`]), which judges the cells to take when something changes near them, never the
//! covers.
//!
//! What a cover takes ends as that cover: blocks that take each other in a circle would never stop,
//! and are refused ([`Covers`]).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{AIR_NAME, BlockRegistry, registry::BlockTypeDef, shape::CellTurn};

use super::responds::{
    every_test, no_place, passing, tags_in, test_name_problems, test_problems, turns_of,
};
use super::{
    Component, MAX_NEAR, MAX_NEAR_CELLS, MAX_RESPONSE_NAMES, MAX_TIMED_JITTER, Named, ResponseTest,
    TagValues, TimedSpan, Turned, type_holds_fluid,
};
use crate::ContentError;
use crate::blocks::{BlockEntry, BlockTag, NamedTags};

/// The shortest a cell takes to be covered.
pub const MIN_SPREAD_MS: u64 = 1_000;
/// The longest, a day: it counts only while the cell is loaded, so a longer one would seldom come.
pub const MAX_SPREAD_MS: u64 = 24 * 3_600_000;
/// The most a cell takes longer or less at random when a pack does not say, in a hundredth.
const DEFAULT_JITTER: u8 = 50;
/// The most cells a look at one cell to take reads for one of its covers, wherever that one may be and
/// what it needs included.
pub const MAX_SPREAD_READS: usize = 4_096;
/// The most covers that take one block: each is looked for around it.
pub const MAX_COVERS: usize = 8;

/// The components of the blocks of one cell no cover takes: what stands there is not one block alone.
const NEVER_TAKEN: [&str; 3] = ["half_cell", "branching", "collapse"];

/// How far from its cover a cell to take may be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpreadReach {
    /// Across, on the four sides and between them.
    pub within: u8,
    /// Above the cover.
    pub up: u8,
    /// Below it.
    pub down: u8,
}

/// How far a pack that does not say has it reach, along any axis.
pub(super) fn one() -> u8 {
    1
}

impl SpreadReach {
    /// The cells around a cover, its own left out.
    #[must_use]
    pub fn cells(self) -> usize {
        let across = 2 * usize::from(self.within) + 1;
        across * across * (usize::from(self.up) + usize::from(self.down) + 1) - 1
    }
}

/// The packs' covers, by type name: server-side data, never in the registry, its snapshot or its hash.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Spreads {
    pub types: BTreeMap<String, SpreadRule>,
    /// The tags their tests name.
    pub tags: NamedTags,
}

/// A type's `spreads` as the server reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SpreadRule {
    /// How each state of the cover is turned, in state index order: the sides of `needs` are its own.
    pub turns: Vec<CellTurn>,
    /// The types it takes, by name, its tags read: at least one, never itself.
    pub onto: BTreeSet<String>,
    pub reach: SpreadReach,
    /// How many covers have to be in reach of a cell, 1 at least.
    pub at_least: u16,
    pub after_ms: u64,
    /// How much shorter or longer that may be, in a hundredth of it.
    pub jitter: u8,
    /// What each of those covers needs.
    pub needs: Vec<ResponseTest>,
    /// What the cell to take needs; its sides are the world's.
    pub target_needs: Vec<ResponseTest>,
    /// Whether the block taken gives the cover the values of the properties both have.
    pub keeps: bool,
}

/// A `spreads` component's fields, as the file has them.
#[derive(Clone, Copy)]
struct Written<'a> {
    onto: &'a [String],
    reach: SpreadReach,
    at_least: Option<u16>,
    after: TimedSpan,
    jitter: Option<u8>,
    needs: &'a [ResponseTest],
    target_needs: &'a [ResponseTest],
    keeps: Option<bool>,
}

impl<'a> Written<'a> {
    fn of(component: &'a Component) -> Option<Self> {
        let Component::Spreads {
            onto,
            within,
            up,
            down,
            at_least,
            after,
            jitter,
            needs,
            target_needs,
            keeps,
        } = component
        else {
            return None;
        };
        Some(Self {
            onto,
            reach: SpreadReach {
                within: *within,
                up: *up,
                down: *down,
            },
            at_least: *at_least,
            after: *after,
            jitter: *jitter,
            needs,
            target_needs,
            keeps: *keeps,
        })
    }

    /// The tests it makes, those of the cover first.
    fn tests(self) -> impl Iterator<Item = &'a ResponseTest> {
        self.needs.iter().chain(self.target_needs)
    }

    /// [`SpreadRule::reads`].
    fn reads(self) -> usize {
        reads(self.reach, self.needs, self.target_needs)
    }
}

/// The cells a look at one cell to take reads, at most: `needs` once for each place a cover may be.
fn reads(reach: SpreadReach, needs: &[ResponseTest], target_needs: &[ResponseTest]) -> usize {
    let of = |tests: &[ResponseTest]| -> usize { tests.iter().map(ResponseTest::reads_all).sum() };
    reach.cells() * (1 + of(needs)) + of(target_needs)
}

impl SpreadRule {
    /// The cells a look at one cell to take reads for this cover, at most ([`MAX_SPREAD_READS`]).
    #[must_use]
    pub fn reads(&self) -> usize {
        reads(self.reach, &self.needs, &self.target_needs)
    }
}

/// Whether `tests` all hold only in a cell with a fluid.
fn wants_fluid(tests: &[ResponseTest]) -> bool {
    tests.iter().any(|test| match test {
        ResponseTest::Filled { .. } => true,
        ResponseTest::All(tests) => wants_fluid(tests),
        _ => false,
    })
}

/// That of `block`, if it is a cover.
fn cover_of(block: &BlockEntry) -> Option<Written<'_>> {
    let mut components = block.components.iter();
    components.find_map(|placed| Written::of(&placed.component))
}

/// What the covers of every pack take, their tags read.
#[derive(Default, Debug)]
pub(in crate::blocks) struct Covers {
    /// By cover.
    takes: BTreeMap<String, BTreeSet<String>>,
    /// What each block taken becomes.
    turned: Turned,
    /// How many covers take each.
    count: BTreeMap<String, usize>,
    /// The covers whose `onto` is wrong by itself, which is said elsewhere: that it stands for no block
    /// says nothing more.
    wrong: BTreeSet<String>,
}

impl Covers {
    /// Those of `blocks`; `tags`: every tag of the packs, `known` as in [`name_problems`]. A member of a
    /// tag that no cover takes is left out: the tag's other readers may want it there.
    pub(in crate::blocks) fn of<'a, 'b>(
        blocks: impl Iterator<Item = &'a BlockEntry>,
        tags: &BTreeMap<String, BlockTag>,
        known: impl Fn(&str) -> Option<Named<'b>>,
    ) -> Self {
        let mut covers = Self::default();
        for block in blocks {
            let Some(written) = cover_of(block) else {
                continue;
            };
            let is_wrong = |name: &String| match name.strip_prefix('#') {
                Some(tag) => !tags.contains_key(tag),
                None => never_taken(known(name)).is_some(),
            };
            if written.onto.is_empty() || written.onto.iter().any(is_wrong) {
                covers.wrong.insert(block.name.clone());
            }
            let named = written.onto.iter().flat_map(|name| {
                let members = name.strip_prefix('#').map(|tag| tags.get(tag));
                let own = members.is_none().then_some(name);
                let members = members.flatten().map(|tag| &tag.members);
                own.into_iter().chain(members.into_iter().flatten())
            });
            let taken: BTreeSet<String> = named
                .filter(|name| never_taken(known(name)).is_none())
                .cloned()
                .collect();
            for name in &taken {
                covers.turned.add(name, &block.name);
                *covers.count.entry(name.clone()).or_default() += 1;
            }
            covers.takes.insert(block.name.clone(), taken);
        }
        covers
    }

    /// Why the cover `block` may not take what it does.
    fn problems(&self, block: &str) -> Vec<String> {
        let Some(taken) = self.takes.get(block) else {
            return Vec::new();
        };
        let mut problems = Vec::new();
        if taken.is_empty() && !self.wrong.contains(block) {
            problems.push("`onto` stands for no block a cover takes".to_owned());
        }
        if taken.contains(block) {
            problems.push("`onto` stands for the block itself, which it covers already".to_owned());
        }
        let reached = self.turned.reached(block);
        let mut others = taken.iter().filter(|name| *name != block);
        if let Some(back) = others.find(|name| reached.contains(name.as_str())) {
            problems.push(format!(
                "it takes `{back}`, and is taken in turn by what becomes `{back}` again: they would \
                 go on for ever"
            ));
        }
        for (name, count) in taken
            .iter()
            .filter_map(|name| self.count.get_key_value(name))
        {
            if *count > MAX_COVERS {
                problems.push(format!(
                    "{count} blocks spread onto `{name}`: {MAX_COVERS} at most"
                ));
            }
        }
        problems
    }
}

/// Why no cover takes `other`, if none does.
fn never_taken(other: Option<Named<'_>>) -> Option<&'static str> {
    let of = |named: Named<'_>| {
        if named.block.name == AIR_NAME {
            return Some("which is nothing: a cover takes a block");
        }
        let mut components = named.block.components.iter();
        let unfit = components.any(|placed| NEVER_TAKEN.contains(&placed.component.name()));
        unfit.then_some("which shares its cell, or stands and falls with a structure")
    };
    no_place(other).or_else(|| other.and_then(of))
}

impl Spreads {
    /// The covers of `blocks`, those of `registry`; `tags`: every tag of the packs.
    pub(in crate::blocks) fn of<'a>(
        blocks: impl Iterator<Item = &'a BlockEntry>,
        registry: &BlockRegistry,
        tags: &BTreeMap<String, BlockTag>,
        covers: &Covers,
    ) -> Self {
        let mut all = Self::default();
        let written: Vec<(&BlockEntry, Written<'_>)> = blocks
            .filter_map(|block| Some((block, cover_of(block)?)))
            .collect();
        if written.is_empty() {
            return all;
        }
        let defs = registry.type_defs();
        let defs: BTreeMap<&str, &BlockTypeDef> =
            defs.iter().map(|def| (def.name.as_str(), def)).collect();
        for (block, written) in written {
            let (Some(def), Some(onto)) =
                (defs.get(block.name.as_str()), covers.takes.get(&block.name))
            else {
                continue;
            };
            for test in every_test(written.tests()) {
                all.tags.keep(test.names().1, tags);
            }
            let rule = SpreadRule {
                turns: turns_of(def),
                onto: onto.clone(),
                reach: written.reach,
                at_least: written.at_least.unwrap_or(1),
                after_ms: written.after.ms(),
                jitter: written.jitter.unwrap_or(DEFAULT_JITTER),
                needs: written.needs.to_vec(),
                target_needs: written.target_needs.to_vec(),
                keeps: written.keeps.unwrap_or(true),
            };
            all.types.insert(block.name.clone(), rule);
        }
        all
    }
}

/// What is wrong with a `spreads` of `block`, but for the blocks it names ([`name_problems`]) and the
/// tags (the tag readers').
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Some(written) = Written::of(component) else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    let names = written.onto;
    if names.is_empty() || names.len() > MAX_RESPONSE_NAMES {
        problems.push(format!(
            "`onto` lists {} names: from 1 to {MAX_RESPONSE_NAMES} (a tag names many blocks)",
            names.len()
        ));
    }
    for (at, name) in names.iter().enumerate() {
        if names.iter().take(at).any(|before| before == name) {
            problems.push(format!("`onto` lists `{name}` twice"));
        }
    }
    let reach = written.reach;
    let far = [
        ("within", reach.within),
        ("up", reach.up),
        ("down", reach.down),
    ];
    for (name, far) in far.into_iter().filter(|&(_, far)| far > MAX_NEAR) {
        problems.push(format!("`{name}: {far}` is past {MAX_NEAR}"));
    }
    let cells = reach.cells();
    if !(1..=MAX_NEAR_CELLS).contains(&cells) {
        problems.push(format!(
            "`within`, `up` and `down` hold {cells} cells around the block: from 1 to \
             {MAX_NEAR_CELLS}"
        ));
    }
    if let Some(least) = written.at_least
        && !(1..=cells).contains(&usize::from(least))
    {
        problems.push(format!("`at_least: {least}` is not from 1 to {cells}"));
    }
    let ms = written.after.ms();
    if !(MIN_SPREAD_MS..=MAX_SPREAD_MS).contains(&ms) {
        problems.push(format!("`after` is {ms} ms: from a second to a day"));
    }
    if let Some(jitter) = written.jitter.filter(|&jitter| jitter > MAX_TIMED_JITTER) {
        problems.push(format!("`jitter: {jitter}` is past {MAX_TIMED_JITTER}"));
    }
    let of_tests: Vec<String> = [
        test_problems(Some(block), "needs", written.needs),
        // Of another block, whatever it is: one of one cell.
        test_problems(None, "target_needs", written.target_needs),
    ]
    .concat();
    if wants_fluid(written.target_needs) && !type_holds_fluid(block) {
        problems.push(
            "`target_needs` wants a fluid in the cell, which this block would push out of it: it needs \
             `holds_fluid`"
                .to_owned(),
        );
    }
    // The tests are within their own bounds, so the count is one.
    if of_tests.is_empty() && cells <= MAX_NEAR_CELLS && written.reads() > MAX_SPREAD_READS {
        problems.push(format!(
            "a cell to take is looked at with {} others, `needs` counting once for each cell in \
             reach: {MAX_SPREAD_READS} at most",
            written.reads()
        ));
    }
    problems.extend(of_tests);
    problems.extend(every_test(written.tests()).into_iter().filter_map(|test| {
        // Nothing would tell the cell that it is to be looked at again.
        let changing = passing(test)?;
        Some(format!(
            "{changing} is a rule's test (`responds`): a cover needs what stands around it"
        ))
    }));
    problems
}

/// What is wrong with the blocks a `spreads` of `block` names, once every pack is loaded (`known`
/// answers what a name is, `None` for no block; `values`: what the members of each tag have): a pack
/// may name another's.
pub(in crate::blocks) fn name_problems<'a>(
    block: &BlockEntry,
    known: impl Fn(&str) -> Option<Named<'a>>,
    values: &TagValues<'_>,
    covers: &Covers,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    for placed in &block.components {
        let Some(written) = Written::of(&placed.component) else {
            continue;
        };
        let mut found: Vec<String> = every_test(written.tests())
            .into_iter()
            .flat_map(|test| test_name_problems(test, &known, values))
            .collect();
        let alone = written.onto.iter().filter(|name| !name.starts_with('#'));
        found.extend(alone.filter_map(|name| {
            let why = never_taken(known(name))?;
            Some(format!("`onto` names `{name}`, {why}"))
        }));
        found.extend(covers.problems(&block.name));
        errors.extend(found.into_iter().map(|message| ContentError::Component {
            file: block.file.clone(),
            line: placed.line,
            col: placed.col,
            at: "spreads".to_owned(),
            message,
        }));
    }
    errors
}

/// The tags `component` names, without their `#`.
pub(in crate::blocks) fn tags_of(component: &Component) -> Vec<&str> {
    Written::of(component).map_or_else(Vec::new, |written| {
        let onto = written.onto.iter();
        let mut tags: Vec<&str> = onto.filter_map(|name| name.strip_prefix('#')).collect();
        tags.extend(tags_in(written.tests()));
        tags
    })
}

#[cfg(test)]
mod tests;
