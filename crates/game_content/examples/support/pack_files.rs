//! Reading a content folder as `game_server::startup` does, shared by the `content_report` and
//! `families` examples (included with `#[path]`: a file directly in `examples/` would be an
//! example of its own). Errors are messages naming the path.

use std::path::{Path, PathBuf};

use game_content::{
    LoadError,
    appearance::{PackLooks, ResolvedAppearances},
    blocks::{LoadedPacks, PackSource, PackTexts},
    listing::folder_listing,
    texture_meta::is_texture_meta,
};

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

/// One pack folder of a content folder, read: its path, its id (the folder's name) and its files.
pub struct PackFolder {
    pub path: PathBuf,
    pub id: String,
    pub texts: PackTexts,
}

/// Every pack of `content` (`game_content::listing::pack_folders`), read as `game_server::startup`
/// reads them.
pub fn read_content(content: &Path) -> Result<Vec<PackFolder>, String> {
    let ids = game_content::listing::pack_folders(entries(content)?).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        format!("{}:{list}", content.display())
    })?;
    ids.into_iter()
        .map(|id| {
            let path = content.join(&id);
            let shown = path.display().to_string();
            let names = entries(&path)?.into_iter().map(|(name, _)| name);
            let moved = game_content::listing::moved_entries(&shown, names);
            if !moved.is_empty() {
                return Err(LoadError::Invalid(moved).to_string());
            }
            let optional = |folder: &str| {
                let dir = path.join(folder);
                if dir.is_dir() {
                    read_folder(&dir)
                } else {
                    Ok(Vec::new())
                }
            };
            let file = |name: &str| {
                let path = path.join(name);
                path.is_file().then(|| read(&path)).transpose()
            };
            let manifest = read(&path.join("pack.ron"))?;
            let texts = PackTexts::read(shown, manifest, optional, file)?;
            Ok(PackFolder { path, id, texts })
        })
        .collect()
}

/// The packs as `game_content` takes them.
pub fn sources(packs: &[PackFolder]) -> Vec<PackSource<'_, String>> {
    packs.iter().map(|pack| pack.texts.source()).collect()
}

/// The packs loaded together, as the server loads them (`game_content::blocks::load_packs`).
pub fn load_content(packs: &[PackFolder]) -> Result<LoadedPacks, LoadError> {
    game_content::blocks::load_packs(&sources(packs))
}

/// The packs' strict appearance check (`load_appearances`), its error as shown. A pack without
/// look folders has no looks.
pub fn load_appearances(
    packs: &[PackFolder],
    loaded: &LoadedPacks,
) -> Result<ResolvedAppearances, String> {
    let mut files = Vec::with_capacity(packs.len());
    for pack in packs {
        let blocks = pack.path.join("assets/blocks");
        let textures_dir = pack.path.join("assets/textures/blocks");
        let appearances = if blocks.is_dir() {
            read_folder(&blocks)?
        } else {
            Vec::new()
        };
        let textures: Vec<String> = if textures_dir.is_dir() {
            folder_listing(entries(&textures_dir)?)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        } else {
            Vec::new()
        };
        // The metadata beside the textures, read; the images are only named.
        let mut meta = Vec::new();
        for name in textures.iter().filter(|name| is_texture_meta(name)) {
            let path = textures_dir.join(name);
            meta.push((name.clone(), read(&path)?));
        }
        files.push((appearances, textures, meta));
    }
    let looks: Vec<PackLooks<'_, String>> = packs
        .iter()
        .zip(&files)
        .map(|(pack, (appearances, textures, meta))| PackLooks {
            dir: &pack.texts.dir,
            id: &pack.id,
            appearance_files: appearances,
            texture_files: textures,
            texture_meta_files: meta,
            tags: &loaded.tags,
        })
        .collect();
    game_content::appearance::load_appearances(&looks, &loaded.registry).map_err(|e| e.to_string())
}
