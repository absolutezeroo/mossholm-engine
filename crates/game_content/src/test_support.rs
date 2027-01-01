//! The shipped packs, for the tests, benches and examples of crates that do not read the disk
//! (`game_worldgen` is pure): the engine pack `mossholm` and the game pack `mossholm_survival`
//! (ADR 0039). Behind the `test-support` feature, enabled in dev-dependencies only.
//!
//! They are read from the repository's `content/`, the one place this crate touches the disk: a
//! file added to a pack is here without a line of Rust (audit 2, MODULARITE-05), and an edited
//! one rebuilds nothing.
//!
//! ```ignore
//! let registry = game_content::test_support::shipped_registry();
//! ```
//!
//! Tests that pin ids (golden hashes) build their own registry instead: adding a block to the
//! pack shifts the ids sorted after it (a world then keeps its own). A synthetic registry is
//! the engine manifest with its own files: `load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files)`.

use std::path::Path;
use std::sync::LazyLock;

/// The repository's `content/`.
const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

/// The engine pack's folder as error messages show it (ADR 0039).
pub const ENGINE_DIR: &str = "content/mossholm";

/// `content/mossholm/pack.ron`: the engine pack.
pub const ENGINE_MANIFEST: &str = include_str!("../../../content/mossholm/pack.ron");

/// The game pack's id, folder (as messages show it) and `pack.ron` (ADR 0039): only tests
/// name the game.
pub const GAME_PACK_ID: &str = "mossholm_survival";
pub const GAME_DIR: &str = "content/mossholm_survival";
pub const GAME_MANIFEST: &str = include_str!("../../../content/mossholm_survival/pack.ron");

/// The files of a folder of a shipped pack, `(file name, contents)` sorted by name, read the
/// first time a test asks for them.
type Files = LazyLock<Vec<(&'static str, &'static str)>>;

/// `content/mossholm/blocks/`: air alone.
pub static ENGINE_BLOCK_FILES: Files = LazyLock::new(|| read("mossholm/blocks"));

/// `content/mossholm_survival/blocks/`.
pub static GAME_BLOCK_FILES: Files = LazyLock::new(|| read("mossholm_survival/blocks"));

/// `content/mossholm_survival/assets/blocks/` (block appearances, ADR 0022).
pub static GAME_APPEARANCE_FILES: Files = LazyLock::new(|| read("mossholm_survival/assets/blocks"));

/// `content/mossholm_survival/tags/blocks/` (block tags, ADR 0040).
pub static GAME_TAG_FILES: Files = LazyLock::new(|| read("mossholm_survival/tags/blocks"));

/// `content/mossholm_survival/items/` (ADR 0023).
pub static GAME_ITEM_FILES: Files = LazyLock::new(|| read("mossholm_survival/items"));

/// `content/mossholm_survival/families/` (block families).
pub static GAME_FAMILY_FILES: Files = LazyLock::new(|| read("mossholm_survival/families"));

/// `content/mossholm_survival/player/hand.ron` (ADR 0101).
pub static GAME_HAND_FILES: Files = LazyLock::new(|| {
    vec![(
        "player/hand.ron",
        contents("mossholm_survival", "player/hand.ron"),
    )]
});

/// `content/mossholm_survival/bodies/` (ADR 0055).
pub static GAME_BODY_FILES: Files = LazyLock::new(|| read("mossholm_survival/bodies"));

/// `content/mossholm_survival/creatures/`, `tags/creatures/` and `assets/creatures/`, their looks (ADR 0096).
pub static GAME_CREATURE_FILES: Files = LazyLock::new(|| read("mossholm_survival/creatures"));
pub static GAME_CREATURE_TAG_FILES: Files =
    LazyLock::new(|| read("mossholm_survival/tags/creatures"));
pub static GAME_CREATURE_LOOK_FILES: Files =
    LazyLock::new(|| read("mossholm_survival/assets/creatures"));

/// `content/mossholm_survival/assets/critters/` (ADR 0103).
pub static GAME_CRITTER_FILES: Files = LazyLock::new(|| read("mossholm_survival/assets/critters"));

