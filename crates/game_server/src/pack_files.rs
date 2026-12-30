//! Reads the folders of the packs on the disk: as the server starts, and again when the scripts are reloaded. Only
//! the reading is here; what a folder may hold is `game_content`'s. Blocking: never in a tick (INV-09).

use std::path::Path;

use anyhow::Context as _;

/// The `(file name, contents)` pairs of a folder of a pack (`blocks/`, `scripts/`...), for
/// `game_content`, which validates the names: every entry except dotfiles
/// (editor swap files), a subfolder as `name/` so that it is reported, **sorted by name**
/// (`read_dir` order is unspecified).
// The listing rule is `game_content::listing::folder_listing` (no I/O there); only the reading is
// here, as in `game_client::content` and the `worldmap` example.
pub(crate) fn read_block_files(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    game_content::listing::folder_listing(folder_entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| {
            if is_dir {
                return Ok((name, String::new()));
            }
            let path = dir.join(&name);
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            Ok((name, contents))
        })
        .collect()
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered (the rule is
/// `game_content::listing::folder_listing`'s).
pub(crate) fn folder_entries(dir: &Path) -> anyhow::Result<Vec<(String, bool)>> {
    std::fs::read_dir(dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .map(|entry| {
            let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path().is_dir()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_listing_is_sorted_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_server_blocks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("wood")).unwrap();
        for (name, contents) in [
            ("stone.ron", "s"),
            (".stone.ron.swp", "x"),
            ("air.ron", "a"),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        let files = read_block_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            files.unwrap(),
            [
                ("air.ron".to_owned(), "a".to_owned()),
                ("stone.ron".to_owned(), "s".to_owned()),
                ("wood/".to_owned(), String::new()),
            ]
        );
    }
}
