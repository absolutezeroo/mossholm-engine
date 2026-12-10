//! Loading the game content from disk. Kept apart from Bevy code: the Bevy prelude has its own
//! `context` extension trait, which would clash with `anyhow::Context`.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use game_content::{CORE_PACK_ID, CharacterDef};
use game_voxel::BlockRegistry;

use crate::terrain::textures::{BlockTextures, DecodedTexture};

/// Loads the base game content of the repository this client was built from
/// ([`default_content_dir`]): tests and tools. The binaries use [`load_core_registry_from`]
/// with the configured folder.
pub fn load_core_registry() -> anyhow::Result<BlockRegistry> {
    load_core_registry_from(&default_content_dir())
}

/// Loads the base game content (`<content_dir>/core`).
// ponytail: the client reads the core pack itself until the server sends its registry snapshot
// (ADR 0012); the folder is the client settings' `content_dir` (`VOXEL_CONTENT_DIR`).
pub fn load_core_registry_from(content_dir: &Path) -> anyhow::Result<BlockRegistry> {
    let dir = content_dir.join(CORE_PACK_ID);
    let registry = game_content::load_core_pack(
        &dir.display().to_string(),
        &read_file(&dir.join("pack.ron"))?,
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

/// The block appearances and textures of the core pack (`<content_dir>/core/assets/`, ADR
/// 0022), resolved against `registry`: every appearance and texture error is reported at once.
pub fn load_block_textures(
    content_dir: &Path,
    registry: &BlockRegistry,
) -> anyhow::Result<BlockTextures> {
    let dir = content_dir.join(CORE_PACK_ID);
    let textures_dir = dir.join("assets/textures/blocks");
    let texture_files = list_files(&textures_dir)?;
    let resolved = game_content::load_core_appearances(
        &dir.display().to_string(),
        registry,
        &read_block_files(&dir.join("assets/blocks"))?,
        &texture_files,
    )
    .context("loading the core block appearances")?;

    let mut decoded = Vec::with_capacity(resolved.textures.len());
    for name in &resolved.textures {
        decoded.push(decode_texture(&textures_dir, name)?);
    }
    let mut textures = BlockTextures::new(resolved.blocks, decoded).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        anyhow::anyhow!("{} block texture error(s):{list}", errors.len())
    })?;

    // The grass card sprite (look-dev spike G0, `terrain::grass`): no block face uses it, so
    // the pack resolution above leaves it out. Optional: a pack without it has no grass cards.
    let sprite = crate::terrain::grass::TEMPORARY_COVER.sprite;
    if textures.layer_of(sprite).is_none() && texture_files.contains(&format!("{sprite}.png")) {
        textures
            .add_sprite(decode_texture(&textures_dir, sprite)?)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
    }
    Ok(textures)
}

/// Reads and decodes `<dir>/<name>.png` into RGBA8.
fn decode_texture(dir: &Path, name: &str) -> anyhow::Result<DecodedTexture> {
    let path = dir.join(format!("{name}.png"));
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    // Any PNG colour type (greyscale, palette...) becomes RGBA8.
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .with_context(|| format!("decoding {}", path.display()))?
        .into_rgba8();
    Ok(DecodedTexture {
        name: name.to_owned(),
        file: path.display().to_string(),
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// The repository's `content/` folder of this build: the default of the client settings'
/// `content_dir` (overridden by `client.ron` or `VOXEL_CONTENT_DIR`, `crate::settings`).
pub fn default_content_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"))
}

fn read_file(path: &Path) -> anyhow::Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder (or `assets/blocks/`), for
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

/// The entry names of `dir` as [`read_block_files`] lists them (dotfiles left out, a
/// subfolder as `name/`, sorted), without reading them: for binary assets such as PNGs.
fn list_files(dir: &Path) -> anyhow::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        names.push(if entry.path().is_dir() {
            format!("{name}/")
        } else {
            name
        });
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped textures load: every PNG the core blocks use is 32×32.
    #[test]
    fn the_core_block_textures_load() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let registry = load_core_registry().unwrap();
        let textures = load_block_textures(content, &registry).unwrap();
        // 16 shipped, minus water and oak_leaves (later stages), plus the missing-texture
        // layer; short_grass is the last layer, the grass card sprite (G0).
        assert_eq!(textures.layer_count(), 15);
        assert_eq!(textures.layer_of("short_grass"), Some(14));
    }

    #[test]
    fn texture_listing_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_client_textures_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("old")).unwrap();
        for name in ["stone.png", ".thumbs", "dirt.png"] {
            std::fs::write(dir.join(name), [0x89, b'P', b'N', b'G']).unwrap();
        }
        let names = list_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names.unwrap(), ["dirt.png", "old/", "stone.png"]);
    }

    /// A texture that is not 32×32 stops the load, naming its file.
    #[test]
    fn a_wrong_size_texture_is_refused_with_its_file() {
        let dir = std::env::temp_dir().join(format!("game_client_bad_tex_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let core = dir.join(CORE_PACK_ID);
        std::fs::create_dir_all(core.join("assets/blocks")).unwrap();
        std::fs::create_dir_all(core.join("assets/textures/blocks")).unwrap();
        std::fs::write(
            core.join("assets/blocks/stone.ron"),
            r#"(textures: all("stone"))"#,
        )
        .unwrap();
        image::RgbaImage::new(16, 16)
            .save(core.join("assets/textures/blocks/stone.png"))
            .unwrap();
        let registry = game_content::load_core_pack(
            "core",
            r#"(id: "core", version: "0.1.0", api_version: 1)"#,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("stone.ron", "(color: (1, 2, 3))"),
            ],
        )
        .unwrap();
        let result = load_block_textures(&dir, &registry);
        std::fs::remove_dir_all(&dir).unwrap();
        let error = format!("{:#}", result.err().unwrap());
        assert!(
            error.contains("stone.png: a block texture must be 32×32"),
            "{error}"
        );
        assert!(error.contains("found 16×16"), "{error}");
    }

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
