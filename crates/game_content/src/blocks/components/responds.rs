//! Blocks that answer what happens to them (ADR 0058): the `responds` component, a list of rules.
//! Each names events of the block, the states it answers in, a test of what is around it, and what
//! it does; every part is one of a closed list. Checked here and read as the server's own data
//! ([`TypeResponses`]): the server alone runs a rule, and clients see the blocks change.
//!
//! One event runs one rule, the first of the file that answers it, so what a rule makes of each
//! state is known when the pack loads.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockRegistry, BlockTypeDef, CellTurn, PART, is_valid_name};
use serde::Deserialize;

use super::interact::{InteractAction, MAX_REVERT_MS, MIN_REVERT_MS, next_values};
use super::multi_cell::cells_of;
use super::pushes::EXTENDED;
use super::{
    Component, Condition, Named, all_defaults, all_properties, state_values, type_holds_fluid,
};
use crate::ContentError;
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::{LocalFace, turn_of};
use crate::blocks::{BlockEntry, BlockTag, NamedTags};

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
/// The most bytes of a word blocks tell each other.
pub const MAX_WORD_BYTES: usize = 64;

/// One rule of a `responds`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    /// What it answers, one of them.
    pub on: Vec<ResponseEvent>,
    /// The states it answers in, as a permutation says them; empty: every one.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    #[serde(default, rename = "if")]
    pub test: Option<ResponseTest>,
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
    let count = def.state_keys().len();
    let mut next: Vec<usize> = (0..count).collect();
    for action in &rule.actions {
        let (property, action) = match action {
            ResponseAction::TurnInto { block, keeps } => {
                return ResponseChange::Into {
                    block: block.clone(),
                    keeps: keeps.unwrap_or(true),
                };
            }
            ResponseAction::Change { property, action } => (property, action),
            ResponseAction::Tell { .. } => continue,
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
    if next.iter().copied().eq(0..count) {
        ResponseChange::Stays
    } else {
        ResponseChange::State(next)
    }
}

/// What is wrong with a `responds` of `block`, but for the blocks it names ([`name_problems`]) and
/// the tags (the tag readers'). Each names its rule, counted from 1.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Component::Responds { rules } = component else {
        return Vec::new();
    };
    if rules.is_empty() {
        return vec!["`rules` is empty: it answers nothing".to_owned()];
    }
    if rules.len() > MAX_RESPONSES {
        return vec![format!(
            "{} rules: a block has {MAX_RESPONSES} at most",
            rules.len()
        )];
    }
    let asked = Asked::of(block);
    let mut problems = Vec::new();
    for (at, rule) in rules.iter().enumerate() {
        let found = [
            asked.event_problems(rule),
            asked.state_problems("when", &rule.when),
            test_problems(Some(block), "if", &rule.test),
            asked.action_problems(&rule.actions),
            asked.idle_problem(rule).into_iter().collect(),
        ];
        problems.extend(
            found
                .into_iter()
                .flatten()
                .map(|problem| format!("rule {}: {problem}", at + 1)),
        );
    }
    problems.extend(asked.wait_problems(rules));
    problems
}

/// What the rules of a block are checked against.
struct Asked<'a> {
    block: &'a BlockEntry,
    kinds: BTreeMap<String, PropertyKind>,
    /// The values of its default state that its file or its traits name.
    defaults: BTreeMap<String, String>,
}

impl<'a> Asked<'a> {
    fn of(block: &'a BlockEntry) -> Self {
        Self {
            block,
            kinds: all_properties(block),
            defaults: all_defaults(block),
        }
    }

    fn has(&self, name: &str) -> bool {
        let mut components = self.block.components.iter();
        components.any(|placed| placed.component.name() == name)
    }

    /// Whether a rule for the states of `when` answers in one the block is placed in: its default
    /// one, turned and joined as it may be.
    fn at_rest(&self, when: &BTreeMap<String, Condition>) -> bool {
        let own =
            |property: &str| property == EXTENDED || self.block.properties.contains_key(property);
        let mut when = when.iter().filter(|(property, _)| own(property));
        when.all(|(property, accepted)| {
            let first = || self.kinds.get(property)?.values().into_iter().next();
            let value = self.defaults.get(property).cloned().or_else(first);
            value.is_some_and(|value| accepted.0.contains(&value))
        })
    }

