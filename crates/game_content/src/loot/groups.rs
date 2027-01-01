//! The groups of loot tables (`tags/loot/<name>.ron`): which there are, and which tables each holds, by what the tables say
//! and what the files that change them do.

use std::collections::{BTreeMap, BTreeSet};

use super::changes::may_change;
use super::{LootSource, LootTagFile, Written, problem};
use crate::blocks::MAX_LOOT_ENTRIES;
use crate::checks::named_files;
use crate::gauges::may_name;
use crate::{ContentError, parse_ron};

/// The tables of each group, both by name.
pub(super) type Groups = BTreeMap<String, BTreeSet<String>>;

/// The groups of `packs`, with those of `written` that join them; `broken`: the names of the files that are not read.
pub(super) fn read<S: AsRef<str>>(
    packs: &[LootSource<'_, S>],
    written: &BTreeMap<String, Written<'_>>,
    broken: &BTreeSet<String>,
    errors: &mut Vec<ContentError>,
) -> Groups {
    let mut groups = Groups::new();
    for pack in packs {
        let folder = format!("{}/tags/loot", pack.dir);
        for (stem, file, text) in named_files(&folder, pack.tags, errors) {
            // Declared even when its text is wrong: what names it is not at fault.
            groups
                .entry(format!("{}:{stem}", pack.manifest.id))
                .or_default();
            if let Err(error) = parse_ron::<LootTagFile>(text) {
                errors.push(ContentError::Parse { file, error });
            }
        }
    }
    for (name, one) in written {
        // More are refused with the file.
        for tag in one.says.tags.iter().take(MAX_LOOT_ENTRIES) {
            let members = match may_name(one.pack, "group of tables", tag) {
                Ok(()) => groups.get_mut(tag).ok_or_else(|| unknown(tag)),
                Err(message) => Err(message),
            };
            let members = match members {
                Ok(members) => members,
                Err(message) => {
                    errors.push(problem(&one.file, format!("`tags`: {message}")));
                    continue;
                }
            };
            if !one.says.is_of_others() {
                members.insert(name.clone());
                continue;
            }
            // What is wrong with one that it may not change is told where the change is.
            let named = one.says.changes.iter().take(MAX_LOOT_ENTRIES);
            let named = named.filter(|table| may_change(one, table, written, broken) == Ok(true));
            members.extend(named.cloned());
        }
    }
    groups
}

/// Why `group` is none.
pub(super) fn unknown(group: &str) -> String {
    format!("no loaded pack has the group of tables `{group}` (a `tags/loot/` file)")
}
