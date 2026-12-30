//! The catalogue (ADR 0099): how the items that a player may take are laid out in tabs. `assets/catalogue/<name>.ron`
//! ([`CatalogueTabFile`]) is the tab `pack:name`, or adds to one of another pack.
//!
//! Read by the client alone: neither in the content hash nor sent. What a player may take is the server's to
//! say, by the rules of its mode; a tab only shows. Nothing is lost of what no tab names: it is all in one
//! more, the last ([`ShownTab::is_rest`]).

use std::collections::BTreeSet;

use game_voxel::ItemTypeId;
use serde::Deserialize;

use crate::items::ItemRegistry;

mod load;

#[cfg(test)]
mod tests;

pub use load::{CataloguePack, load_catalogue};

/// The most tabs a set of packs may have.
pub const MAX_CATALOGUE_TABS: usize = 256;
/// The most bytes one tab file may have, checked before it is parsed.
pub const MAX_CATALOGUE_FILE_BYTES: usize = 64 * 1024;
/// The most lines `items`, or `hides`, of one file may have.
pub const MAX_CATALOGUE_LINES: usize = 1_024;

/// Contents of an `assets/catalogue/<name>.ron` file: one tab of the catalogue, from which the players of a mode
/// with `catalogue: true` take any item. Its name for players is the text `pack.catalogue.name` of the language
/// files. An item may be in several tabs; those in none are in a tab of their own, after the others.
///
/// ```ron
/// // content/mymod/assets/catalogue/red.ron
/// (
///     icon: "red_block",
///     order: 40,
///     items: ["red_block", "red_*", "othermod:thing"],
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CatalogueTabFile {
    /// The item drawn on the tab, `name` of this pack or `pack:name`; the first of its items without.
    pub icon: Option<String>,
    /// The tabs go from the lowest to the highest, those of one order by name.
    pub order: i32,
    /// What is in it, in this order: `name` of this pack, or `pack:name` of one it depends on. A `*` stands for any
    /// letters: `"red_*"` is every item whose name begins so, by name. One named twice is shown once.
    pub items: Vec<String>,
    /// The tab `pack:name` of a pack this one depends on that `items` go in, after its own: this file is then no tab
    /// itself, and has neither `icon` nor `order`.
    pub adds_to: Option<String>,
    /// Items that no tab shows, written as `items`: those that only parts of others need. Who names one in a
    /// command has it all the same.
    pub hides: Vec<String>,
}

/// The tabs of the packs, their names whole.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Catalogue {
    /// In the order they are shown.
    tabs: Vec<Tab>,
    hides: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Tab {
    /// `pack:name`.
    name: String,
    icon: Option<String>,
    order: i32,
    items: Vec<String>,
}

/// One tab as a world shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShownTab {
    /// `pack:name`; `None` for the items that no tab names.
    pub name: Option<String>,
    pub icon: ItemTypeId,
    /// At least one.
    pub items: Vec<ItemTypeId>,
}

impl ShownTab {
    /// Whether it holds what no tab names.
    #[must_use]
    pub fn is_rest(&self) -> bool {
        self.name.is_none()
    }
}

impl Catalogue {
    /// The tabs of a world that has `items`, those with nothing left out.
    #[must_use]
    pub fn shown(&self, items: &ItemRegistry) -> Vec<ShownTab> {
        let hidden: BTreeSet<ItemTypeId> = (self.hides.iter())
            .flat_map(|line| matching(items, line))
            .collect();
        let mut named = BTreeSet::new();
        let mut shown = Vec::new();
        for tab in &self.tabs {
            let mut there = BTreeSet::new();
            let listed: Vec<ItemTypeId> = (tab.items.iter())
                .flat_map(|line| matching(items, line))
                .filter(|item| !hidden.contains(item) && there.insert(*item))
                .collect();
            named.append(&mut there);
            let icon = (tab.icon.as_ref()).and_then(|icon| items.id_of(icon));
            if let Some(icon) = icon.or_else(|| listed.first().copied())
                && !listed.is_empty()
            {
                shown.push(ShownTab {
                    name: Some(tab.name.clone()),
                    icon,
                    items: listed,
                });
            }
        }
        let rest: Vec<ItemTypeId> = (items.iter())
            .map(|(id, _)| id)
            .filter(|id| !named.contains(id) && !hidden.contains(id))
            .collect();
        if let Some(&icon) = rest.first() {
            shown.push(ShownTab {
                name: None,
                icon,
                items: rest,
            });
        }
        shown
    }

    /// The lines of the packs that name no item of `items`: a mistake, where every pack they may name is there.
    #[must_use]
    pub fn idle<'a>(&'a self, items: &ItemRegistry) -> Vec<&'a str> {
        let tabs = self.tabs.iter();
        let lines = tabs.flat_map(|tab| tab.items.iter().chain(&tab.icon));
        (lines.chain(&self.hides))
            .filter(|line| matching(items, line).is_empty())
            .map(String::as_str)
            .collect()
    }
}

/// The items that `line` names, `pack:name` whose name may have `*`, by name.
fn matching(items: &ItemRegistry, line: &str) -> Vec<ItemTypeId> {
    if !line.contains('*') {
        return items.id_of(line).into_iter().collect();
    }
    (items.iter())
        .filter(|(_, item)| fits(line, &item.name))
        .map(|(id, _)| id)
        .collect()
}

/// Whether `name` is `pattern`, each `*` standing for any letters or none.
fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let Some(last) = parts.next_back() else {
        // No `*` at all.
        return rest.is_empty();
    };
    // Each part as early as can be: what is left for the others is the most.
    for part in parts {
        let Some((_, after)) = rest.split_once(part) else {
            return false;
        };
        rest = after;
    }
    rest.ends_with(last)
}
