//! Item tags (ADR 0092): declared sets of items that what a block gives, and later a recipe, may name.
//! A tag is declared by a file `tags/items/<name>.ron` of its pack (`pack:name`); an item joins it from its
//! own file (`tags: [...]`). A tag of blocks (`tags/blocks/`) is one of items too: it holds the items that
//! place its blocks, with nothing to write, and an item may join it as well. The server's alone, read once
//! the packs are loaded: neither hashed nor sent.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::ItemTypeId;

use super::ItemRegistry;
use crate::gauges::may_name;
use crate::pack::PackManifest;

/// The tags the file of an item joins.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ItemJoins {
    /// `pack:name`.
    pub item: String,
    /// Its file, as messages name it.
    pub file: String,
    pub tags: Vec<String>,
}

/// Every tag of the packs with its items, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ItemTags(pub(crate) BTreeMap<String, BTreeSet<String>>);

impl ItemTags {
    /// The items of `tag`, without its `#`, by name; `None` for one no pack declares.
    pub fn items(&self, tag: &str) -> Option<impl Iterator<Item = &str>> {
        self.0
            .get(tag)
            .map(|items| items.iter().map(String::as_str))
    }
}

/// Those of `items` that `names` name, `pack:name` or `#pack:name` for those of a tag, a file of the pack
/// `pack` saying them; and what is wrong with the others, in words.
pub(crate) fn named(
    names: &[String],
    pack: Option<&PackManifest>,
    items: &ItemRegistry,
    tags: &ItemTags,
) -> (BTreeSet<ItemTypeId>, Vec<String>) {
    let mut all = BTreeSet::new();
    let mut problems = Vec::new();
    for name in names {
        let tag = name.strip_prefix('#');
        let (what, bare) = match tag {
            Some(tag) => ("tag", tag),
            None => ("item", name.as_str()),
        };
        let mut found: Vec<ItemTypeId> = Vec::new();
        let known = match tag {
            Some(tag) => tags.items(tag).map(|named| {
                found.extend(named.filter_map(|item| items.id_of(item)));
            }),
            None => items.id_of(bare).map(|item| found.push(item)),
        };
        let may = pack.map(|pack| may_name(pack, what, bare));
        match (may, known) {
            (Some(Err(message)), _) => problems.push(message),
            (_, None) => problems.push(format!("no loaded pack has the {what} `{bare}`")),
            (_, Some(())) => all.extend(found),
        }
    }
    (all, problems)
}
