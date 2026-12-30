//! Blocks that answer what happens to them (ADR 0058): the `responds` component, a list of rules.
//! Each names events of the block, the states it answers in, a test of what is around it, and what
//! it does; every part is one of a closed list. Checked here and read as the server's own data
//! ([`TypeResponses`]): the server alone runs a rule, and clients see the blocks change.
//!
//! One event runs one rule, the first of the file that answers it, so what a rule makes of each
//! state is known when the pack loads.

mod check;
mod names;

use std::collections::BTreeMap;
use std::sync::Arc;

use game_voxel::{BlockRegistry, registry::BlockTypeDef, shape::CellTurn};
use serde::Deserialize;

use super::interact::{InteractAction, next_values};
use super::{Component, Condition, all_properties, state_values};
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::{LocalFace, turn_of};
use crate::blocks::{BlockEntry, BlockTag, NamedTags};

pub(super) use check::{Asked, no_place, problems, side_problems, test_problems};
pub(super) use names::test_name_problems;
pub(in crate::blocks) use names::{TagValues, name_problems, tags_of};

/// The most rules one block has.
pub const MAX_RESPONSES: usize = 16;
/// The most actions one rule runs.
pub const MAX_RESPONSE_ACTIONS: usize = 8;
/// The most tests one rule makes, `all`, `any` and `not` counted.
pub const MAX_RESPONSE_TESTS: usize = 16;
/// How deep tests are written one in another.
pub const MAX_RESPONSE_TEST_DEPTH: usize = 4;
/// The most blocks and tags one test names.
pub const MAX_RESPONSE_NAMES: usize = 16;
/// How far a `near` looks, each way.
pub const MAX_NEAR: u8 = 4;
/// The most cells the `near` and the `sky_open` of one rule look at, all together.
pub const MAX_NEAR_CELLS: usize = 512;
/// What a `sky_open` counts for among them: it goes up its column, chunk by chunk past its own.
pub const SKY_OPEN_CELLS: usize = 32;
/// How far from its block a rule may do something to players, in blocks.
pub const MAX_BODY_REACH: u8 = 16;
/// The most bytes of a word blocks tell each other.
pub const MAX_WORD_BYTES: usize = 64;
/// The most bytes of the name of an effect of particles or of a sound, `pack:name`.
pub const MAX_EFFECT_NAME_BYTES: usize = 64;

/// One rule of a `responds`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    /// What it answers, one of them.
    pub on: Vec<ResponseEvent>,
    /// The states it answers in, as a permutation says them; empty: every one.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// What must be true around the block for the rule to run; nothing is asked without it.
    #[serde(default, rename = "if")]
    pub test: Option<ResponseTest>,
    /// What the rule does, in this order.
    #[serde(rename = "do")]
    pub actions: Vec<ResponseAction>,
}

/// What happens to a block. Sides are the block's own, turned with its state; none named: all.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ResponseEvent {
    /// A player's press was taken.
    Pressed,
    /// It came to its cell or changed state, whatever did it.
    Changed,
    /// The fluid of its cell came, went, rose or fell, the block staying as it is.
    FluidChanged,
    /// The cell across one of these sides changed: its block or its fluid.
    Beside {
        #[serde(default)]
        sides: Vec<LocalFace>,
    },
    /// How strong a signal is that the cell across one of these sides carries changed (ADR 0075), which
    /// `beside` does not tell.
    SignalBeside {
        #[serde(default)]
        sides: Vec<LocalFace>,
    },
    /// A block across one of these sides told it `word`.
    Told {
        word: String,
        #[serde(default)]
        from: Vec<LocalFace>,
    },
    /// It has been in its state for that long, and again as long as it stays in it, while some
    /// client holds its chunk.
    After {
        ms: u32,
    },
    /// Its chunk came into the world.
    Loaded,
    /// A player's feet came on it, or left it.
    SteppedOn,
    SteppedOff,
    /// A player came into its outline, or left it.
    Entered,
    Left,
}

