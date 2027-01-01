//! Looks up the items that the improvements of a set of packs are on, once the tags of items are read, and which of
//! them are never on one stack (ADR 0107).

use std::collections::{BTreeMap, BTreeSet};

use crate::blocks::LoadedPacks;
use crate::improvements::{Improvement, ImprovementTable};
use crate::items::{ItemTags, named};
use crate::{ContentError, LoadError};

/// Gives the items of `loaded` the table of the improvements its rules hold. Every error is collected.
pub fn settle_improvements(loaded: &mut LoadedPacks, tags: &ItemTags) -> Result<(), LoadError> {
    let mut errors = Vec::new();
    let rules = &loaded.rules.improvements;
    let numbers: BTreeMap<&str, u16> = (rules.iter().map(|(name, _)| name)).zip(0..).collect();
    // Each pair both ways, whichever of the two says it.
    let mut apart: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    let mut part = |one: u16, other: u16| {
        apart.entry(one).or_default().insert(other);
        apart.entry(other).or_default().insert(one);
    };
    let mut groups: BTreeMap<&str, Vec<u16>> = BTreeMap::new();
    for ((name, rules), number) in rules.iter().zip(0..) {
        for other in &rules.excludes {
            match numbers.get(other.as_str()) {
                Some(&other) if other == number => {
                    errors.push(wrong(name, "it excludes itself".to_owned()));
                }
                Some(&other) => part(number, other),
                None => {
                    let message = format!("no loaded pack has the improvement `{other}`");
                    errors.push(wrong(name, message));
                }
            }
        }
        if let Some(group) = &rules.group {
            let of_group = groups.entry(group).or_default();
            for &other in &*of_group {
                part(number, other);
            }
            of_group.push(number);
        }
    }
    let mut all = Vec::new();
    for ((name, rules), number) in rules.iter().zip(0..) {
        let pack = name.split_once(':').map_or("", |(pack, _)| pack);
        let (on, problems) = named(&rules.on, loaded.manifest(pack), &loaded.items, tags);
        errors.extend(problems.into_iter().map(|problem| wrong(name, problem)));
        all.push(Improvement {
            name: name.to_owned(),
            levels: rules.levels,
            on: on.into_iter().collect(),
            excludes: (apart.remove(&number).into_iter().flatten()).collect(),
        });
    }
    if errors.is_empty() {
        match ImprovementTable::new(all, loaded.items.len()) {
            Ok(table) => loaded.items.set_improvements(table),
            Err(message) => errors.push(ContentError::Improvement {
                at: "improvements".to_owned(),
                message,
            }),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn wrong(name: &str, message: String) -> ContentError {
    let (pack, stem) = name.split_once(':').unwrap_or(("", name));
    ContentError::Improvement {
        at: format!("{pack}/rules/improvements/{stem}.ron"),
        message,
    }
}