/// `content/mossholm_survival/world/spawns/` (ADR 0096).
pub static GAME_SPAWN_FILES: Files = LazyLock::new(|| read("mossholm_survival/world/spawns"));

/// `content/mossholm_survival/projectiles/` (ADR 0106).
pub static GAME_PROJECTILE_FILES: Files = LazyLock::new(|| read("mossholm_survival/projectiles"));

/// `content/mossholm_survival/screens/` (ADR 0071).
pub static GAME_SCREEN_FILES: Files = LazyLock::new(|| read("mossholm_survival/screens"));

/// `content/mossholm_survival/world/skies/` (ADR 0080).
pub static GAME_SKY_FILES: Files = LazyLock::new(|| read("mossholm_survival/world/skies"));

/// `content/mossholm_survival/rules/gauges/` (ADR 0086).
pub static GAME_GAUGE_FILES: Files = LazyLock::new(|| read("mossholm_survival/rules/gauges"));
/// `content/mossholm_survival/rules/modes/` (ADR 0099).
pub static GAME_MODE_FILES: Files = LazyLock::new(|| read("mossholm_survival/rules/modes"));
/// `content/mossholm_survival/rules/dangers/` (ADR 0108).
pub static GAME_DANGER_FILES: Files = LazyLock::new(|| read("mossholm_survival/rules/dangers"));
/// `content/mossholm_survival/rules/harms/` (ADR 0086).
pub static GAME_HARM_FILES: Files = LazyLock::new(|| read("mossholm_survival/rules/harms"));
/// `content/mossholm_survival/rules/statuses/` (ADR 0086).
pub static GAME_STATUS_FILES: Files = LazyLock::new(|| read("mossholm_survival/rules/statuses"));
/// `content/mossholm_survival/world/structures/` (ADR 0094).
pub static GAME_STRUCTURE_FILES: Files =
    LazyLock::new(|| read("mossholm_survival/world/structures"));
/// `content/mossholm_survival/crafting/loot/`, `tags/loot/` and `tags/items/` (ADR 0092).
pub static GAME_LOOT_FILES: Files = LazyLock::new(|| read("mossholm_survival/crafting/loot"));
pub static GAME_LOOT_TAG_FILES: Files = LazyLock::new(|| read("mossholm_survival/tags/loot"));
pub static GAME_ITEM_TAG_FILES: Files = LazyLock::new(|| read("mossholm_survival/tags/items"));
/// `content/mossholm_survival/crafting/recipes/` and `crafting/recipe_kinds/` (ADR 0092).
pub static GAME_RECIPE_FILES: Files = LazyLock::new(|| read("mossholm_survival/crafting/recipes"));
pub static GAME_RECIPE_KIND_FILES: Files =
    LazyLock::new(|| read("mossholm_survival/crafting/recipe_kinds"));
/// `content/mossholm_survival/assets/statuses/` and `assets/harms/`: their looks (ADR 0086).
pub static GAME_STATUS_LOOK_FILES: Files =
    LazyLock::new(|| read("mossholm_survival/assets/statuses"));
pub static GAME_HARM_LOOK_FILES: Files = LazyLock::new(|| read("mossholm_survival/assets/harms"));
/// `content/mossholm_survival/assets/particles/` (ADR 0083).
pub static GAME_PARTICLE_FILES: Files =
    LazyLock::new(|| read("mossholm_survival/assets/particles"));
/// `content/mossholm_survival/assets/sounds/` (ADR 0084).
pub static GAME_SOUND_FILES: Files = LazyLock::new(|| read("mossholm_survival/assets/sounds"));

/// `content/mossholm_survival/assets/skies/` (ADR 0080).
pub static GAME_SKY_LOOK_FILES: Files = LazyLock::new(|| read("mossholm_survival/assets/skies"));

/// The folder of the game pack's block textures.
const GAME_TEXTURES: &str = "mossholm_survival/assets/textures/blocks";

