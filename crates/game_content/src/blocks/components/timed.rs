//! Blocks that change by themselves as time passes (ADR 0053): the `timed` component. Its stages
//! are the values of a property of the block, each lasting some time; what is around it may stop it
//! or change its speed, by the tests a `responds` rule makes. Checked here and read as the server's
//! own data ([`TimedRule`]): what stage a cell is at is computed from the world's clock, never
//! counted, so nothing here says how often a block is looked at.

use std::collections::BTreeMap;

use game_voxel::{BlockRegistry, registry::BlockTypeDef, shape::CellTurn};
use serde::Deserialize;

use super::multi_cell::cells_of;
use super::responds::{
    every_test, no_place, passing, tags_in, test_name_problems, test_problems, turns_of,
};
use super::{Component, Named, ResponseEvent, ResponseTest, TagValues};
use crate::ContentError;
use crate::blocks::{BlockEntry, BlockTag, NamedTags};

/// The shortest a stage lasts: every one of them is a change to save and to send. What is quicker is
/// a rule's (`responds`, `after`).
pub const MIN_TIMED_MS: u64 = 1_000;
/// The longest, a year.
pub const MAX_TIMED_MS: u64 = 365 * 24 * 3_600_000;
/// The most a stage is made shorter or longer at random, in a hundredth of it.
pub const MAX_TIMED_JITTER: u8 = 50;
/// The most `speeds` of one block.
pub const MAX_TIMED_SPEEDS: usize = 8;
/// The most one of them speeds it up, in a hundredth of its own speed.
pub const MAX_TIMED_PERCENT: u16 = 1_000;

/// How long a stage lasts, as a pack writes it: `s(90)`, `min(20)`. Time of the running world, not of
/// its sky's days.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimedSpan {
    Ms(u32),
    S(u32),
    Min(u32),
    H(u32),
}

impl TimedSpan {
    /// In milliseconds.
    #[must_use]
    pub fn ms(self) -> u64 {
        match self {
            Self::Ms(ms) => u64::from(ms),
            Self::S(s) => u64::from(s) * 1_000,
            Self::Min(min) => u64::from(min) * 60_000,
            Self::H(h) => u64::from(h) * 3_600_000,
        }
    }
}

/// What changes the speed of a `timed` block.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimedSpeed {
    /// What must be true for the speed to change.
    #[serde(rename = "if")]
    pub test: ResponseTest,
    /// In a hundredth of its speed without it, 1 to [`MAX_TIMED_PERCENT`]: 50 is half as fast, 200
    /// twice.
    pub percent: u16,
}

/// What becomes of a `timed` block after its last stage.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TimedEnd {
    /// It stays in it.
    #[default]
    Stops,
    /// It comes back to the first, for the same times again.
    Restarts,
    /// Another block takes its place, with the values of the properties both have (`keeps`, true
    /// when left out). With `gives`, what the block gives when it goes comes out of it (its `drops`,
    /// with `by: [changed]`); else nothing does.
    Becomes {
        block: String,
        #[serde(default)]
        keeps: Option<bool>,
        #[serde(default)]
        gives: bool,
    },
}

/// The packs' `timed` blocks, by type name: server-side data, never in the registry, its snapshot or
/// its hash.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Timed {
    pub types: BTreeMap<String, TimedRule>,
    /// The tags their tests name.
    pub tags: NamedTags,
}

/// A type's `timed` as the server reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TimedRule {
    /// How each state is turned, in state index order: the sides of its tests are the block's own.
    pub turns: Vec<CellTurn>,
    /// The property whose values are its stages, in their order; `None`: it has one stage.
    pub property: Option<String>,
    /// How long each stage that ends lasts, in milliseconds: every one, but for the last of a block
    /// that stops there.
    pub lasts_ms: Vec<u64>,
    /// How much shorter or longer each may be, in a hundredth of it.
    pub jitter: u8,
    /// It goes on while they all hold, else it waits.
    pub needs: Vec<ResponseTest>,
    /// Each that holds changes its speed.
    pub speeds: Vec<TimedSpeed>,
    pub end: TimedEnd,
    /// Whether the time its chunk spends unloaded counts, within what the server allows.
    pub while_unloaded: bool,
}