/// What a rule asks of the world before it runs, a `timed` block to go on, or a `spreads` one to take
/// a cell.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ResponseTest {
    /// At least `at_least` (1) of these sides touch one of `blocks` (full names, or tags:
    /// `#ns:tag`), in a state that has the values of `when`. A fluid counts as the block it is.
    Beside {
        blocks: Vec<String>,
        #[serde(default)]
        when: BTreeMap<String, Condition>,
        #[serde(default)]
        sides: Vec<LocalFace>,
        #[serde(default)]
        at_least: Option<u8>,
    },
    /// At least `at_least` (1) of the cells around it hold one of `blocks`, as `beside` says it:
    /// those up to `within` (1 to [`MAX_NEAR`]) away on the four sides, from `down` (0) below it to
    /// `up` (0) above it, the world's. Around its first cell, for a block of several.
    Near {
        blocks: Vec<String>,
        #[serde(default)]
        when: BTreeMap<String, Condition>,
        within: u8,
        #[serde(default)]
        up: u8,
        #[serde(default)]
        down: u8,
        #[serde(default)]
        at_least: Option<u16>,
    },
    /// Nothing above it, up to the top of the world, stops the sky's fall.
    SkyOpen,
    /// Its cell holds one of these fluids, or any when none is named.
    Filled {
        #[serde(default)]
        by: Vec<String>,
    },
    /// A player is on it or in its outline.
    Occupied,
    /// So many times in a hundred, drawn from the world's tick and the cell.
    Chance {
        percent: u8,
    },
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
}

impl ResponseTest {
    /// The tests written in it.
    fn inner(&self) -> &[Self] {
        match self {
            Self::All(tests) | Self::Any(tests) => tests,
            Self::Not(test) => std::slice::from_ref(test.as_ref()),
            Self::Beside { .. }
            | Self::Near { .. }
            | Self::SkyOpen
            | Self::Filled { .. }
            | Self::Occupied
            | Self::Chance { .. } => &[],
        }
    }

    /// It and every test in it.
    fn every(&self) -> Vec<&Self> {
        let mut found = vec![self];
        let mut at = 0;
        while let Some(&test) = found.get(at) {
            found.extend(test.inner());
            at += 1;
        }
        found
    }

    fn depth(&self) -> usize {
        let inner = self.inner().iter().map(Self::depth);
        1 + inner.max().unwrap_or(0)
    }

    /// The blocks and tags it names, with the field that names them.
    pub(super) fn names(&self) -> (&'static str, &[String]) {
        match self {
            Self::Beside { blocks, .. } | Self::Near { blocks, .. } => ("blocks", blocks),
            Self::Filled { by } => ("by", by),
            _ => ("", &[]),
        }
    }

    /// The values it asks of the blocks it names, with its own name; `None`: it asks for none.
    fn asks(&self) -> Option<(&'static str, &BTreeMap<String, Condition>)> {
        match self {
            Self::Beside { when, .. } => Some(("beside", when)),
            Self::Near { when, .. } => Some(("near", when)),
            _ => None,
        }
    }

    /// The cells it and every test in it read beyond the sides of their block, at most.
    #[must_use]
    pub fn reads(&self) -> usize {
        self.every().iter().map(|test| test.cells()).sum()
    }

    /// The cells it and every test in it read, those beside their block and its own included, for a
    /// block of one cell.
    pub(super) fn reads_all(&self) -> usize {
        let of = |test: &&Self| match test {
            Self::Beside { sides, .. } if sides.is_empty() => 6,
            Self::Beside { sides, .. } => sides.len(),
            Self::Filled { .. } => 1,
            _ => test.cells(),
        };
        self.every().iter().map(of).sum()
    }

    /// The cells a `near` looks at, its own left out, or what a `sky_open` counts for. Those of the
    /// tests in it are theirs.
    fn cells(&self) -> usize {
        match self {
            Self::SkyOpen => SKY_OPEN_CELLS,
            Self::Near {
                within, up, down, ..
            } => {
                let across = 2 * usize::from(*within) + 1;
                across * across * (usize::from(*up) + usize::from(*down) + 1) - 1
            }
            _ => 0,
        }
    }
}

/// Every test written in `tests`.
pub(super) fn every_test<'a>(
    tests: impl IntoIterator<Item = &'a ResponseTest>,
) -> Vec<&'a ResponseTest> {
    tests.into_iter().flat_map(ResponseTest::every).collect()
}

