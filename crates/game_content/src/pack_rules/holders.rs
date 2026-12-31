//! Looks up the items that the holders of a set of packs name, once the tags of items are read.

use std::collections::{BTreeMap, BTreeSet};

use crate::blocks::LoadedPacks;
use crate::items::{HolderItems, ItemError, ItemTags, Taken, named};
use crate::{ContentError, LoadError};

/// The holders of `loaded`, the items and the `tags` they name looked up. Every error is collected.
pub fn load_holders(loaded: &LoadedPacks, tags: &ItemTags) -> Result<HolderItems, LoadError> {
    let mut errors = Vec::new();
    let mut holders = loaded.rules.holders.clone();
    let mut taken = BTreeMap::new();
    for (name, rules) in &holders.written {
        let (pack, stem) = name.split_once(':').unwrap_or(("", name));
        let mut look_up = |field: &str, names: &[String]| -> BTreeSet<String> {
            let (items, problems) = named(names, loaded.manifest(pack), &loaded.items, tags);
            errors.extend(problems.into_iter().map(|problem| ContentError::Item {
                at: format!("{pack}/items/{stem}.ron"),
                error: ItemError::BadHolder {
                    name: name.clone(),
                    problem: format!("`{field}`: {problem}"),
                },
            }));
            (items.into_iter())
                .filter_map(|item| Some(loaded.items.get(item)?.name.clone()))
                .collect()
        };
        let only = (rules.accepts.as_ref()).map(|names| look_up("accepts", names));
        let never = look_up("rejects", &rules.rejects);
        taken.insert(name.clone(), Taken { only, never });
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    holders.taken = taken;
    Ok(holders)
}