/// A `timed` component's fields, as the file has them.
#[derive(Clone, Copy)]
struct Written<'a> {
    property: Option<&'a str>,
    stages: &'a [TimedSpan],
    jitter: u8,
    needs: &'a [ResponseTest],
    speeds: &'a [TimedSpeed],
    end: &'a TimedEnd,
    while_unloaded: Option<bool>,
}

impl<'a> Written<'a> {
    fn of(component: &'a Component) -> Option<Self> {
        let Component::Timed {
            property,
            stages,
            jitter,
            needs,
            speeds,
            on_complete,
            while_unloaded,
        } = component
        else {
            return None;
        };
        Some(Self {
            property: property.as_deref(),
            stages,
            jitter: *jitter,
            needs,
            speeds,
            end: on_complete,
            while_unloaded: *while_unloaded,
        })
    }

    /// The tests it makes, each field's own.
    fn tests(self) -> impl Iterator<Item = &'a ResponseTest> {
        let speeds = self.speeds.iter().map(|speed| &speed.test);
        self.needs.iter().chain(speeds)
    }

    /// The stages that end, of a block that has `values` of them.
    fn ending(self, values: usize) -> usize {
        match self.end {
            TimedEnd::Stops => values.saturating_sub(1),
            TimedEnd::Restarts | TimedEnd::Becomes { .. } => values,
        }
    }

    /// How long each of the `count` stages that end lasts: a single one written is every one's.
    fn lasts_ms(self, count: usize) -> Vec<u64> {
        match self.stages {
            [every] => vec![every.ms(); count],
            each => each.iter().map(|stage| stage.ms()).collect(),
        }
    }
}

impl Timed {
    /// The `timed` of `blocks`, those of `registry`; `tags`: every tag of the packs.
    pub(in crate::blocks) fn of<'a>(
        blocks: impl Iterator<Item = &'a BlockEntry>,
        registry: &BlockRegistry,
        tags: &BTreeMap<String, BlockTag>,
    ) -> Self {
        let timed: Vec<(&BlockEntry, Written<'_>)> = blocks
            .filter_map(|block| {
                let mut components = block.components.iter();
                let written = components.find_map(|placed| Written::of(&placed.component))?;
                Some((block, written))
            })
            .collect();
        if timed.is_empty() {
            return Self::default();
        }
        let defs = registry.type_defs();
        let defs: BTreeMap<&str, &BlockTypeDef> =
            defs.iter().map(|def| (def.name.as_str(), def)).collect();
        let mut all = Self::default();
        for (block, written) in timed {
            let Some(def) = defs.get(block.name.as_str()) else {
                continue;
            };
            for test in every_test(written.tests()) {
                all.tags.keep(test.names().1, tags);
            }
            all.types
                .insert(block.name.clone(), type_rule(written, def));
        }
        all
    }
}

/// `written` read for the type `def`.
fn type_rule(written: Written<'_>, def: &BlockTypeDef) -> TimedRule {
    let values = written.property.map_or(1, |name| {
        let mut properties = def.properties.iter();
        let property = properties.find(|property| property.name == name);
        property.map_or(1, |property| property.values.len())
    });
    TimedRule {
        turns: turns_of(def),
        property: written.property.map(str::to_owned),
        lasts_ms: written.lasts_ms(written.ending(values)),
        jitter: written.jitter,
        needs: written.needs.to_vec(),
        speeds: written.speeds.to_vec(),
        end: written.end.clone(),
        while_unloaded: written.while_unloaded.unwrap_or(true),
    }
}

