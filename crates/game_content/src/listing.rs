//! How a folder of definitions is listed for the loaders (`blocks/`, `assets/blocks/`,
//! `assets/textures/blocks/`, and the packs of a content folder): the pure half of the
//! callers' `read_dir`, so the server, the client and the tools list folders the same way.
//! Reading the files stays with them.

use crate::{ContentError, pack::is_valid_pack_id};

/// The entries of one folder as the loaders take them, from its `(file name, is a folder)`
/// pairs in any order: every entry **except dotfiles** (editor swap files), a subfolder named
/// `name/` so that the loader reports it, **sorted by that name** (`read_dir` order is
/// unspecified). Each keeps its "is a folder" flag: a file's listed name is its file name, to
/// be read next to it; a folder is passed with empty contents.
#[must_use]
pub fn folder_listing(entries: impl IntoIterator<Item = (String, bool)>) -> Vec<(String, bool)> {
    let mut listed: Vec<(String, bool)> = entries
        .into_iter()
        .filter(|(name, _)| !name.starts_with('.'))
        .map(|(name, is_dir)| {
            let name = if is_dir { format!("{name}/") } else { name };
            (name, is_dir)
        })
        .collect();
    // Names are unique in a folder, and a file name never ends with `/`: the flag never
    // decides the order.
    listed.sort();
    listed
}

/// The packs of a content folder (ADR 0039 amendment), from its `(file name, is a folder)`
/// pairs in any order: every folder but dotfiles is a pack, named after its id, sorted (the
/// load order is [`load_packs`](crate::blocks::load_packs)'s, never this one). Anything else there is
/// an error, never a silent skip, as in a pack's own folders.
pub fn pack_folders(
    entries: impl IntoIterator<Item = (String, bool)>,
) -> Result<Vec<String>, Vec<ContentError>> {
    let mut packs = Vec::new();
    let mut errors = Vec::new();
    for (name, is_dir) in folder_listing(entries) {
        match name.strip_suffix('/') {
            Some(id) if is_dir && is_valid_pack_id(id) => packs.push(id.to_owned()),
            Some(id) if is_dir => errors.push(ContentError::InvalidPackId(id.to_owned())),
            _ => errors.push(ContentError::NotAPack(name)),
        }
    }
    if errors.is_empty() {
        Ok(packs)
    } else {
        Err(errors)
    }
}

/// The entries of a pack's own folder that have another place in it since they are grouped by what
/// they are for (ADR 0011, amendment of 2026-12-30): where each was, then where it is.
const MOVED: [(&str, &str); 22] = [
    ("block_tags", "tags/blocks"),
    ("characters", "player/characters"),
    ("creature_tags", "tags/creatures"),
    ("emotes", "player/emotes"),
    ("gauges", "rules/gauges"),
    ("hand.ron", "player/hand.ron"),
    ("harms", "rules/harms"),
    ("item_tags", "tags/items"),
    ("loot", "crafting/loot"),
    ("models", "assets/models"),
    ("modes", "rules/modes"),
    ("recipe_kinds", "crafting/recipe_kinds"),
    ("recipes", "crafting/recipes"),
    ("skies", "world/skies"),
    ("skins", "assets/skins"),
    ("spawns", "world/spawns"),
    ("statuses", "rules/statuses"),
    ("structures", "world/structures"),
    ("wardrobes", "player/wardrobes"),
    ("worldgen", "world/worldgen"),
    ("worldgen.ron", "world/worldgen.ron"),
    ("worn_slots", "player/worn_slots"),
];

/// What lies in the folder of a pack, shown as `dir`, at a place where nothing is read any more: an
/// error each, that says the new one, never a silent skip. `entries` are the names in it, in any order.
pub fn moved_entries(dir: &str, entries: impl IntoIterator<Item = String>) -> Vec<ContentError> {
    let mut entries: Vec<String> = entries.into_iter().collect();
    entries.sort();
    entries
        .iter()
        .filter_map(|name| {
            let &(_, to) = MOVED.iter().find(|(old, _)| old == name)?;
            let at = format!("{dir}/{name}");
            Some(ContentError::Moved { at, to })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack written before its folders were grouped is told where each goes; one that is grouped,
    /// and what a pack may hold beside, is not at fault.
    #[test]
    fn what_a_pack_has_at_an_old_place_is_told_with_the_new_one() {
        let of = |names: &[&str]| moved_entries("content/m", names.iter().map(|&n| n.to_owned()));
        assert_eq!(
            of(&["worldgen.ron", "blocks", "recipes"]),
            [
                ContentError::Moved {
                    at: "content/m/recipes".to_owned(),
                    to: "crafting/recipes",
                },
                ContentError::Moved {
                    at: "content/m/worldgen.ron".to_owned(),
                    to: "world/worldgen.ron",
                },
            ]
        );
        let new = [
            "assets", "blocks", "crafting", "pack.ron", "player", "rules", "tags", "world",
        ];
        assert_eq!(of(&new), []);
        for (old, to) in MOVED {
            let top = to.split('/').next().unwrap();
            assert!(new.contains(&top), "{old}: {to}");
        }
    }

    #[test]
    fn a_content_folder_holds_only_packs() {
        let entries = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
            list.iter().map(|&(n, d)| (n.to_owned(), d)).collect()
        };
        assert_eq!(
            pack_folders(entries(&[
                ("survival", true),
                (".git", true),
                ("mossholm", true)
            ])),
            Ok(vec!["mossholm".to_owned(), "survival".to_owned()])
        );
        assert_eq!(
            pack_folders(entries(&[
                ("mossholm", true),
                ("Old Pack", true),
                ("notes.txt", false)
            ])),
            Err(vec![
                ContentError::InvalidPackId("Old Pack".to_owned()),
                ContentError::NotAPack("notes.txt".to_owned()),
            ])
        );
    }

    #[test]
    fn dotfiles_are_left_out_folders_get_a_slash_and_names_are_sorted() {
        let entries = [
            ("stone.ron", false),
            (".stone.ron.swp", false),
            ("wood", true),
            (".git", true),
            ("air.ron", false),
            ("stone.ron.bak", false),
            ("Dirt.ron", false),
        ]
        .map(|(name, is_dir)| (name.to_owned(), is_dir));
        let listed = folder_listing(entries);
        let expected = [
            ("Dirt.ron", false),
            ("air.ron", false),
            ("stone.ron", false),
            ("stone.ron.bak", false),
            ("wood/", true),
        ]
        .map(|(name, is_dir)| (name.to_owned(), is_dir));
        assert_eq!(listed, expected);
        assert!(folder_listing(Vec::new()).is_empty());
    }
}