    fn event_problems(&self, rule: &Response) -> Vec<String> {
        let mut problems = Vec::new();
        if rule.on.is_empty() {
            problems.push("`on` is empty: it would never run".to_owned());
        }
        for (at, event) in rule.on.iter().enumerate() {
            if rule.on.iter().take(at).any(|before| before == event) {
                problems.push("`on` names an event twice".to_owned());
            }
            match event {
                ResponseEvent::Pressed if !self.has("interact") && !self.has("swing") => {
                    problems.push(
                        "`pressed` on a block no press changes: it needs `interact` or `swing`"
                            .to_owned(),
                    );
                }
                ResponseEvent::FluidChanged if !type_holds_fluid(self.block) => {
                    problems.push(
                        "`fluid_changed` on a block no fluid shares the cell of: it needs \
                         `holds_fluid`"
                            .to_owned(),
                    );
                }
                ResponseEvent::Beside { sides } => {
                    problems.extend(side_problems("sides", sides));
                }
                ResponseEvent::Told { word, from } => {
                    problems.extend(word_problem(word));
                    problems.extend(side_problems("from", from));
                }
                ResponseEvent::After { ms } if !(MIN_REVERT_MS..=MAX_REVERT_MS).contains(ms) => {
                    problems.push(format!(
                        "`ms: {ms}` is not from {MIN_REVERT_MS} to {MAX_REVERT_MS}"
                    ));
                }
                ResponseEvent::After { .. } if self.at_rest(&rule.when) => {
                    // INV-30: the world is made of blocks at rest.
                    problems.push(
                        "`after` in the block's default state: a block at rest waits for \
                         nothing, name another state in `when`"
                            .to_owned(),
                    );
                }
                _ => {}
            }
        }
        problems
    }

    /// What is wrong with the states `when` names of the block.
    fn state_problems(&self, field: &str, when: &BTreeMap<String, Condition>) -> Vec<String> {
        let mut problems = Vec::new();
        for (property, accepted) in when {
            let Some(kind) = self.kinds.get(property) else {
                problems.push(format!("`{field}`: the block has no property `{property}`"));
                continue;
            };
            if property == PART {
                problems.push(format!(
                    "`{field}` names `{PART}`: a block of several cells answers as one"
                ));
                continue;
            }
            if accepted.0.is_empty() {
                problems.push(format!("`{field}`: `{property}` lists no value"));
            }
            let known = kind.values();
            for value in accepted.0.iter().filter(|value| !known.contains(value)) {
                problems.push(format!(
                    "`{field}`: `{value}` is not a value of `{property}`"
                ));
            }
        }
        problems
    }

    fn action_problems(&self, actions: &[ResponseAction]) -> Vec<String> {
        let mut problems = Vec::new();
        if actions.is_empty() {
            problems.push("`do` is empty: it would do nothing".to_owned());
        }
        if actions.len() > MAX_RESPONSE_ACTIONS {
            problems.push(format!(
                "{} actions: a rule runs {MAX_RESPONSE_ACTIONS} at most",
                actions.len()
            ));
        }
        let mut changed: BTreeSet<&str> = BTreeSet::new();
        let mut turned = 0;
        for action in actions {
            match action {
                ResponseAction::Change { property, action } => {
                    if !changed.insert(property) {
                        problems.push(format!("it changes `{property}` twice"));
                    }
                    problems.extend(self.change_problems(property, action));
                }
                ResponseAction::TurnInto { .. } => turned += 1,
                ResponseAction::Tell { word, sides } => {
                    problems.extend(word_problem(word));
                    problems.extend(side_problems("sides", sides));
                }
            }
        }
        if turned > 1 || (turned == 1 && !changed.is_empty()) {
            problems.push(
                "`turn_into` beside another change of the block: one thing takes its place"
                    .to_owned(),
            );
        }
        if turned > 0 && cells_of(self.block).is_some() {
            problems.push("`turn_into` on a block of several cells: it fills them".to_owned());
        }
        problems
    }