/// The name of `test` when it is of what passes and changes no block: nothing tells a block that waits
/// for one that it is to be looked at again.
pub(super) fn passing(test: &ResponseTest) -> Option<&'static str> {
    match test {
        ResponseTest::Occupied => Some("`occupied`"),
        ResponseTest::Chance { .. } => Some("`chance`"),
        _ => None,
    }
}

/// How each state of `def` is turned, in state index order.
pub(super) fn turns_of(def: &BlockTypeDef) -> Vec<CellTurn> {
    let states = 0..def.state_keys().len();
    states
        .map(|index| turn_of(&state_values(def, index)))
        .collect()
}

/// The tags `tests` name, without their `#`.
pub(super) fn tags_in<'a>(tests: impl IntoIterator<Item = &'a ResponseTest>) -> Vec<&'a str> {
    let named = every_test(tests)
        .into_iter()
        .flat_map(|test| test.names().1);
    named.filter_map(|name| name.strip_prefix('#')).collect()
}

/// What a rule does.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ResponseAction {
    /// The property takes another value, as a press writes it (`interact`'s own actions).
    Change {
        property: String,
        action: InteractAction,
    },
    /// Another block takes its place, with the values of the properties both have (`keeps`, true
    /// when left out).
    TurnInto {
        block: String,
        #[serde(default)]
        keeps: Option<bool>,
    },
    /// The blocks across these sides are told `word`, a full name any pack may listen to.
    Tell {
        word: String,
        #[serde(default)]
        sides: Vec<LocalFace>,
    },
    /// Those who are near see this effect start in the block, as it is once the rule has run:
    /// `pack:name`, of a pack's `assets/particles/`. It is only seen; nothing is by default.
    Particles { effect: String },
    /// Those who are near hear this sound from the block, once the rule has run: `pack:name`, of a pack's
    /// `assets/sounds/`. Nothing else comes of it.
    Sounds { sound: String },
    /// What the block gives when it goes comes out of it (its `drops`, with `by: [changed]`), or what
    /// `table` gives, `pack:name`, a file of `crafting/loot/`. The block goes only if the rule says so too: one
    /// that is picked gives and changes its state.
    Drops {
        #[serde(default)]
        table: Option<String>,
    },
    /// Harms the players who are on the block or in its outline (ADR 0086), or, with `within`, up to so
    /// many blocks from it, 16 at most. `harm`: the kind of harm, `pack:name`, a file of `rules/harms/`;
    /// `amount`: how much it takes, each time the rule runs.
    Harm {
        harm: String,
        #[serde(deserialize_with = "crate::gauges::thousandths")]
        amount: i32,
        #[serde(default)]
        within: u8,
    },
    /// Gives those players a status (ADR 0086), `pack:name`, a file of `rules/statuses/`: for `lasts_s`
    /// seconds, or for as long as its own file says. `within` as for `harm`.
    Give {
        status: String,
        #[serde(default, deserialize_with = "crate::gauges::thousandths_or_none")]
        lasts_s: Option<i32>,
        #[serde(default)]
        within: u8,
    },
    /// Takes a status off those players. `within` as for `harm`.
    End {
        status: String,
        #[serde(default)]
        within: u8,
    },
}

/// What a rule does to the players near its block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResponseBodies {
    /// How far from the block, in blocks; 0: those on it or in its outline.
    pub within: u8,
    pub does: BodyDeed,
}

/// What is done to a player by a block's rule.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BodyDeed {
    /// `amount` in thousandths.
    Harm {
        harm: Arc<str>,
        amount: i32,
    },
    /// For so many milliseconds, or for as long as the status says.
    Give {
        status: Arc<str>,
        lasts_ms: Option<u32>,
    },
    End {
        status: Arc<str>,
    },
}

