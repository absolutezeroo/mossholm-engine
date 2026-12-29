//! The content folder a map is drawn from: its packs loaded together, and their worldgen
//! fragments merged as a new world merges them.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use game_content::{blocks::FluidRule, worldgen::WorldgenSettings};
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

/// One `worldgen/` file of a pack.
pub(super) struct Fragment {
    pack: String,
    file: String,
    text: String,
}

/// Every pack of `content` (ADR 0039: the engine pack and the packs on it, each in the folder
/// named after it), loaded together as in a world that chose them all, and the game pack's
/// `worldgen.ron` checked against their registry; then the packs' `worldgen/` fragments, in load
/// order.
pub(super) fn load_content(content: &Path) -> Result<Content, Box<dyn Error>> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
    };
    let ids = game_content::listing::pack_folders(folder_entries(content)?).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        format!("{}:{list}", content.display())
    })?;
    let mut files = Vec::with_capacity(ids.len());
    for id in &ids {
        let dir = content.join(id);
        let optional = |folder: &str| {
            let path = dir.join(folder);
            if path.is_dir() {
                read_block_files(&path)
            } else {
                Ok(Vec::new())
            }
        };
        files.push((
            dir.display().to_string(),
            read(&dir.join("pack.ron"))?,
            optional("blocks")?,
            optional("block_tags")?,
            optional("items")?,
            optional("bodies")?,
            optional("screens")?,
            optional("skies")?,
            optional("gauges")?,
            optional("modes")?,
            if dir.join("hand.ron").is_file() {
                vec![("hand.ron".to_owned(), read(&dir.join("hand.ron"))?)]
            } else {
                Vec::new()
            },
        ));
    }
    let sources: Vec<game_content::blocks::PackSource<'_, String>> = files
        .iter()
        .map(
            |(
                dir,
                manifest,
                block_files,
                tag_files,
                item_files,
                body_files,
                screen_files,
                sky_files,
                gauge_files,
                mode_files,
                hand_files,
            )| {
                game_content::blocks::PackSource {
                    dir,
                    manifest,
                    block_files,
                    tag_files,
                    item_files,
                    body_files,
                    screen_files,
                    sky_files,
                    gauge_files,
                    mode_files,
                    hand_files,
                }
            },
        )
        .collect();
    let loaded = game_content::blocks::load_packs(&sources)?;
    let game = loaded.game_pack()?;
    let settings = game_content::worldgen::load_worldgen(
        &read(&content.join(&game.id).join("worldgen.ron"))?,
        &loaded.registry,
    )?;
    let mut fragments = Vec::new();
    for manifest in &loaded.manifests {
        let folder = content.join(&manifest.id).join("worldgen");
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
        .collect();
    game_content::worldgen::merge_worldgen(base, &sources, registry)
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
            let contents = std::fs::read_to_string(&path)
                .map_err(|e| format!("reading {}: {e}", path.display()))?;
            Ok((name, contents))
        })
        .collect()
}
