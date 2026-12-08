//! Loading the game content from disk. Kept apart from Bevy code: the Bevy prelude has its own
//! `context` extension trait, which would clash with `anyhow::Context`.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use game_content::{CORE_PACK_ID, CharacterDef};
use game_voxel::BlockRegistry;

/// Loads the base game content (`content/core`).
// ponytail: the client reads the core pack itself until the server sends its registry snapshot
// (ADR 0012); the content dir defaults to the repo's `content/`, override with VOXEL_CONTENT_DIR.
pub fn load_core_registry() -> anyhow::Result<BlockRegistry> {
    let dir = content_dir().join(CORE_PACK_ID);
    let registry = game_content::load_core_pack(
        &dir.display().to_string(),
        &read_core("pack.ron")?,
        &read_block_files(&dir.join("blocks"))?,
    )
    .context("loading the core content pack")?;
    Ok(registry)
}

/// The modular humanoid of the core pack (`<content_dir>/core/characters/humanoid.ron`). Its
/// models are loaded later through Bevy's asset server, rooted at the same `content_dir`
/// ([`build_app`](crate::build_app)).
pub fn load_humanoid(content_dir: &Path) -> anyhow::Result<CharacterDef> {
    let path = content_dir
        .join(CORE_PACK_ID)
        .join("characters/humanoid.ron");
    let source =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    game_content::load_character(&source).with_context(|| format!("loading {}", path.display()))
}

/// The directory holding the packs: the repo's `content/`, or `VOXEL_CONTENT_DIR`.
pub fn content_dir() -> PathBuf {
    std::env::var_os("VOXEL_CONTENT_DIR").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
        PathBuf::from,
    )
}

fn read_core(file: &str) -> anyhow::Result<String> {
    let path = content_dir().join(CORE_PACK_ID).join(file);
    std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder, for
/// [`game_content::load_core_pack`], which validates the names: every entry except dotfiles,
/// a subfolder as `name/` so that it is reported, **sorted by name** (`read_dir` order is
/// unspecified).
// ponytail: same lines as `read_block_files` in `game_server::startup` and in
// `game_worldgen`'s `worldmap` example (the client may not depend on the server and
// `game_content` does no I/O); keep the three identical, each has the same test. This one goes
// away once the client receives the registry from the server (ADR 0012).
fn read_block_files(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            files.push((format!("{name}/"), String::new()));
        } else {
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            files.push((name, contents));
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_listing_is_sorted_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_client_blocks_{}", std::process::id()));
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

    /// The humanoid comes from the folder it is given (the `game` binary passes the server's
    /// `content_dir`), not from the client's own default.
    #[test]
    fn the_humanoid_is_read_from_the_given_content_dir() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        load_humanoid(content).unwrap();
        let missing = Path::new("no_such_content_dir");
        let error = format!("{:#}", load_humanoid(missing).unwrap_err());
        assert!(error.contains("no_such_content_dir"), "{error}");
    }

    /// The client and the server read the same registry from the repository's `content/`.
    #[test]
    fn the_client_loads_the_registry_the_server_loads() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (server, _) = game_server::load_core_pack(content).unwrap();
        let dir = content.join(CORE_PACK_ID);
        let client = game_content::load_core_pack(
            &dir.display().to_string(),
            &std::fs::read_to_string(dir.join("pack.ron")).unwrap(),
            &read_block_files(&dir.join("blocks")).unwrap(),
        )
        .unwrap();
        assert_eq!(client, server);
    }
}