impl ResponseAction {
    /// What it does to players, when it is of those that do.
    fn to_bodies(&self) -> Option<ResponseBodies> {
        let (within, does) = match self {
            Self::Harm {
                harm,
                amount,
                within,
            } => (
                within,
                BodyDeed::Harm {
                    harm: harm.as_str().into(),
                    amount: *amount,
                },
            ),
            Self::Give {
                status,
                lasts_s,
                within,
            } => (
                within,
                BodyDeed::Give {
                    status: status.as_str().into(),
                    lasts_ms: lasts_s.and_then(|ms| u32::try_from(ms).ok()),
                },
            ),
            Self::End { status, within } => (
                within,
                BodyDeed::End {
                    status: status.as_str().into(),
                },
            ),
            Self::Change { .. }
            | Self::TurnInto { .. }
            | Self::Tell { .. }
            | Self::Particles { .. }
            | Self::Sounds { .. }
            | Self::Drops { .. } => return None,
        };
        Some(ResponseBodies {
            within: *within,
            does,
        })
    }
}

/// What the packs' blocks answer, by type name: server-side data, never in the registry, its
/// snapshot or its hash.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Responds {
    pub types: BTreeMap<String, TypeResponses>,
    /// The tags their tests name.
    pub tags: NamedTags,
}

/// A type's rules as the server reads them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TypeResponses {
    /// How each state is turned, in state index order: its sides are the block's own.
    pub turns: Vec<CellTurn>,
    /// In the file's order.
    pub rules: Vec<ResponseRule>,
}

/// One rule as the server reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResponseRule {
    pub on: Vec<ResponseEvent>,
    /// Whether it answers in each state, in state index order.
    pub states: Vec<bool>,
    /// The tags it names are in [`Responds::tags`].
    pub test: Option<ResponseTest>,
    pub change: ResponseChange,
    /// The words it tells, each to the blocks across these sides (all when none is named).
    pub tells: Vec<(String, Vec<LocalFace>)>,
    /// The effects of particles it starts, `pack:name`.
    pub particles: Vec<String>,
    /// The sounds it starts, `pack:name`.
    pub sounds: Vec<String>,
    /// What comes out of its block, each a table's, `pack:name`, or the block's own.
    pub drops: Vec<Option<String>>,
    /// What it does to the players near, in the file's order.
    pub bodies: Vec<ResponseBodies>,
}

/// What a rule makes of its block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ResponseChange {
    Stays,
    /// The state each state becomes, both by index in the type.
    State(Vec<usize>),
    /// Another block, with the values of the properties both have when it `keeps` them.
    Into {
        block: String,
        keeps: bool,
    },
}

impl Responds {
    /// What the rules do to players, each with the block it is of.
    pub(crate) fn deeds(&self) -> impl Iterator<Item = (&String, &BodyDeed)> {
        self.types.iter().flat_map(|(block, responses)| {
            let bodies = responses.rules.iter().flat_map(|rule| &rule.bodies);
            bodies.map(move |bodies| (block, &bodies.does))
        })
    }

    /// The tables the rules give from, each with the block it is of.
    pub(crate) fn tables(&self) -> impl Iterator<Item = (&String, &String)> {
        self.types.iter().flat_map(|(block, responses)| {
            let tables = responses.rules.iter().flat_map(|rule| &rule.drops);
            tables.flatten().map(move |table| (block, table))
        })
    }

    /// What `blocks`, those of `registry`, answer; `tags`: every tag of the packs.
    pub(in crate::blocks) fn of<'a>(
        blocks: impl Iterator<Item = &'a BlockEntry>,
        registry: &BlockRegistry,
        tags: &BTreeMap<String, BlockTag>,
    ) -> Self {
        let answering: Vec<(&BlockEntry, &[Response])> = blocks
            .filter_map(|block| Some((block, rules_of(block)?)))
            .collect();
        if answering.is_empty() {
            return Self::default();
        }
        let defs = registry.type_defs();
        let defs: BTreeMap<&str, &BlockTypeDef> =
            defs.iter().map(|def| (def.name.as_str(), def)).collect();
        let mut all = Self::default();
        for (block, rules) in answering {
            let Some(def) = defs.get(block.name.as_str()) else {
                continue;
            };
            for test in every_test(rules.iter().filter_map(|rule| rule.test.as_ref())) {
                all.tags.keep(test.names().1, tags);
            }
            let responses = type_responses(block, rules, def);
            all.types.insert(block.name.clone(), responses);
        }
        all
    }
}