    /// What is wrong with a `change` of `property`: one its file declares, or the way it faces.
    fn change_problems(&self, property: &str, action: &InteractAction) -> Vec<String> {
        let faces = ["facing", "rotation", "axis"].contains(&property);
        let kind = self.kinds.get(property);
        let Some(kind) = kind.filter(|_| faces || self.block.properties.contains_key(property))
        else {
            return vec![format!(
                "`change` names `{property}`, which is no property declared in `properties`"
            )];
        };
        if faces && cells_of(self.block).is_some() {
            return vec![format!(
                "`change` of `{property}` on a block of several cells: its parts would move"
            )];
        }
        if faces && self.has("pushes") {
            return vec![format!(
                "`change` of `{property}` on a block that pushes: what it holds out would stay"
            )];
        }
        let mut problems = Vec::new();
        next_values(property, action, kind, &kind.values(), &mut problems);
        problems
    }

    /// A rule that only changes what is already so in every state it answers in: it does nothing,
    /// and keeps the rules after it from running.
    fn idle_problem(&self, rule: &Response) -> Option<String> {
        let idle = |action: &ResponseAction| {
            let ResponseAction::Change { property, action } = action else {
                return false;
            };
            let Some(kind) = self.kinds.get(property) else {
                return false;
            };
            let values = kind.values();
            let mut wrong = Vec::new();
            let next = next_values(property, action, kind, &values, &mut wrong);
            let answers = |value: &String| {
                let accepted = rule.when.get(property);
                accepted.is_none_or(|accepted| accepted.0.contains(value))
            };
            let mut answering = values.iter().zip(&next).filter(|(value, _)| answers(value));
            // What is wrong with it is told once.
            wrong.is_empty() && answering.all(|(_, next)| next.is_none())
        };
        (!rule.actions.is_empty() && rule.actions.iter().all(idle))
            .then(|| "it changes nothing in the states it answers in".to_owned())
    }

    /// What is wrong with the `after` of `rules` taken together: a cell waits for one thing.
    fn wait_problems(&self, rules: &[Response]) -> Vec<String> {
        let waits: Vec<(usize, &Response, u32)> = (1..)
            .zip(rules)
            .flat_map(|(at, rule)| {
                rule.on.iter().filter_map(move |event| match event {
                    ResponseEvent::After { ms } => Some((at, rule, *ms)),
                    _ => None,
                })
            })
            .collect();
        let mut problems = Vec::new();
        let reverts = self.block.components.iter().any(|placed| {
            matches!(
                placed.component,
                Component::Interact {
                    revert: Some(_),
                    ..
                }
            )
        });
        if reverts && !waits.is_empty() {
            problems.push(
                "`after` on a block whose `interact` has a `revert`: write both as rules"
                    .to_owned(),
            );
        }
        for (index, (at, rule, ms)) in waits.iter().enumerate() {
            let other = waits
                .iter()
                .take(index)
                .find(|(_, earlier, before)| before != ms && overlap(&earlier.when, &rule.when));
            if let Some((before, ..)) = other {
                problems.push(format!(
                    "rules {before} and {at} wait for two different times in one state"
                ));
            }
        }
        problems
    }
}

/// Whether some state has the values of both `one` and `other`.
fn overlap(one: &BTreeMap<String, Condition>, other: &BTreeMap<String, Condition>) -> bool {
    one.iter().all(|(property, accepted)| {
        other
            .get(property)
            .is_none_or(|also| accepted.0.iter().any(|value| also.0.contains(value)))
    })
}

fn side_problems(field: &str, sides: &[LocalFace]) -> Vec<String> {
    let twice = sides
        .iter()
        .enumerate()
        .filter(|&(at, side)| sides.iter().take(at).any(|before| before == side));
    twice
        .map(|(_, side)| format!("`{field}` names `{}` twice", side.name()))
        .collect()
}

fn word_problem(word: &str) -> Option<String> {
    (!is_valid_name(word) || word.len() > MAX_WORD_BYTES).then(|| {
        format!("`word: \"{word}\"` is no full name (`ns:word`, {MAX_WORD_BYTES} bytes at most)")
    })
}