/// The `.mossmeta` files of the game pack's block textures.
pub static GAME_TEXTURE_META_FILES: Files = LazyLock::new(|| {
    list(GAME_TEXTURES)
        .into_iter()
        .filter(|name| crate::texture_meta::is_texture_meta(name))
        .map(|name| (name, contents(GAME_TEXTURES, name)))
        .collect()
});

/// The file names of the game pack's block textures, sorted, without the `.mossmeta` files.
pub static GAME_TEXTURE_FILES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut names = list(GAME_TEXTURES);
    names.retain(|name| !crate::texture_meta::is_texture_meta(name));
    names
});

fn read(folder: &str) -> Vec<(&'static str, &'static str)> {
    list(folder)
        .into_iter()
        .map(|name| (name, contents(folder, name)))
        .collect()
}

/// The names of the files of `folder` (in `content/`), sorted like a disk listing, dotfiles left
/// out. Leaked: a process reads each folder once, and its tests borrow it as they would a
/// constant.
#[expect(
    clippy::panic,
    reason = "test support only (feature `test-support`): the repository's own folders"
)]
fn list(folder: &str) -> Vec<&'static str> {
    let dir = Path::new(CONTENT).join(folder);
    let entries = std::fs::read_dir(&dir)
        .and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>())
        .unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()));
    let mut names: Vec<&'static str> = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') {
            names.push(name.leak());
        }
    }
    names.sort_unstable();
    names
}

#[expect(
    clippy::panic,
    reason = "test support only (feature `test-support`): the repository's own files"
)]
fn contents(folder: &str, name: &str) -> &'static str {
    let path = Path::new(CONTENT).join(folder).join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
        .leak()
}

/// The shipped packs as the server loads them: the engine pack, then the game pack.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): the shipped packs always load, \
              which `game_content`'s own tests check"
)]
pub fn shipped() -> crate::blocks::LoadedPacks {
    crate::blocks::load_packs(&[
        crate::blocks::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &ENGINE_BLOCK_FILES,
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        },
        crate::blocks::PackSource {
            dir: GAME_DIR,
            manifest: GAME_MANIFEST,
            block_files: &GAME_BLOCK_FILES,
            tag_files: &GAME_TAG_FILES,
            item_files: &GAME_ITEM_FILES,
            item_change_files: &[],
            projectile_files: &GAME_PROJECTILE_FILES,
            body_files: &GAME_BODY_FILES,
            body_change_files: &[],
            screen_files: &GAME_SCREEN_FILES,
            sky_files: &GAME_SKY_FILES,
            gauge_files: &GAME_GAUGE_FILES,
            gauge_change_files: &[],
            mode_files: &GAME_MODE_FILES,
            mode_change_files: &[],
            hand_files: &GAME_HAND_FILES,
        },
    ])
    .expect("the shipped packs load")
}

/// `loaded`, whose stacks may be improved by these files of `rules/improvements/` of the game pack (ADR 0107), which name
/// their items one by one.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): a file a test writes wrong is to be seen at once"
)]
pub fn improving(
    mut loaded: crate::blocks::LoadedPacks,
    files: &[(&str, &str)],
) -> crate::blocks::LoadedPacks {
    let source = crate::improvements::ImprovementSource {
        dir: GAME_DIR,
        manifest: loaded
            .manifest(GAME_PACK_ID)
            .expect("the game pack is loaded"),
        files,
    };
    let read = crate::improvements::read_improvements(&[source]);
    loaded.rules.improvements = read.expect("the improvements are sound");
    let tags = crate::items::ItemTags::default();
    crate::pack_rules::settle_improvements(&mut loaded, &tags).expect("they are on items");
    loaded
}

/// The tags of the items of the shipped packs, which are `loaded`.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): the shipped tags always load, which \
              `game_content`'s own tests check"
)]
pub fn shipped_item_tags(loaded: &crate::blocks::LoadedPacks) -> crate::items::ItemTags {
    let manifest = crate::pack::parse_manifest(GAME_MANIFEST).expect("the manifest loads");
    let tags = crate::pack_rules::ItemTagSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_ITEM_TAG_FILES,
    };
    crate::pack_rules::load_item_tags(&[tags], loaded).expect("the shipped tags load")
}

