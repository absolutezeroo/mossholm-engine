//! Loading the game content from disk. Kept apart from Bevy code: the Bevy prelude has its own
//! `context` extension trait, which would clash with `anyhow::Context`.

use std::path::PathBuf;

use anyhow::Context as _;
use game_voxel::BlockRegistry;

/// Loads the base game content (`content/core`).
// ponytail: the client reads the core pack itself until the server sends its registry snapshot
// (ADR 0012); the content dir defaults to the repo's `content/`, override with VOXEL_CONTENT_DIR.
pub fn load_core_registry() -> anyhow::Result<BlockRegistry> {
    let dir = std::env::var_os("VOXEL_CONTENT_DIR")
        .map_or_else(
            || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
            PathBuf::from,
        )
        .join("core");
    let read = |file: &str| {
        let path = dir.join(file);
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    };
    let registry = game_content::load_core_pack(&read("pack.ron")?, &read("blocks.ron")?)
        .context("loading the core content pack")?;
    Ok(registry)
}
