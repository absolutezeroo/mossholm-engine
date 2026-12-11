//! How a folder of definitions is listed for the loaders (`blocks/`, `assets/blocks/`,
//! `assets/textures/blocks/`): the pure half of the callers' `read_dir`, so the server, the
//! client and the tools list folders the same way. Reading the files stays with them.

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

#[cfg(test)]
mod tests {
    use super::*;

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