/// The rules of `block`, `None` without a `responds`.
fn rules_of(block: &BlockEntry) -> Option<&[Response]> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Responds { rules } => Some(rules.as_slice()),
            _ => None,
        })
}

/// `rules` read for `block`'s type `def`.
fn type_responses(block: &BlockEntry, rules: &[Response], def: &BlockTypeDef) -> TypeResponses {
    let states: Vec<BTreeMap<&str, &str>> = (0..def.state_keys().len())
        .map(|index| state_values(def, index))
        .collect();
    let kinds = all_properties(block);
    let rules = rules
        .iter()
        .map(|rule| ResponseRule {
            on: rule.on.clone(),
            states: states
                .iter()
                .map(|values| {
                    rule.when.iter().all(|(property, accepted)| {
                        values
                            .get(property.as_str())
                            .is_some_and(|value| accepted.0.iter().any(|one| one == value))
                    })
                })
                .collect(),
            test: rule.test.clone(),
            change: change_of(rule, def, &kinds),
            tells: rule
                .actions
                .iter()
                .filter_map(|action| match action {
                    ResponseAction::Tell { word, sides } => Some((word.clone(), sides.clone())),
                    _ => None,
                })
                .collect(),
            particles: rule
                .actions
                .iter()
                .filter_map(|action| match action {
                    ResponseAction::Particles { effect } => Some(effect.clone()),
                    _ => None,
                })
                .collect(),
            sounds: rule
                .actions
                .iter()
                .filter_map(|action| match action {
                    ResponseAction::Sounds { sound } => Some(sound.clone()),
                    _ => None,
                })
                .collect(),
            drops: (rule.actions.iter())
                .filter_map(|action| match action {
                    ResponseAction::Drops { table } => Some(table.clone()),
                    _ => None,
                })
                .collect(),
            bodies: (rule.actions.iter())
                .filter_map(ResponseAction::to_bodies)
                .collect(),
        })
        .collect();
    TypeResponses {
        turns: states.iter().map(turn_of).collect(),
        rules,
    }
}

/// What `rule` makes of each state of `def`, whose properties are of these `kinds`.
fn change_of(
    rule: &Response,
    def: &BlockTypeDef,
    kinds: &BTreeMap<String, PropertyKind>,
) -> ResponseChange {
    let turned = rule.actions.iter().find_map(|action| match action {
        ResponseAction::TurnInto { block, keeps } => Some((block.clone(), keeps.unwrap_or(true))),
        _ => None,
    });
    if let Some((block, keeps)) = turned {
        return ResponseChange::Into { block, keeps };
    }
    let next = next_states(&rule.actions, def, kinds);
    if next.iter().copied().eq(0..next.len()) {
        ResponseChange::Stays
    } else {
        ResponseChange::State(next)
    }
}

/// What the `change`s among `actions`, made together, make of each state of `def`, whose properties
/// are of these `kinds`.
pub(super) fn next_states<'a>(
    actions: impl IntoIterator<Item = &'a ResponseAction>,
    def: &BlockTypeDef,
    kinds: &BTreeMap<String, PropertyKind>,
) -> Vec<usize> {
    let mut next: Vec<usize> = (0..def.state_keys().len()).collect();
    for action in actions {
        let ResponseAction::Change { property, action } = action else {
            continue;
        };
        let mut known = def.properties.iter().enumerate();
        let known = known.find(|(_, one)| one.name == *property);
        let (Some((at, one)), Some(kind)) = (known, kinds.get(property)) else {
            continue;
        };
        // What is wrong with the action is `problems`'.
        let written = next_values(property, action, kind, &one.values, &mut Vec::new());
        // The last property is the fastest (`state_values`).
        let after = def.properties.iter().skip(at + 1);
        let stride: usize = after.map(|one| one.values.len().max(1)).product();
        for state in &mut next {
            let value = *state / stride % one.values.len().max(1);
            if let Some(&Some(to)) = written.get(value) {
                *state = *state - value * stride + usize::from(to) * stride;
            }
        }
    }
    next
}

#[cfg(test)]
mod tests;
