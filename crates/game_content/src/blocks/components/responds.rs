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
use super::{Component, Condition, Named, all_defaults, all_properties, state_values};
use crate::ContentError;
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::{LocalFace, turn_of};
use crate::blocks::{BlockEntry, BlockTag};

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

/// What a rule asks of the world before it runs.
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
            Self::Beside { .. } | Self::Filled { .. } | Self::Occupied | Self::Chance { .. } => &[],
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
    fn names(&self) -> (&'static str, &[String]) {
        match self {
            Self::Beside { blocks, .. } => ("blocks", blocks),
            Self::Filled { by } => ("by", by),
            _ => ("", &[]),
        }
    }

    /// The same with the members of each tag in its place; a tag there is not has none.
    fn resolved(&self, tags: &BTreeMap<String, BlockTag>) -> Self {
        let members = |names: &[String]| {
            let mut all = BTreeSet::new();
            for name in names {
                match name.strip_prefix('#') {
                    Some(tag) => all.extend(
                        tags.get(tag)
                            .into_iter()
                            .flat_map(|tag| &tag.members)
                            .cloned(),
                    ),
                    None => {
                        all.insert(name.clone());
                    }
                }
            }
            all.into_iter().collect()
        };
        let each = |tests: &[Self]| tests.iter().map(|test| test.resolved(tags)).collect();
        match self {
            Self::Beside {
                blocks,
                when,
                sides,
                at_least,
            } => Self::Beside {
                blocks: members(blocks),
                when: when.clone(),
                sides: sides.clone(),
                at_least: *at_least,
            },
            Self::Filled { by } => Self::Filled { by: members(by) },
            Self::Occupied => Self::Occupied,
            Self::Chance { percent } => Self::Chance { percent: *percent },
            Self::All(tests) => Self::All(each(tests)),
            Self::Any(tests) => Self::Any(each(tests)),
            Self::Not(test) => Self::Not(Box::new(test.resolved(tags))),
        }
    }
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
    /// With the members of a tag in its place.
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
        let types = answering
            .into_iter()
            .filter_map(|(block, rules)| {
                let def = defs.get(block.name.as_str())?;
                Some((block.name.clone(), type_responses(block, rules, def, tags)))
            })
            .collect();
        Self { types }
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
fn type_responses(
    block: &BlockEntry,
    rules: &[Response],
    def: &BlockTypeDef,
    tags: &BTreeMap<String, BlockTag>,
) -> TypeResponses {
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
            test: rule.test.as_ref().map(|test| test.resolved(tags)),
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
            rule.test.as_ref().map_or_else(Vec::new, test_problems),
            asked.action_problems(&rule.actions),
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

    /// Whether a rule for the states of `when` answers in the block's default one.
    fn at_rest(&self, when: &BTreeMap<String, Condition>) -> bool {
        when.iter().all(|(property, accepted)| {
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
        let mut problems = Vec::new();
        next_values(property, action, kind, &kind.values(), &mut problems);
        problems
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

/// What is wrong with the test of a rule.
fn test_problems(test: &ResponseTest) -> Vec<String> {
    let every = test.every();
    if every.len() > MAX_RESPONSE_TESTS || test.depth() > MAX_RESPONSE_TEST_DEPTH {
        return vec![format!(
            "`if` makes {} tests, {} deep: {MAX_RESPONSE_TESTS} at most, \
             {MAX_RESPONSE_TEST_DEPTH} deep",
            every.len(),
            test.depth()
        )];
    }
    let mut problems = Vec::new();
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
        match test {
            ResponseTest::Beside {
                blocks,
                when,
                sides,
                at_least,
            } => {
                if blocks.is_empty() {
                    problems.push("`beside` names no block".to_owned());
                }
                for (property, accepted) in when {
                    if accepted.0.is_empty() {
                        problems.push(format!("`beside`: `{property}` lists no value"));
                    }
                }
                problems.extend(side_problems("sides", sides));
                let asked = if sides.is_empty() { 6 } else { sides.len() };
                if let Some(least) = at_least
                    && !(1..=asked).contains(&usize::from(*least))
                {
                    problems.push(format!("`at_least: {least}` is not from 1 to {asked}"));
                }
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
/// answers what a name is, `None` for no block): a pack may name another's.
pub(in crate::blocks) fn name_problems<'a>(
    block: &BlockEntry,
    known: impl Fn(&str) -> Option<Named<'a>>,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    for placed in &block.components {
        let Component::Responds { rules } = &placed.component else {
            continue;
        };
        for (at, rule) in (1..).zip(rules) {
            let tests = rule
                .test
                .as_ref()
                .map_or_else(Vec::new, ResponseTest::every);
            let found = tests
                .into_iter()
                .flat_map(|test| test_name_problems(test, &known))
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

/// What is wrong with the blocks `test` itself names (a tag's members are not looked at: one
/// without a property of `when` never answers).
fn test_name_problems<'a>(
    test: &ResponseTest,
    known: impl Fn(&str) -> Option<Named<'a>>,
) -> Vec<String> {
    let (field, names) = test.names();
    let mut problems = Vec::new();
    for name in names.iter().filter(|name| !name.starts_with('#')) {
        let Some(named) = known(name) else {
            problems.push(format!(
                "`{field}` names `{name}`, which is no block of the packs"
            ));
            continue;
        };
        match test {
            ResponseTest::Filled { .. } if !named.fluid => {
                problems.push(format!("`by` names `{name}`, which is no fluid"));
            }
            ResponseTest::Beside { when, .. } => {
                let kinds = all_properties(named.block);
                for (property, accepted) in when {
                    let values = kinds.get(property).map(PropertyKind::values);
                    let has = |value: &String| {
                        values.as_ref().is_some_and(|values| values.contains(value))
                    };
                    if !accepted.0.iter().any(has) {
                        problems.push(format!(
                            "`beside`: `{name}` has no `{property}` of these values"
                        ));
                    }
                }
            }
            _ => {}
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
    let why = match known(name) {
        None => "which is no block of the packs",
        Some(_) if *name == block.name => "the block itself: `change` its properties",
        Some(other) if other.fluid => "a fluid, which lies in a layer of its own",
        Some(other) if cells_of(other.block).is_some() => {
            "a block of several cells, and this one fills one"
        }
        Some(_) => return None,
    };
    Some(format!("`turn_into` names `{name}`, {why}"))
}

/// The tags `component` names, without their `#`.
pub(in crate::blocks) fn tags_of(component: &Component) -> Vec<&str> {
    let Component::Responds { rules } = component else {
        return Vec::new();
    };
    rules
        .iter()
        .filter_map(|rule| rule.test.as_ref())
        .flat_map(ResponseTest::every)
        .flat_map(|test| test.names().1)
        .filter_map(|name| name.strip_prefix('#'))
        .collect()
}

#[cfg(test)]
mod tests;
