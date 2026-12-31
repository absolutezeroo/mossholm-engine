//! Reads the tags of items of a set of packs (`tags/items/<name>.ron`), with the items that join them.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::blocks::LoadedPacks;
use crate::items::ItemTags;
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron};

/// The contents of a `tags/items/<name>.ron` file: the tag `pack:name`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemTagFile {
    /// What its items have in common, for whoever reads the pack.
    #[serde(default)]
    #[expect(dead_code, reason = "read by people alone")]
    description: String,
}

/// One pack's `tags/items/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct ItemTagSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Every tag of `packs`, whose other files are `loaded`, with its items. Every error is collected.
pub fn load_item_tags<S: AsRef<str>>(
    packs: &[ItemTagSource<'_, S>],
    loaded: &LoadedPacks,
) -> Result<ItemTags, LoadError> {
    let mut errors = Vec::new();
    let mut placing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (_, item) in loaded.items.iter() {
        if let Some(block) = &item.places {
            placing.entry(block).or_default().push(&item.name);
        }
    }
    let of_blocks = loaded.tags.iter().map(|(tag, of)| {
        let items = of.members.iter();
        let items = items
            .filter_map(|block| placing.get(block.as_str()))
            .flatten();
        (tag.clone(), items.map(|&item| item.to_owned()).collect())
    });
    let mut tags: BTreeMap<String, BTreeSet<String>> = of_blocks.collect();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/tags/items/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            // Declared even when its text is wrong: what joins it is not at fault.
            tags.entry(format!("{}:{stem}", pack.manifest.id))
                .or_default();
            if let Err(error) = parse_ron::<ItemTagFile>(text) {
                errors.push(ContentError::Parse { file, error });
            }
        }
    }
    for joins in &loaded.item_joins {
        let mut problem = |message| {
            errors.push(ContentError::Loot {
                at: joins.file.clone(),
                message,
            });
        };
        let pack = joins.item.split_once(':').map_or("", |(pack, _)| pack);
        let Some(pack) = loaded.manifest(pack) else {
            continue;
        };
        for (at, tag) in joins.tags.iter().enumerate() {
            if joins.tags.iter().take(at).any(|before| before == tag) {
                problem(format!("tag `{tag}` is listed twice"));
            } else if let Err(message) = crate::gauges::may_name(pack, "tag", tag) {
                problem(message);
            } else if let Some(items) = tags.get_mut(tag) {
                items.insert(joins.item.clone());
            } else {
                problem(format!(
                    "tag `{tag}` is not declared by any loaded pack (a `tags/items/` file)"
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(ItemTags(tags))
    } else {
        Err(LoadError::Invalid(errors))
    }
}
