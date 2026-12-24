//! What is wrong with the names `responds` gives, once every pack is loaded, and the tags it reads.

use std::collections::{BTreeMap, BTreeSet};

use super::check::turned_problem;
use super::{ResponseTest, every_test, tags_in};
use crate::ContentError;
use crate::blocks::components::{Component, Named, all_properties};
use crate::blocks::properties::PropertyKind;
use crate::blocks::{BlockEntry, BlockTag};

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
pub(in crate::blocks::components) fn test_name_problems<'a>(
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

/// The tags `component` names, without their `#`.
pub(in crate::blocks) fn tags_of(component: &Component) -> Vec<&str> {
    let Component::Responds { rules } = component else {
        return Vec::new();
    };
    tags_in(rules.iter().filter_map(|rule| rule.test.as_ref()))
}
