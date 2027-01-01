//! What packs change of the items of others (`item_changes/<name>.ron`, ADR 0023), laid over their own files
//! ([`crate::changed_files`]) before any is read.

use std::collections::BTreeMap;

use ron::value::RawValue;
use serde::Deserialize;

use super::{ItemError, MAX_ITEM_FILE_BYTES};
use crate::changed_files::{Changeable, Said};
use crate::pack::PackManifest;
use crate::{ContentError, ParseError, parse_ron_borrowed};

/// Contents of an `item_changes/<name>.ron` file: what this pack changes of the items of the packs it depends on.
///
/// ```ron
/// // content/mymod/item_changes/sturdy.ron
/// (
///     items: ["other:pick"],
///     changes: (
///         without: ["consumed", "tags.other:fragile"],
///         durability: (max: 400),
///         tool: (class: "other:pick", speed: 250),
///         tags: ["mymod:sturdy"],
///     ),
/// )
/// ```
///
/// A list is added to: what it says joins what is there. In `tool`, `durability.mends`, `consumed.gauges`,
/// `consumed.while_under` and `consumed.gives`, whose entries each have a name (the `class`, the `with`, the `gauge`, the
/// `status`), the entry of a name that is there is changed, a field at a time, and another is added; each entry says its
/// name. To have another list in place of one, take that away (`without`) and say the new one.
///
/// Two files may change one item, as long as they do not say one thing of it otherwise: that is refused, unless the pack of
/// one depends on the pack of the other, and then has the last word. What the item comes to is held to the rules of any
/// item.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemChangeFile<'a> {
    /// Which it changes, 1 to 64 names: an item of a pack that this one depends on, `pack:name`, the one that a block makes
    /// too. One of this pack says it in its own file.
    items: Vec<String>,
    /// What changes, in the words of an item's own file: each field said here, inside a section too, takes the place of that
    /// item's, and what is left out stays as it is. Before anything else, `without` takes away what it lists: `consumed` for
    /// a whole section, `strikes.reach` for a field in one, `tags.pack:name` for an entry of a list. One of the items it
    /// changes has it at least.
    #[serde(borrow)]
    changes: &'a RawValue,
}

fn read(text: &str) -> Result<Said<'_>, ParseError> {
    let ItemChangeFile { items, changes } = parse_ron_borrowed(text)?;
    Ok((items, changes))
}

/// How items are changed.
pub(super) const ITEM_FILES: Changeable = Changeable {
    what: "item",
    folder: "item_changes",
    whom: "items",
    read,
    most_bytes: MAX_ITEM_FILE_BYTES,
    named: &[
        ("tool", "class"),
        ("durability.mends", "with"),
        ("consumed.while_under", "gauge"),
        ("consumed.gauges", "gauge"),
        ("consumed.gives", "status"),
    ],
    short: &[("places", "block")],
    kept: &[],
    problem: |at, message| ContentError::Item {
        at: at.to_owned(),
        error: ItemError::BadChange(message),
    },
};

/// Who changed an item.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ItemChanges {
    /// The files that did, in order.
    pub files: Vec<String>,
    /// Its own pack, that may name here what the packs of those files may.
    pub pack: PackManifest,
}

/// The file of the item `name` as messages show it, with those of `changes` that changed it.
pub(crate) fn item_at(name: &str, changes: &BTreeMap<String, ItemChanges>) -> String {
    let (pack, stem) = name.split_once(':').unwrap_or(("", name));
    let file = format!("{pack}/items/{stem}.ron");
    match changes.get(name) {
        Some(changes) => format!("{file}, changed by {}", changes.files.join(", ")),
        None => file,
    }
}
