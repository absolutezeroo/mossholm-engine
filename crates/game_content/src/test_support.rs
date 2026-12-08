//! The shipped `core` pack embedded at compile time (`include_str!`), for the tests, benches
//! and examples of crates that do not read the disk (`game_worldgen` is pure). Behind the
//! `test-support` feature, enabled in dev-dependencies only: the binaries read the real folder.
//!
//! ```ignore
//! use game_content::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
//! let registry = game_content::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES)?;
//! ```

/// Shown in error messages in place of the real folder.
pub const CORE_DIR: &str = "content/core";

/// `content/core/pack.ron`.
pub const CORE_MANIFEST: &str = include_str!("../../../content/core/pack.ron");

/// `content/core/blocks/`, sorted by file name like a disk listing. A test keeps it equal to
/// the folder: adding a block file means adding its line here.
pub const CORE_BLOCK_FILES: &[(&str, &str)] = &[
    (
        "air.ron",
        include_str!("../../../content/core/blocks/air.ron"),
    ),
    (
        "bedrock.ron",
        include_str!("../../../content/core/blocks/bedrock.ron"),
    ),
    (
        "dirt.ron",
        include_str!("../../../content/core/blocks/dirt.ron"),
    ),
    (
        "grass.ron",
        include_str!("../../../content/core/blocks/grass.ron"),
    ),
    (
        "sand.ron",
        include_str!("../../../content/core/blocks/sand.ron"),
    ),
    (
        "stone.ron",
        include_str!("../../../content/core/blocks/stone.ron"),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The one place this crate touches the disk, in a test: the embedded list must be the
    /// folder, so a block file added on disk and forgotten here fails loudly.
    #[test]
    fn embeds_every_shipped_block_file() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/core/blocks");
        let mut on_disk: Vec<(String, String)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                (name, std::fs::read_to_string(&path).unwrap())
            })
            .filter(|(name, _)| !name.starts_with('.'))
            .collect();
        on_disk.sort();
        let embedded: Vec<(String, String)> = CORE_BLOCK_FILES
            .iter()
            .map(|&(name, src)| (name.to_owned(), src.to_owned()))
            .collect();
        assert_eq!(embedded, on_disk);
    }
}