/// What is wrong with a `timed` of `block`, but for the blocks it names ([`name_problems`]) and the
/// tags (the tag readers').
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Some(written) = Written::of(component) else {
        return Vec::new();
    };
    let mut problems = stage_problems(block, written);
    if written.jitter > MAX_TIMED_JITTER {
        problems.push(format!(
            "`jitter: {}` is past {MAX_TIMED_JITTER}",
            written.jitter
        ));
    }
    if written.speeds.len() > MAX_TIMED_SPEEDS {
        problems.push(format!(
            "{} `speeds`: a block has {MAX_TIMED_SPEEDS} at most",
            written.speeds.len()
        ));
    } else {
        // All together: a look at the block makes every one of them.
        problems.extend(test_problems(Some(block), "timed", written.tests()));
    }
    for test in every_test(written.tests()) {
        // Nothing would tell the block that its speed is to be looked at again.
        let Some(changing) = passing(test) else {
            continue;
        };
        problems.push(format!(
            "{changing} is a rule's test (`responds`): what a `timed` block needs is what stands \
             around it"
        ));
    }
    for speed in written.speeds {
        if !(1..=MAX_TIMED_PERCENT).contains(&speed.percent) || speed.percent == 100 {
            problems.push(format!(
                "`percent: {}` is not from 1 to {MAX_TIMED_PERCENT}, or changes nothing (100)",
                speed.percent
            ));
        }
    }
    if matches!(written.end, TimedEnd::Becomes { .. }) && cells_of(block).is_some() {
        problems.push("`becomes` on a block of several cells: it fills them".to_owned());
    }
    problems.extend(other_wait(block).map(|other| {
        format!("`timed` beside {other}: a block waits for one thing, write both as stages")
    }));
    problems
}

/// What is wrong with its stages: the values of its property, and how long each lasts.
fn stage_problems(block: &BlockEntry, written: Written<'_>) -> Vec<String> {
    let mut problems = Vec::new();
    let values = match written.property {
        Some(name) => match block.properties.get(name) {
            Some(kind) => kind.values().len(),
            None => {
                return vec![format!(
                    "`timed` names `{name}`, which is no property declared in `properties`"
                )];
            }
        },
        None if matches!(written.end, TimedEnd::Becomes { .. }) => 1,
        None => {
            return vec![
                "`timed` without a `property` has one stage: it can only become another block \
                 (`on_complete: becomes(block: ..)`)"
                    .to_owned(),
            ];
        }
    };
    let ending = written.ending(values);
    let given = written.stages.len();
    if given != 1 && given != ending {
        problems.push(format!(
            "`stages` says how long {given} stages last: {ending} of them end (or one time for all)"
        ));
    }
    for (at, stage) in written.stages.iter().enumerate() {
        let ms = stage.ms();
        if !(MIN_TIMED_MS..=MAX_TIMED_MS).contains(&ms) {
            problems.push(format!(
                "stage {at} lasts {ms} ms: one lasts from a second to a year"
            ));
        }
    }
    problems
}

/// Something else of `block` that waits some time in a state: one cell is owed one change.
fn other_wait(block: &BlockEntry) -> Option<&'static str> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Interact {
                revert: Some(_), ..
            } => Some("the `revert` of its `interact`"),
            Component::Responds { rules } => {
                let mut events = rules.iter().flat_map(|rule| &rule.on);
                events
                    .any(|event| matches!(event, ResponseEvent::After { .. }))
                    .then_some("an `after` of its `responds`")
            }
            _ => None,
        })
}

/// What is wrong with the blocks a `timed` of `block` names, once every pack is loaded (`known`
/// answers what a name is, `None` for no block; `tags`: what the members of each have): a pack may
/// name another's.
pub(in crate::blocks) fn name_problems<'a>(
    block: &BlockEntry,
    known: impl Fn(&str) -> Option<Named<'a>>,
    tags: &TagValues<'_>,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    for placed in &block.components {
        let Some(written) = Written::of(&placed.component) else {
            continue;
        };
        let mut found: Vec<String> = every_test(written.tests())
            .into_iter()
            .flat_map(|test| test_name_problems(test, &known, tags))
            .collect();
        if let TimedEnd::Becomes { block: name, .. } = written.end {
            let why = if *name == block.name {
                Some("the block itself: `on_complete: restarts`")
            } else {
                no_place(known(name))
            };
            found.extend(why.map(|why| format!("`becomes` names `{name}`, {why}")));
        }
        errors.extend(found.into_iter().map(|message| ContentError::Component {
            file: block.file.clone(),
            line: placed.line,
            col: placed.col,
            at: "timed".to_owned(),
            message,
        }));
    }
    errors
}

/// The tags `component` names, without their `#`.
pub(in crate::blocks) fn tags_of(component: &Component) -> Vec<&str> {
    Written::of(component).map_or_else(Vec::new, |written| tags_in(written.tests()))
}

#[cfg(test)]
mod tests;
