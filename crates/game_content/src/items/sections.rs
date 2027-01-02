//! Which sections the file of each item says, once the packs that change it have: what a tool that checks a pack
//! has to look at, whether or not it knows what each does. The server's alone: neither in the snapshot nor in the
//! content hash.

use std::collections::{BTreeMap, BTreeSet};

/// What each item that has a file says in it, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ItemSections(pub(super) BTreeMap<String, SaidSections>);

/// What the file of one item says.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct SaidSections {
    /// The fields it writes, in the order an item's file lists them.
    pub sections: Vec<&'static str>,
    /// The ids of the packs that changed it.
    pub changed_by: BTreeSet<String>,
}

impl ItemSections {
    /// The sections that the file of `item` says: none for an item without a file, which a block alone makes.
    #[must_use]
    pub fn of(&self, item: &str) -> &[&'static str] {
        self.0.get(item).map_or(&[], |said| &said.sections)
    }

    /// Whether the pack `pack` changes `item`, which is another's (`item_changes/`).
    #[must_use]
    pub fn is_changed_by(&self, item: &str, pack: &str) -> bool {
        (self.0.get(item)).is_some_and(|said| said.changed_by.contains(pack))
    }
}