/// The recipes of the shipped packs, on the items of [`shipped`].
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): the shipped recipes always load, which \
              `game_content`'s own tests check"
)]
pub fn shipped_recipes() -> crate::recipes::RecipeTable {
    let loaded = shipped();
    let manifest = crate::pack::parse_manifest(GAME_MANIFEST).expect("the manifest loads");
    let tags = shipped_item_tags(&loaded);
    let source = crate::recipes::RecipeSource {
        dir: GAME_DIR,
        manifest: &manifest,
        recipes: &GAME_RECIPE_FILES,
        kinds: &GAME_RECIPE_KIND_FILES,
    };
    crate::recipes::load_recipes(&[source], &loaded, &tags).expect("the shipped recipes load")
}

/// The creatures of the shipped packs, and where they come from.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): the shipped creatures always load, which \
              `game_content`'s own tests check"
)]
pub fn shipped_creatures() -> crate::creatures::PackCreatures {
    let manifest = crate::pack::parse_manifest(GAME_MANIFEST).expect("the manifest loads");
    let source = crate::creatures::CreatureSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_CREATURE_FILES[..],
        changes: &[],
        tags: &GAME_CREATURE_TAG_FILES[..],
        spawns: &GAME_SPAWN_FILES[..],
    };
    let loaded = shipped();
    let items = shipped_item_tags(&loaded);
    crate::creatures::load_creatures(&[source], &loaded, &items)
        .expect("the shipped creatures load")
}

/// What the skies of the shipped packs look like, by name.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): the shipped looks always load, which \
              `game_content`'s own tests check"
)]
pub fn shipped_sky_looks() -> std::collections::BTreeMap<String, crate::skies::looks::SkyLook> {
    let manifest = crate::pack::parse_manifest(GAME_MANIFEST).expect("the manifest loads");
    crate::skies::looks::load_sky_looks(&[crate::skies::SkyPack {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_SKY_LOOK_FILES,
    }])
    .expect("the shipped looks load")
}

/// The registry of the shipped packs ([`shipped`]).
#[must_use]
pub fn shipped_registry() -> game_voxel::BlockRegistry {
    shipped().registry
}

/// The rules of the shipped packs' fluids ([`shipped`]), by block type name.
#[must_use]
pub fn shipped_fluids() -> std::collections::BTreeMap<String, crate::blocks::FluidRule> {
    shipped().rules.fluids
}

/// The engine pack and the game pack with `game_block_files` in place of its `blocks/` (a test
/// adding or removing a game block: start from [`GAME_BLOCK_FILES`]; a file `x.ron` is the
/// block `mossholm_survival:x`).
pub fn shipped_with<S: AsRef<str>>(
    game_block_files: &[(S, S)],
) -> Result<crate::blocks::LoadedPacks, crate::LoadError> {
    let engine: Vec<(&str, &str)> = ENGINE_BLOCK_FILES.to_vec();
    let game: Vec<(&str, &str)> = game_block_files
        .iter()
        .map(|(name, src)| (name.as_ref(), src.as_ref()))
        .collect();
    crate::blocks::load_packs(&[
        crate::blocks::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &engine,
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        },
        crate::blocks::PackSource {
            dir: GAME_DIR,
            manifest: GAME_MANIFEST,
            block_files: &game,
            tag_files: &GAME_TAG_FILES,
            item_files: &GAME_ITEM_FILES,
            item_change_files: &[],
            projectile_files: &GAME_PROJECTILE_FILES,
            body_files: &GAME_BODY_FILES,
            body_change_files: &[],
            screen_files: &GAME_SCREEN_FILES,
            sky_files: &GAME_SKY_FILES,
            gauge_files: &GAME_GAUGE_FILES,
            gauge_change_files: &[],
            mode_files: &GAME_MODE_FILES,
            mode_change_files: &[],
            hand_files: &GAME_HAND_FILES,
        },
    ])
}