/// What is wrong with the `tests` that `field` makes of `block`, all together: a rule makes one, with
/// others in it. `None`: of another block, whichever stands there, which fills one cell.
pub(super) fn test_problems<'a>(
    block: Option<&BlockEntry>,
    field: &str,
    tests: impl IntoIterator<Item = &'a ResponseTest>,
) -> Vec<String> {
    let tests: Vec<&ResponseTest> = tests.into_iter().collect();
    let every = every_test(tests.iter().copied());
    let depth = tests.iter().map(|test| test.depth()).max().unwrap_or(0);
    if every.len() > MAX_RESPONSE_TESTS || depth > MAX_RESPONSE_TEST_DEPTH {
        return vec![format!(
            "`{field}` makes {} tests, {depth} deep: {MAX_RESPONSE_TESTS} at most, \
             {MAX_RESPONSE_TEST_DEPTH} deep",
            every.len(),
        )];
    }
    let mut problems = Vec::new();
    let looked: usize = tests.iter().map(|test| test.reads()).sum();
    if looked > MAX_NEAR_CELLS {
        problems.push(format!(
            "`{field}` looks at {looked} cells with `near` and `sky_open` ({SKY_OPEN_CELLS} each): \
             {MAX_NEAR_CELLS} at most"
        ));
    }
    for test in every {
        let (field, names) = test.names();
        if names.len() > MAX_RESPONSE_NAMES {
            problems.push(format!(
                "`{field}` lists {} names: {MAX_RESPONSE_NAMES} at most (a tag names many blocks)",
                names.len()
            ));
        }
        for (at, name) in names.iter().enumerate() {
            if names.iter().take(at).any(|before| before == name) {
                problems.push(format!("`{field}` lists `{name}` twice"));
            }
        }
        if let Some((own, when)) = test.asks() {
            if names.is_empty() {
                problems.push(format!("`{own}` names no block"));
            }
            for (property, accepted) in when {
                if accepted.0.is_empty() {
                    problems.push(format!("`{own}`: `{property}` lists no value"));
                }
            }
        }
        match test {
            ResponseTest::Beside {
                sides, at_least, ..
            } => {
                problems.extend(side_problems("sides", sides));
                // Those of each of its cells.
                let cells = 1 + block.and_then(cells_of).map_or(0, <[_]>::len);
                let asked = cells * if sides.is_empty() { 6 } else { sides.len() };
                if let Some(least) = at_least
                    && !(1..=asked).contains(&usize::from(*least))
                {
                    problems.push(format!("`at_least: {least}` is not from 1 to {asked}"));
                }
            }
            ResponseTest::Near {
                within,
                up,
                down,
                at_least,
                ..
            } => {
                if !(1..=MAX_NEAR).contains(within) {
                    problems.push(format!("`within: {within}` is not from 1 to {MAX_NEAR}"));
                }
                for (name, far) in [("up", up), ("down", down)] {
                    if *far > MAX_NEAR {
                        problems.push(format!("`{name}: {far}` is past {MAX_NEAR}"));
                    }
                }
                if let Some(least) = at_least
                    && !(1..=test.cells()).contains(&usize::from(*least))
                {
                    problems.push(format!(
                        "`at_least: {least}` is not from 1 to {}",
                        test.cells()
                    ));
                }
            }
            ResponseTest::Filled { .. } if block.is_some_and(|one| !type_holds_fluid(one)) => {
                problems.push(
                    "`filled` on a block no fluid shares the cell of: it needs `holds_fluid`"
                        .to_owned(),
                );
            }
            ResponseTest::Chance { percent } if !(1..=99).contains(percent) => {
                problems.push(format!("`percent: {percent}` is not from 1 to 99"));
            }
            ResponseTest::All(tests) | ResponseTest::Any(tests) if tests.is_empty() => {
                problems.push("`all` or `any` of nothing".to_owned());
            }
            _ => {}
        }
    }
    problems
}

/// What is wrong with the blocks a `responds` of `block` names, once every pack is loaded (`known`
/// answers what a name is, `None` for no block; `tags`: what the members of each have): a pack may
/// name another's.
pub(in crate::blocks) fn name_problems<'a>(
    block: &BlockEntry,
    known: impl Fn(&str) -> Option<Named<'a>>,
    tags: &TagValues<'_>,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    for placed in &block.components {
        let Component::Responds { rules } = &placed.component else {
            continue;
        };
        for (at, rule) in (1..).zip(rules) {
            let found = every_test(&rule.test)
                .into_iter()
                .flat_map(|test| test_name_problems(test, &known, tags))
                .chain(
                    rule.actions
                        .iter()
                        .filter_map(|action| turned_problem(block, action, &known)),
                );
            errors.extend(found.map(|problem| ContentError::Component {
                file: block.file.clone(),
                line: placed.line,
                col: placed.col,
                at: "responds".to_owned(),
                message: format!("rule {at}: {problem}"),
            }));
        }
    }
    errors
}

