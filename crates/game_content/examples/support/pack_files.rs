//! Reading a pack folder as `game_server::startup` does, shared by the `content_report` and
//! `families` examples (included with `#[path]`: a file directly in `examples/` would be an
//! example of its own). Errors are messages naming the path.

use std::path::Path;

use game_content::{LoadedPack, ResolvedAppearances, folder_listing};

pub fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

/// The `(file name, contents)` pairs of a folder, as `game_server::startup` reads `blocks/`.
pub fn read_folder(dir: &Path) -> Result<Vec<(String, String)>, String> {
    folder_listing(entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| {
            if is_dir {
                return Ok((name, String::new()));
            }
            Ok((name.clone(), read(&dir.join(&name))?))
        })
        .collect()
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered.
pub fn entries(dir: &Path) -> Result<Vec<(String, bool)>, String> {
    let listing = |e: std::io::Error| format!("listing {}: {e}", dir.display());
    std::fs::read_dir(dir)
        .map_err(listing)?
        .map(|entry| {
            let entry = entry.map_err(listing)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path().is_dir()))
        })
        .collect()
}

/// The pack's strict appearance check (`load_core_appearances`), its error as shown.
pub fn load_appearances(
    pack: &Path,
    pack_dir: &str,
    loaded: &LoadedPack,
) -> Result<ResolvedAppearances, String> {
    let textures: Vec<String> = folder_listing(entries(&pack.join("assets/textures/blocks"))?)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    game_content::load_core_appearances(
        pack_dir,
        &loaded.registry,
        &read_folder(&pack.join("assets").join("blocks"))?,
        &textures,
    )
    .map_err(|e| e.to_string())
}
