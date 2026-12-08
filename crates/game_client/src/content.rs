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

/// The modular humanoid of the core pack (`characters/humanoid.ron`). Its models are loaded
/// later through Bevy's asset server, rooted at [`content_dir`].
pub fn load_humanoid() -> anyhow::Result<CharacterDef> {
    game_content::load_character(&read_core("characters/humanoid.ron")?)
        .context("loading characters/humanoid.ron")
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
// ponytail: twin of `read_block_files` in `game_server::startup` (the client may not depend on
// the server and `game_content` does no I/O); it goes away once the client receives the
// registry from the server (ADR 0012).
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