/// What the blocks of each tag that has some have, all together: the values of each property. Read
/// once for every rule that names the tag.
pub(in crate::blocks) struct TagValues<'a>(BTreeMap<&'a str, BTreeMap<String, BTreeSet<String>>>);

impl<'a> TagValues<'a> {
    pub(in crate::blocks) fn of<'b>(
        tags: &'a BTreeMap<String, BlockTag>,
        known: impl Fn(&str) -> Option<Named<'b>>,
    ) -> Self {
        let values = |tag: &BlockTag| {
            let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for named in tag.members.iter().filter_map(|member| known(member)) {
                for (property, kind) in all_properties(named.block) {
                    all.entry(property).or_default().extend(kind.values());
                }
            }
            all
        };
        let filled = tags.iter().filter(|(_, tag)| !tag.members.is_empty());
        Self(filled.map(|(id, tag)| (id.as_str(), values(tag))).collect())
    }
}

/// What is wrong with the blocks `test` itself names. A member of a tag may lack a property of
/// `when` (it never answers), but not all of them: that is a slip of the pen.
pub(super) fn test_name_problems<'a>(
    test: &ResponseTest,
    known: impl Fn(&str) -> Option<Named<'a>>,
    tags: &TagValues<'_>,
) -> Vec<String> {
    let (field, names) = test.names();
    let mut problems = Vec::new();
    for name in names {
        if let Some(tag) = name.strip_prefix('#') {
            let (Some((own, when)), Some(values)) = (test.asks(), tags.0.get(tag)) else {
                continue;
            };
            for (property, accepted) in when {
                let values = values.get(property);
                let has = |value| values.is_some_and(|values| values.contains(value));
                if !accepted.0.iter().any(has) {
                    problems.push(format!(
                        "`{own}`: no block of `{name}` has a `{property}` of these values"
                    ));
                }
            }
            continue;
        }
        let Some(named) = known(name) else {
            problems.push(format!(
                "`{field}` names `{name}`, which is no block of the packs"
            ));
            continue;
        };
        if matches!(test, ResponseTest::Filled { .. }) && !named.fluid {
            problems.push(format!("`by` names `{name}`, which is no fluid"));
        }
        if let Some((own, when)) = test.asks() {
            let kinds = all_properties(named.block);
            for (property, accepted) in when {
                let values = kinds.get(property).map(PropertyKind::values);
                let has =
                    |value: &String| values.as_ref().is_some_and(|values| values.contains(value));
                if !accepted.0.iter().any(has) {
                    problems.push(format!(
                        "`{own}`: `{name}` has no `{property}` of these values"
                    ));
                }
            }
        }
    }
    problems
}

/// What is wrong with the block `action` turns `block` into, if it does.
fn turned_problem<'a>(
    block: &BlockEntry,
    action: &ResponseAction,
    known: impl Fn(&str) -> Option<Named<'a>>,
) -> Option<String> {
    let ResponseAction::TurnInto { block: name, .. } = action else {
        return None;
    };
    let why = if *name == block.name {
        "the block itself: `change` its properties"
    } else {
        no_place(known(name))?
    };
    Some(format!("`turn_into` names `{name}`, {why}"))
}

/// Why `other` cannot take the place of a block of one cell, if it cannot.
pub(super) fn no_place(other: Option<Named<'_>>) -> Option<&'static str> {
    match other {
        None => Some("which is no block of the packs"),
        Some(other) if other.fluid => Some("a fluid, which lies in a layer of its own"),
        Some(other) if cells_of(other.block).is_some() => {
            Some("a block of several cells, and this one fills one")
        }
        Some(_) => None,
    }
}

/// The tags `component` names, without their `#`.
pub(in crate::blocks) fn tags_of(component: &Component) -> Vec<&str> {
    let Component::Responds { rules } = component else {
        return Vec::new();
    };
    tags_in(rules.iter().filter_map(|rule| rule.test.as_ref()))
}

#[cfg(test)]
mod tests;
