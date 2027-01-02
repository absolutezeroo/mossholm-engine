//! The content folder a map is drawn from: its packs loaded together, and their worldgen
//! fragments merged as a new world merges them.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use game_content::{
    blocks::{FluidRule, PackTexts},
    worldgen::WorldgenSettings,
};
use game_voxel::BlockRegistry;

/// What [`load_content`] reads.
pub(super) struct Content {
    pub(super) registry: BlockRegistry,
    /// By block type name.
    pub(super) fluids: BTreeMap<String, FluidRule>,
    /// The game pack's own file.
    pub(super) settings: WorldgenSettings,
    pub(super) fragments: Vec<Fragment>,
}

/// One `world/worldgen/` file of a pack.
pub(super) struct Fragment {
    pack: String,
    file: String,
    text: String,
}

/// Every pack of `content` (ADR 0039: the engine pack and the packs on it, each in the folder
/// named after it), loaded together as in a world that chose them all, and the game pack's
/// `worldgen.ron` checked against their registry; then the `world/worldgen/` fragments of the game pack and of
/// those of `with`, in load order: a world has the others only when it is made with them.
pub(super) fn load_content(content: &Path, with: &[String]) -> Result<Content, Box<dyn Error>> {
    let ids = pack_ids(content)?;
    let mut files = Vec::with_capacity(ids.len());
    for id in &ids {
        let dir = content.join(id);
        files.push(pack_texts(&dir)?);
    }
    let sources: Vec<_> = files.iter().map(PackTexts::source).collect();
    let loaded = game_content::blocks::load_packs(&sources)?;
    let game = loaded.game_pack()?;
    let settings = game_content::worldgen::load_worldgen(
        &read(&content.join(&game.id).join("world/worldgen.ron"))?,
        &loaded.registry,
    )?;
    if let Some(gone) = with.iter().find(|&id| !ids.contains(id)) {
        return Err(format!("{}: no pack `{gone}`", content.display()).into());
    }
    let mut fragments = Vec::new();
    let chosen = |id: &String| *id == game.id || with.contains(id);
    for manifest in loaded.manifests.iter().filter(|of| chosen(&of.id)) {
        let folder = content.join(&manifest.id).join("world/worldgen");
        if folder.is_dir() {
            for (name, text) in read_block_files(&folder)? {
                fragments.push(Fragment {
                    pack: manifest.id.clone(),
                    file: game_content::worldgen::fragment_file(&manifest.id, &name)?,
                    text,
                });
            }
        }
    }
    Ok(Content {
        registry: loaded.registry,
        fluids: loaded.rules.fluids,
        settings,
        fragments,
    })
}

/// The packs of `content`, each the name of its folder.
pub(super) fn pack_ids(content: &Path) -> Result<Vec<String>, String> {
    game_content::listing::pack_folders(folder_entries(content)?).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        format!("{}:{list}", content.display())
    })
}

/// What the pack in `dir` holds to load its blocks and items.
pub(super) fn pack_texts(dir: &Path) -> Result<PackTexts, String> {
    let file = |name: &str| {
        let path = dir.join(name);
        path.is_file().then(|| read(&path)).transpose()
    };
    PackTexts::read(
        dir.display().to_string(),
        read(&dir.join("pack.ron"))?,
        |folder| pack_folder(dir, folder),
        file,
    )
}

/// The files of a folder of the pack in `dir`, none where it has no such folder.
pub(super) fn pack_folder(dir: &Path, folder: &str) -> Result<Vec<(String, String)>, String> {
    let path = dir.join(folder);
    if path.is_dir() {
        read_block_files(&path)
    } else {
        Ok(Vec::new())
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

/// `base` with the packs' fragments, as a new world is made with.
pub(super) fn merged(
    base: &WorldgenSettings,
    fragments: &[Fragment],
    registry: &BlockRegistry,
) -> Result<WorldgenSettings, game_content::LoadError> {
    let sources: Vec<game_content::worldgen::FragmentSource<'_>> = fragments
        .iter()
        .map(|f| game_content::worldgen::FragmentSource {
            pack: &f.pack,
            file: &f.file,
            text: &f.text,
        })
        .filter(|source| source.changes(game_content::realms::MAIN_REALM))
        .collect();
    game_content::worldgen::merge_worldgen(base, &sources, registry)
}

/// The settings of the file at `path` in the place of the game pack's own, with the packs' fragments on it.
pub(super) fn merged_from(
    path: &Path,
    fragments: &[Fragment],
    registry: &BlockRegistry,
) -> Result<WorldgenSettings, String> {
    let text = read(path)?;
    game_content::worldgen::load_worldgen(&text, registry)
        .and_then(|base| merged(&base, fragments, registry))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered (the rule is
/// [`game_content::listing::folder_listing`]'s, or [`game_content::listing::pack_folders`]'s).
fn folder_entries(dir: &Path) -> Result<Vec<(String, bool)>, String> {
    let listing = |e: std::io::Error| format!("listing {}: {e}", dir.display());
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(listing)? {
        let entry = entry.map_err(listing)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((name, entry.path().is_dir()));
    }
    Ok(entries)
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder, for
/// [`game_content::blocks::load_packs`], which validates the names: the entries
/// [`game_content::listing::folder_listing`] keeps (no dotfiles, a subfolder as `name/` with empty
/// contents, sorted), each file read.
pub(super) fn read_block_files(dir: &Path) -> Result<Vec<(String, String)>, String> {
    game_content::listing::folder_listing(folder_entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| -> Result<(String, String), String> {
            if is_dir {
                return Ok((name, String::new()));
            }
            let path = dir.join(&name);
            Ok((name, read(&path)?))
        })
        .collect()
}
