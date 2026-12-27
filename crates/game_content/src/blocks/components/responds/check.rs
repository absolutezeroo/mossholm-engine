//! What is wrong with a block's `responds` on its own: its events, tests, actions and waits.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::{PART, is_valid_name};

use super::{
    MAX_BODY_REACH, MAX_EFFECT_NAME_BYTES, MAX_NEAR, MAX_NEAR_CELLS, MAX_RESPONSE_ACTIONS,
    MAX_RESPONSE_NAMES, MAX_RESPONSE_TEST_DEPTH, MAX_RESPONSE_TESTS, MAX_RESPONSES, MAX_WORD_BYTES,
    Response, ResponseAction, ResponseEvent, ResponseTest, SKY_OPEN_CELLS, every_test,
};
use crate::blocks::BlockEntry;
use crate::blocks::components::interact::{
    InteractAction, MAX_REVERT_MS, MIN_REVERT_MS, next_values,
};
use crate::blocks::components::multi_cell::cells_of;
use crate::blocks::components::pushes::EXTENDED;
use crate::blocks::components::{
    Component, Condition, Named, all_defaults, all_properties, type_holds_fluid,
};
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::LocalFace;
use crate::statuses::MAX_STATUS_MS;

/// What is wrong with a `responds` of `block`, but for the blocks it names ([`name_problems`](super::name_problems)) and
/// the tags (the tag readers'). Each names its rule, counted from 1.
pub(in crate::blocks::components) fn problems(
    block: &BlockEntry,
    component: &Component,
) -> Vec<String> {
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
pub(in crate::blocks::components) struct Asked<'a> {
    block: &'a BlockEntry,
    kinds: BTreeMap<String, PropertyKind>,
    /// The values of its default state that its file or its traits name.
    defaults: BTreeMap<String, String>,
}

impl<'a> Asked<'a> {
    pub(in crate::blocks::components) fn of(block: &'a BlockEntry) -> Self {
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
                ResponseEvent::Beside { sides } | ResponseEvent::SignalBeside { sides } => {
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
    pub(in crate::blocks::components) fn state_problems(
        &self,
        field: &str,
        when: &BTreeMap<String, Condition>,
    ) -> Vec<String> {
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
                ResponseAction::Particles { effect } => {
                    problems.extend(shown_problem("particles", effect));
                }
                ResponseAction::Sounds { sound } => {
                    problems.extend(shown_problem("sounds", sound));
                }
                ResponseAction::Drops { table } => {
                    let named = table.iter();
                    problems.extend(named.filter_map(|table| shown_problem("drops", table)));
                }
                ResponseAction::Harm { .. }
                | ResponseAction::Give { .. }
                | ResponseAction::End { .. } => problems.extend(body_problems(action)),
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
    pub(in crate::blocks::components) fn change_problems(
        &self,
        property: &str,
        action: &InteractAction,
    ) -> Vec<String> {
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

pub(in crate::blocks::components) fn side_problems(
    field: &str,
    sides: &[LocalFace],
) -> Vec<String> {
    let twice = sides
        .iter()
        .enumerate()
        .filter(|&(at, side)| sides.iter().take(at).any(|before| before == side));
    twice
        .map(|(_, side)| format!("`{field}` names `{}` twice", side.name()))
        .collect()
}

/// What is wrong with the name of an effect, of a sound or of a table: whether a pack has the first two is
/// known to the clients alone, whose looks they are, and the third once the tables are read.
fn shown_problem(field: &str, name: &str) -> Option<String> {
    let whole = is_valid_name(name) && name.len() <= MAX_EFFECT_NAME_BYTES;
    (!whole).then(|| {
        format!("`{field}` names `{name}`: `pack:name`, at most {MAX_EFFECT_NAME_BYTES} bytes")
    })
}

/// What is wrong by itself with an action that does something to players: whether a pack has the harm or
/// the status it names is known once those are read.
fn body_problems(action: &ResponseAction) -> Vec<String> {
    let mut problems = Vec::new();
    let (what, name, within) = match action {
        ResponseAction::Harm {
            harm,
            amount,
            within,
        } => {
            if *amount <= 0 {
                problems.push("an `amount` harms from 0.001 up".to_owned());
            }
            ("harm", harm, *within)
        }
        ResponseAction::Give {
            status,
            lasts_s,
            within,
        } => {
            if lasts_s.is_some_and(|ms| !(1..=MAX_STATUS_MS).contains(&ms)) {
                problems.push(format!(
                    "`lasts_s` is from 0.001 to {}",
                    MAX_STATUS_MS / 1000
                ));
            }
            ("status", status, *within)
        }
        ResponseAction::End { status, within } => ("status", status, *within),
        _ => return problems,
    };
    if !is_valid_name(name) {
        problems.push(format!("`{name}` is no name of a {what}, `pack:name`"));
    }
    if within > MAX_BODY_REACH {
        problems.push(format!(
            "`within: {within}` is not from 0 to {MAX_BODY_REACH}"
        ));
    }
    problems
}

fn word_problem(word: &str) -> Option<String> {
    (!is_valid_name(word) || word.len() > MAX_WORD_BYTES).then(|| {
        format!("`word: \"{word}\"` is no full name (`ns:word`, {MAX_WORD_BYTES} bytes at most)")
    })
}

/// What is wrong with the `tests` that `field` makes of `block`, all together: a rule makes one, with
/// others in it. `None`: of another block, whichever stands there, which fills one cell.
pub(in crate::blocks::components) fn test_problems<'a>(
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

/// What is wrong with the block `action` turns `block` into, if it does.
pub(super) fn turned_problem<'a>(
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
pub(in crate::blocks::components) fn no_place(other: Option<Named<'_>>) -> Option<&'static str> {
    match other {
        None => Some("which is no block of the packs"),
        Some(other) if other.fluid => Some("a fluid, which lies in a layer of its own"),
        Some(other) if cells_of(other.block).is_some() => {
            Some("a block of several cells, and this one fills one")
        }
        Some(_) => None,
    }
}
