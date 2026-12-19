//! The shipped `core` pack embedded at compile time (`include_str!`), for the tests, benches
//! and examples of crates that do not read the disk (`game_worldgen` is pure). Behind the
//! `test-support` feature, enabled in dev-dependencies only: the binaries read the real folder.
//!
//! ```ignore
//! use game_content::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
//! let registry = game_content::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES)?;
//! ```
//!
//! Tests that pin ids (golden hashes) build their own registry instead: adding a block to the
//! pack shifts the ids sorted after it (step C1 fixes ids per world).

/// Shown in error messages in place of the real folder.
pub const CORE_DIR: &str = "content/mossholm";

/// `content/mossholm/pack.ron`.
pub const CORE_MANIFEST: &str = include_str!("../../../content/mossholm/pack.ron");

/// `(file name, contents)` of every file of a folder of `content/mossholm`.
macro_rules! embed {
    ($folder:literal: $($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../content/mossholm/", $folder, "/", $name)))),*]
    };
}

/// `content/mossholm/blocks/`, sorted by file name like a disk listing. A test keeps it equal to
/// the folder: adding a block file means adding its line here.
pub const CORE_BLOCK_FILES: &[(&str, &str)] = embed!("blocks":
    "air.ron",
    "bedrock.ron",
    "coal_ore.ron",
    "cobblestone.ron",
    "cobblestone_slab.ron",
    "cobblestone_stairs.ron",
    "cobblestone_wall.ron",
    "copper_ore.ron",
    "dirt.ron",
    "gold_ore.ron",
    "grass.ron",
    "gravel.ron",
    "iron_ore.ron",
    "oak_log.ron",
    "oak_log_slab.ron",
    "oak_planks.ron",
    "oak_planks_fence.ron",
    "oak_planks_slab.ron",
    "oak_planks_stairs.ron",
    "oak_shelf.ron",
    "sand.ron",
    "stone.ron",
    "stone_slab.ron",
    "stone_stairs.ron",
    "stone_wall.ron",
);

/// `content/mossholm/assets/blocks/` (block appearances), sorted; kept equal to the folder.
pub const CORE_APPEARANCE_FILES: &[(&str, &str)] = embed!("assets/blocks":
    "bedrock.ron",
    "coal_ore.ron",
    "cobblestone.ron",
    "cobblestone_slab.ron",
    "cobblestone_stairs.ron",
    "cobblestone_wall.ron",
    "copper_ore.ron",
    "dirt.ron",
    "gold_ore.ron",
    "grass.ron",
    "gravel.ron",
    "iron_ore.ron",
    "oak_log.ron",
    "oak_log_slab.ron",
    "oak_planks.ron",
    "oak_planks_fence.ron",
    "oak_planks_slab.ron",
    "oak_planks_stairs.ron",
    "oak_shelf.ron",
    "sand.ron",
    "stone.ron",
    "stone_slab.ron",
    "stone_stairs.ron",
    "stone_wall.ron",
);

/// `content/mossholm/families/` (block families, audit D05), sorted; kept equal to the folder.
pub const CORE_FAMILY_FILES: &[(&str, &str)] = embed!("families":
    "stone_and_wood.ron",
);

/// The file names of `content/mossholm/assets/textures/blocks/`, sorted; kept equal to the folder.
pub const CORE_TEXTURE_FILES: &[&str] = &[
    "bedrock.png",
    "clay.png",
    "coal_ore.png",
    "cobblestone.png",
    "copper_ore.png",
    "dirt.png",
    "gold_ore.png",
    "grass_side_overlay.png",
    "grass_top.png",
    "gravel.png",
    "iron_ore.png",
    "oak_leaves.png",
    "oak_log_side.png",
    "oak_log_top.png",
    "oak_planks.png",
    "sand.png",
    "short_grass.png",
    "snow.png",
    "stone.png",
    "water.png",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// `(file name, contents)` of a folder of `content/mossholm`, dotfiles left out, sorted.
    fn on_disk(folder: &str, read: bool) -> Vec<(String, String)> {
        let dir = format!(
            "{}/../../content/mossholm/{folder}",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut files: Vec<(String, String)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                let contents = if read {
                    std::fs::read_to_string(&path).unwrap()
                } else {
                    String::new()
                };
                (name, contents)
            })
            .filter(|(name, _)| !name.starts_with('.'))
            .collect();
        files.sort();
        files
    }

    fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files
            .iter()
            .map(|&(name, src)| (name.to_owned(), src.to_owned()))
            .collect()
    }

    /// The one place this crate touches the disk, in a test: the embedded lists must be the
    /// folders, so a file added on disk and forgotten here fails loudly.
    #[test]
    fn embeds_every_shipped_block_file() {
        assert_eq!(owned(CORE_BLOCK_FILES), on_disk("blocks", true));
    }

    #[test]
    fn embeds_every_shipped_appearance_file() {
        assert_eq!(owned(CORE_APPEARANCE_FILES), on_disk("assets/blocks", true));
    }

    #[test]
    fn embeds_every_shipped_family_file() {
        assert_eq!(owned(CORE_FAMILY_FILES), on_disk("families", true));
    }

    #[test]
    fn lists_every_shipped_texture() {
        let names: Vec<String> = on_disk("assets/textures/blocks", false)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(CORE_TEXTURE_FILES, names);
    }
}