/// `game_block_files` with every `mining` line left out, so that no block takes time to mine:
/// for the tests of other rules, whose breaks come at once. A shipped file writes `mining` on a
/// line of its own.
#[must_use]
pub fn without_mining<S: AsRef<str>>(game_block_files: &[(S, S)]) -> Vec<(String, String)> {
    game_block_files
        .iter()
        .map(|(name, src)| {
            let kept = src
                .as_ref()
                .lines()
                .filter(|line| !line.trim_start().starts_with("mining:"))
                .collect::<Vec<_>>()
                .join("\n");
            (name.as_ref().to_owned(), kept)
        })
        .collect()
}

/// The game pack's looks, as [`crate::appearance::PackLooks`] for [`crate::appearance::load_appearances`].
#[must_use]
pub fn game_looks() -> crate::appearance::PackLooks<'static, &'static str> {
    crate::appearance::PackLooks {
        dir: GAME_DIR,
        id: GAME_PACK_ID,
        appearance_files: &GAME_APPEARANCE_FILES,
        texture_files: &GAME_TEXTURE_FILES,
        texture_meta_files: &GAME_TEXTURE_META_FILES,
        tags: &GAME_TAGS,
    }
}

/// Every block tag of the shipped packs.
static GAME_TAGS: LazyLock<std::collections::BTreeMap<String, crate::blocks::BlockTag>> =
    LazyLock::new(|| shipped().tags);

/// A `worldgen.ron` text without its `features` section (the shipped oaks) and what
/// follows it (the shipped caves), for tests that build their own or rename the file's names:
/// everything from `features` to the closing parenthesis goes.
#[must_use]
pub fn worldgen_without_features(worldgen: &str) -> String {
    let start = worldgen.find("    features: (");
    match (start, worldgen.rfind(')')) {
        (Some(start), Some(end)) if end > start => {
            format!("{}{}", &worldgen[..start], &worldgen[end..])
        }
        _ => worldgen.to_owned(),
    }
}

/// [`worldgen_without_features`] with `section` written in its place.
#[must_use]
pub fn worldgen_with_features(worldgen: &str, section: &str) -> String {
    let bare = worldgen_without_features(worldgen);
    match bare.rfind(')') {
        Some(end) => format!("{}{section}{}", &bare[..end], &bare[end..]),
        None => bare,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder read empty, or not whole, would make every test that walks it pass on nothing.
    #[test]
    fn the_shipped_folders_are_read_whole_and_in_order() {
        for (folder, files) in [
            ("mossholm/blocks", &ENGINE_BLOCK_FILES),
            ("mossholm_survival/blocks", &GAME_BLOCK_FILES),
            ("mossholm_survival/assets/blocks", &GAME_APPEARANCE_FILES),
            ("mossholm_survival/tags/blocks", &GAME_TAG_FILES),
            ("mossholm_survival/items", &GAME_ITEM_FILES),
            ("mossholm_survival/bodies", &GAME_BODY_FILES),
            ("mossholm_survival/world/skies", &GAME_SKY_FILES),
            ("mossholm_survival/assets/skies", &GAME_SKY_LOOK_FILES),
            ("mossholm_survival/families", &GAME_FAMILY_FILES),
            (GAME_TEXTURES, &GAME_TEXTURE_META_FILES),
        ] {
            assert!(!files.is_empty(), "{folder}");
            assert!(files.is_sorted(), "{folder}");
            assert!(files.iter().all(|(_, text)| !text.is_empty()), "{folder}");
        }
        assert!(GAME_TEXTURE_FILES.is_sorted());
        assert!(GAME_TEXTURE_FILES.iter().all(|name| name.ends_with(".png")));
        for (meta, _) in GAME_TEXTURE_META_FILES.iter() {
            let texture = meta.replace(".mossmeta", ".png");
            assert!(GAME_TEXTURE_FILES.contains(&&*texture), "{meta} alone");
        }
    }
}
