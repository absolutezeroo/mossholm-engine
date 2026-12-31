//! What goes into an item that holds stacks, and the screen that shows it: `holds`' `accepts`, `rejects`,
//! `collects` and `screen`
//! (`docs/specs/item-components.md`): read by the server alone, and neither hashed nor sent. Its items and
//! tags are looked up once the packs' tags of items are read ([`load_holders`]).
//!
//! It judges what goes in alone. What a type accepted before an update and no longer does stays inside, and
//! may come out.

use std::collections::{BTreeMap, BTreeSet};

use super::{ItemError, ItemTags, tags::named};
use crate::blocks::LoadedPacks;
use crate::{ContentError, LoadError};

/// The most items and tags one of these lists names.
pub const MAX_HOLDER_NAMES: usize = 64;

/// What one type of item that holds stacks says of what goes in.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct HolderRules {
    /// The items and `#tags` that go in; every one without it.
    pub(super) accepts: Option<Vec<String>>,
    /// Those that do not, whatever `accepts` says.
    pub(super) rejects: Vec<String>,
    pub(super) collects: bool,
    /// The screen that its use opens on what is inside, `pack:name`.
    pub(super) screen: Option<String>,
}

impl HolderRules {
    /// Whether it says more than how much it holds.
    pub(super) fn says_something(&self) -> bool {
        self.collects || self.screen.is_some() || self.accepts.is_some() || !self.rejects.is_empty()
    }

    /// What its lists say that cannot be, their names aside.
    pub(super) fn problems(&self) -> Vec<String> {
        let accepts = (self.accepts.iter()).map(|names| ("accepts", names, 1));
        let rejects = [("rejects", &self.rejects, 0)];
        let mut found = Vec::new();
        for (field, names, least) in accepts.chain(rejects) {
            let distinct: BTreeSet<&String> = names.iter().collect();
            if !(least..=MAX_HOLDER_NAMES).contains(&names.len()) || distinct.len() != names.len() {
                found.push(format!(
                    "`{field}` has {least} to {MAX_HOLDER_NAMES} items `pack:name` or tags \
                     `#pack:name`, each once"
                ));
            }
        }
        found
    }
}

/// What goes into one of a type, by the items' names.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Taken {
    only: Option<BTreeSet<String>>,
    never: BTreeSet<String>,
}

/// What goes into the items of a set of packs that hold stacks, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HolderItems {
    /// As their files write them: those that say something of it.
    pub(super) written: BTreeMap<String, HolderRules>,
    /// The same with their names looked up: none before [`load_holders`].
    taken: BTreeMap<String, Taken>,
}

impl HolderItems {
    /// Whether an item `name` goes into one `holder`: any does into one that says nothing of it, and none into
    /// one whose names were not looked up.
    #[must_use]
    pub fn accepts(&self, holder: &str, name: &str) -> bool {
        if !self.written.contains_key(holder) {
            return true;
        }
        self.taken.get(holder).is_some_and(|taken| {
            !taken.never.contains(name)
                && (taken.only.as_ref()).is_none_or(|only| only.contains(name))
        })
    }

    /// Whether what its player picks up goes into one `holder` first.
    #[must_use]
    pub fn collects(&self, holder: &str) -> bool {
        (self.written.get(holder)).is_some_and(|rules| rules.collects)
    }

    /// The name of the screen that the use of one `holder` opens on what is inside.
    #[must_use]
    pub fn screen(&self, holder: &str) -> Option<&str> {
        self.written.get(holder)?.screen.as_deref()
    }

    /// Each type whose use opens a screen, with its name, sorted by the type's.
    pub(crate) fn screens(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.written.iter())
            .filter_map(|(name, rules)| Some((name.as_str(), rules.screen.as_deref()?)))
    }

    /// Whether any type collects.
    #[must_use]
    pub fn any_collects(&self) -> bool {
        self.written.values().any(|rules| rules.collects)
    }

    /// How many types say something of what goes in.
    #[must_use]
    pub fn count(&self) -> usize {
        self.written.len()
    }
}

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
