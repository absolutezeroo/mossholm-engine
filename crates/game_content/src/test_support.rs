//! The shipped packs embedded at compile time (`include_str!`), for the tests, benches and
//! examples of crates that do not read the disk (`game_worldgen` is pure): the engine pack
//! `mossholm` and the game pack `mossholm_survival` (ADR 0039). Behind the `test-support`
//! feature, enabled in dev-dependencies only: the binaries read the real folders.
//!
//! ```ignore
//! let registry = game_content::test_support::shipped_registry();
//! ```
//!
//! Tests that pin ids (golden hashes) build their own registry instead: adding a block to the
//! pack shifts the ids sorted after it (step C1 fixes ids per world). A synthetic registry is
//! the engine manifest with its own files: `load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files)`.

/// The engine pack's folder as error messages show it (ADR 0039).
pub const ENGINE_DIR: &str = "content/mossholm";

/// `content/mossholm/pack.ron`: the engine pack.
pub const ENGINE_MANIFEST: &str = include_str!("../../../content/mossholm/pack.ron");

/// The game pack's id, folder (as messages show it) and `pack.ron` (ADR 0039): only tests
/// name the game.
pub const GAME_PACK_ID: &str = "mossholm_survival";
pub const GAME_DIR: &str = "content/mossholm_survival";
pub const GAME_MANIFEST: &str = include_str!("../../../content/mossholm_survival/pack.ron");

/// `(file name, contents)` of every file of a folder of a pack of `content/`.
macro_rules! embed {
    ($pack:literal, $folder:literal: $($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../content/", $pack, "/", $folder, "/", $name)))),*]
    };
}

/// `content/mossholm/blocks/`: air alone.
pub const ENGINE_BLOCK_FILES: &[(&str, &str)] = embed!("mossholm", "blocks": "air.ron");

/// `content/mossholm_survival/blocks/`, sorted by file name like a disk listing. A test keeps
/// it equal to the folder: adding a block file means adding its line here.
pub const GAME_BLOCK_FILES: &[(&str, &str)] = embed!("mossholm_survival", "blocks":
    "acacia_branch.ron",
    "acacia_leaves.ron",
    "acacia_log.ron",
    "acacia_log_slab.ron",
    "acacia_planks.ron",
    "acacia_planks_fence.ron",
    "acacia_planks_slab.ron",
    "acacia_planks_stairs.ron",
    "amber_lamp.ron",
    "amethyst_block.ron",
    "bedrock.ron",
    "birch_branch.ron",
    "birch_leaves.ron",
    "birch_log.ron",
    "birch_log_slab.ron",
    "birch_planks.ron",
    "birch_planks_fence.ron",
    "birch_planks_slab.ron",
    "birch_planks_stairs.ron",
    "blue_ice.ron",
    "bookshelf.ron",
    "brain_coral.ron",
    "brain_coral_block.ron",
    "brain_coral_fan.ron",
    "bubble_coral.ron",
    "bubble_coral_block.ron",
    "bubble_coral_fan.ron",
    "cherry_branch.ron",
    "cherry_leaves.ron",
    "cherry_log.ron",
    "cherry_log_slab.ron",
    "cherry_planks.ron",
    "cherry_planks_fence.ron",
    "cherry_planks_slab.ron",
    "cherry_planks_stairs.ron",
    "coal_block.ron",
    "coal_ore.ron",
    "coarse_dirt.ron",
    "cobblestone.ron",
    "cobblestone_slab.ron",
    "cobblestone_stairs.ron",
    "cobblestone_wall.ron",
    "cobweb.ron",
    "conveyor_belt.ron",
    "copper_block.ron",
    "copper_ore.ron",
    "crying_obsidian.ron",
    "crystal_bud.ron",
    "dark_oak_branch.ron",
    "dark_oak_leaves.ron",
    "dark_oak_log.ron",
    "dark_oak_log_slab.ron",
    "dark_oak_planks.ron",
    "dark_oak_planks_fence.ron",
    "dark_oak_planks_slab.ron",
    "dark_oak_planks_stairs.ron",
    "dirt.ron",
    "dripstone_block.ron",
    "dripstone_spike.ron",
    "fan.ron",
    "fire_coral.ron",
    "fire_coral_block.ron",
    "fire_coral_fan.ron",
    "glass.ron",
    "glow_crystal.ron",
    "gold_block.ron",
    "gold_ore.ron",
    "grass_block.ron",
    "gravel.ron",
    "horn_coral.ron",
    "horn_coral_block.ron",
    "horn_coral_fan.ron",
    "ice.ron",
    "iron_block.ron",
    "iron_ore.ron",
    "jungle_branch.ron",
    "jungle_leaves.ron",
    "jungle_log.ron",
    "jungle_log_slab.ron",
    "jungle_planks.ron",
    "jungle_planks_fence.ron",
    "jungle_planks_slab.ron",
    "jungle_planks_stairs.ron",
    "kelp.ron",
    "kelp_plant.ron",
    "ladder.ron",
    "lava.ron",
    "lever.ron",
    "magma_block.ron",
    "mangrove_branch.ron",
    "mangrove_leaves.ron",
    "mangrove_log.ron",
    "mangrove_log_slab.ron",
    "mangrove_planks.ron",
    "mangrove_planks_fence.ron",
    "mangrove_planks_slab.ron",
    "mangrove_planks_stairs.ron",
    "moss_block.ron",
    "mossy_cobblestone.ron",
    "mud.ron",
    "oak_branch.ron",
    "oak_door.ron",
    "oak_leaves.ron",
    "oak_log.ron",
    "oak_log_slab.ron",
    "oak_planks.ron",
    "oak_planks_fence.ron",
    "oak_planks_gate.ron",
    "oak_planks_slab.ron",
    "oak_planks_stairs.ron",
    "oak_shelf.ron",
    "oak_signpost.ron",
    "obsidian.ron",
    "packed_ice.ron",
    "piston.ron",
    "piston_head.ron",
    "podzol.ron",
    "red_sandstone.ron",
    "sand.ron",
    "sandstone.ron",
    "seagrass.ron",
    "slime_block.ron",
    "snow_block.ron",
    "spruce_branch.ron",
    "spruce_leaves.ron",
    "spruce_log.ron",
    "spruce_log_slab.ron",
    "spruce_planks.ron",
    "spruce_planks_fence.ron",
    "spruce_planks_slab.ron",
    "spruce_planks_stairs.ron",
    "sticky_piston.ron",
    "sticky_piston_head.ron",
    "stone.ron",
    "stone_button.ron",
    "stone_pressure_plate.ron",
    "stone_slab.ron",
    "stone_spike.ron",
    "stone_stairs.ron",
    "stone_wall.ron",
    "tall_seagrass_lower.ron",
    "tall_seagrass_upper.ron",
    "tube_coral.ron",
    "tube_coral_block.ron",
    "tube_coral_fan.ron",
    "water.ron",
);

/// `content/mossholm_survival/assets/blocks/` (block appearances), sorted; kept equal to the
/// folder.
pub const GAME_APPEARANCE_FILES: &[(&str, &str)] = embed!("mossholm_survival", "assets/blocks":
    "acacia_branch.ron",
    "acacia_leaves.ron",
    "acacia_log.ron",
    "acacia_log_slab.ron",
    "acacia_planks.ron",
    "acacia_planks_fence.ron",
    "acacia_planks_slab.ron",
    "acacia_planks_stairs.ron",
    "amber_lamp.ron",
    "amethyst_block.ron",
    "bedrock.ron",
    "birch_branch.ron",
    "birch_leaves.ron",
    "birch_log.ron",
    "birch_log_slab.ron",
    "birch_planks.ron",
    "birch_planks_fence.ron",
    "birch_planks_slab.ron",
    "birch_planks_stairs.ron",
    "blue_ice.ron",
    "bookshelf.ron",
    "brain_coral.ron",
    "brain_coral_block.ron",
    "brain_coral_fan.ron",
    "bubble_coral.ron",
    "bubble_coral_block.ron",
    "bubble_coral_fan.ron",
    "cherry_branch.ron",
    "cherry_leaves.ron",
    "cherry_log.ron",
    "cherry_log_slab.ron",
    "cherry_planks.ron",
    "cherry_planks_fence.ron",
    "cherry_planks_slab.ron",
    "cherry_planks_stairs.ron",
    "coal_block.ron",
    "coal_ore.ron",
    "coarse_dirt.ron",
    "cobblestone.ron",
    "cobblestone_slab.ron",
    "cobblestone_stairs.ron",
    "cobblestone_wall.ron",
    "cobweb.ron",
    "conveyor_belt.ron",
    "copper_block.ron",
    "copper_ore.ron",
    "crying_obsidian.ron",
    "crystal_bud.ron",
    "dark_oak_branch.ron",
    "dark_oak_leaves.ron",
    "dark_oak_log.ron",
    "dark_oak_log_slab.ron",
    "dark_oak_planks.ron",
    "dark_oak_planks_fence.ron",
    "dark_oak_planks_slab.ron",
    "dark_oak_planks_stairs.ron",
    "dirt.ron",
    "dripstone_block.ron",
    "dripstone_spike.ron",
    "fan.ron",
    "fire_coral.ron",
    "fire_coral_block.ron",
    "fire_coral_fan.ron",
    "glass.ron",
    "glow_crystal.ron",
    "gold_block.ron",
    "gold_ore.ron",
    "grass_block.ron",
    "gravel.ron",
    "horn_coral.ron",
    "horn_coral_block.ron",
    "horn_coral_fan.ron",
    "ice.ron",
    "iron_block.ron",
    "iron_ore.ron",
    "jungle_branch.ron",
    "jungle_leaves.ron",
    "jungle_log.ron",
    "jungle_log_slab.ron",
    "jungle_planks.ron",
    "jungle_planks_fence.ron",
    "jungle_planks_slab.ron",
    "jungle_planks_stairs.ron",
    "kelp.ron",
    "kelp_plant.ron",
    "ladder.ron",
    "lava.ron",
    "lever.ron",
    "magma_block.ron",
    "mangrove_branch.ron",
    "mangrove_leaves.ron",
    "mangrove_log.ron",
    "mangrove_log_slab.ron",
    "mangrove_planks.ron",
    "mangrove_planks_fence.ron",
    "mangrove_planks_slab.ron",
    "mangrove_planks_stairs.ron",
    "moss_block.ron",
    "mossy_cobblestone.ron",
    "mud.ron",
    "oak_branch.ron",
    "oak_door.ron",
    "oak_leaves.ron",
    "oak_log.ron",
    "oak_log_slab.ron",
    "oak_planks.ron",
    "oak_planks_fence.ron",
    "oak_planks_gate.ron",
    "oak_planks_slab.ron",
    "oak_planks_stairs.ron",
    "oak_shelf.ron",
    "oak_signpost.ron",
    "obsidian.ron",
    "packed_ice.ron",
    "piston.ron",
    "piston_head.ron",
    "podzol.ron",
    "red_sandstone.ron",
    "sand.ron",
    "sandstone.ron",
    "seagrass.ron",
    "slime_block.ron",
    "snow_block.ron",
    "spruce_branch.ron",
    "spruce_leaves.ron",
    "spruce_log.ron",
    "spruce_log_slab.ron",
    "spruce_planks.ron",
    "spruce_planks_fence.ron",
    "spruce_planks_slab.ron",
    "spruce_planks_stairs.ron",
    "sticky_piston.ron",
    "sticky_piston_head.ron",
    "stone.ron",
    "stone_button.ron",
    "stone_pressure_plate.ron",
    "stone_slab.ron",
    "stone_spike.ron",
    "stone_stairs.ron",
    "stone_wall.ron",
    "tall_seagrass_lower.ron",
    "tall_seagrass_upper.ron",
    "tube_coral.ron",
    "tube_coral_block.ron",
    "tube_coral_fan.ron",
    "water.ron",
);

/// `content/mossholm_survival/block_tags/` (block tags, ADR 0040), sorted; kept equal to the
/// folder.
pub const GAME_TAG_FILES: &[(&str, &str)] = embed!("mossholm_survival", "block_tags":
    "signals.ron",
    "speleothems.ron",
    "stone.ron",
    "wood.ron",
);

/// `content/mossholm_survival/items/` (ADR 0023), sorted; kept equal to the folder.
pub const GAME_ITEM_FILES: &[(&str, &str)] = embed!("mossholm_survival", "items":
    "wooden_axe.ron",
    "wooden_hammer.ron",
    "wooden_hoe.ron",
    "wooden_pickaxe.ron",
    "wooden_shovel.ron",
    "wooden_sword.ron",
);

/// `content/mossholm_survival/bodies/` (ADR 0055), sorted; kept equal to the folder.
pub const GAME_BODY_FILES: &[(&str, &str)] = embed!("mossholm_survival", "bodies":
    "nimble.ron",
    "player.ron",
    "small.ron",
);

/// `content/mossholm_survival/families/` (block families, audit D05), sorted; kept equal to
/// the folder.
pub const GAME_FAMILY_FILES: &[(&str, &str)] = embed!("mossholm_survival", "families":
    "stone_and_wood.ron",
);

/// The `.mossmeta` files of `content/mossholm_survival/assets/textures/blocks/`, sorted; kept
/// equal to the folder.
pub const GAME_TEXTURE_META_FILES: &[(&str, &str)] = &[
    (
        "amber_block_side_glow.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/amber_block_side_glow.mossmeta"
        ),
    ),
    (
        "amber_block_top_glow.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/amber_block_top_glow.mossmeta"
        ),
    ),
    (
        "bookshelf.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/bookshelf.mossmeta"
        ),
    ),
    (
        "conveyor_belt_top.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/conveyor_belt_top.mossmeta"
        ),
    ),
    (
        "fan_front.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/fan_front.mossmeta"
        ),
    ),
    (
        "glass.mossmeta",
        include_str!("../../../content/mossholm_survival/assets/textures/blocks/glass.mossmeta"),
    ),
    (
        "kelp.mossmeta",
        include_str!("../../../content/mossholm_survival/assets/textures/blocks/kelp.mossmeta"),
    ),
    (
        "kelp_plant.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/kelp_plant.mossmeta"
        ),
    ),
    (
        "lava_flow.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/lava_flow.mossmeta"
        ),
    ),
    (
        "lava_still.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/lava_still.mossmeta"
        ),
    ),
    (
        "magma_block.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/magma_block.mossmeta"
        ),
    ),
    (
        "red_sandstone.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/red_sandstone.mossmeta"
        ),
    ),
    (
        "sandstone.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/sandstone.mossmeta"
        ),
    ),
    (
        "seagrass.mossmeta",
        include_str!("../../../content/mossholm_survival/assets/textures/blocks/seagrass.mossmeta"),
    ),
    (
        "tall_seagrass_bottom.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/tall_seagrass_bottom.mossmeta"
        ),
    ),
    (
        "tall_seagrass_top.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/tall_seagrass_top.mossmeta"
        ),
    ),
    (
        "water_flow.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/water_flow.mossmeta"
        ),
    ),
    (
        "water_still.mossmeta",
        include_str!(
            "../../../content/mossholm_survival/assets/textures/blocks/water_still.mossmeta"
        ),
    ),
];

/// The file names of `content/mossholm_survival/assets/textures/blocks/`, sorted, without the
/// `.mossmeta` files; kept equal to the folder.
pub const GAME_TEXTURE_FILES: &[&str] = &[
    "acacia_leaves.png",
    "acacia_log_side.png",
    "acacia_log_top.png",
    "acacia_planks.png",
    "amber_block_side.png",
    "amber_block_side_glow.png",
    "amber_block_top.png",
    "amber_block_top_glow.png",
    "amethyst_block.png",
    "andesite.png",
    "andesite_coal_ore.png",
    "andesite_copper_ore.png",
    "andesite_gold_ore.png",
    "andesite_iron_ore.png",
    "bedrock.png",
    "birch_leaves.png",
    "birch_log_side.png",
    "birch_log_top.png",
    "birch_planks.png",
    "blue_ice.png",
    "bookshelf.png",
    "brain_coral.png",
    "brain_coral_block.png",
    "brain_coral_fan.png",
    "bubble_coral.png",
    "bubble_coral_block.png",
    "bubble_coral_fan.png",
    "calcite.png",
    "calcite_coal_ore.png",
    "calcite_copper_ore.png",
    "calcite_gold_ore.png",
    "calcite_iron_ore.png",
    "cherry_leaves.png",
    "cherry_log_side.png",
    "cherry_log_top.png",
    "cherry_planks.png",
    "clay.png",
    "coal_block.png",
    "coal_ore.png",
    "coarse_dirt.png",
    "cobblestone.png",
    "cobweb.png",
    "conveyor_belt_side.png",
    "conveyor_belt_top.png",
    "copper_block.png",
    "copper_ore.png",
    "crying_obsidian.png",
    "dark_oak_leaves.png",
    "dark_oak_log_side.png",
    "dark_oak_log_top.png",
    "dark_oak_planks.png",
    "diorite.png",
    "diorite_coal_ore.png",
    "diorite_copper_ore.png",
    "diorite_gold_ore.png",
    "diorite_iron_ore.png",
    "dirt.png",
    "dripstone_block.png",
    "dripstone_spike_base.png",
    "dripstone_spike_middle.png",
    "dripstone_spike_tip.png",
    "fan_front.png",
    "fan_side.png",
    "fire_coral.png",
    "fire_coral_block.png",
    "fire_coral_fan.png",
    "glass.png",
    "gold_block.png",
    "gold_ore.png",
    "granite.png",
    "granite_coal_ore.png",
    "granite_copper_ore.png",
    "granite_gold_ore.png",
    "granite_iron_ore.png",
    "grass_block_side_overlay.png",
    "grass_block_top.png",
    "gravel.png",
    "horn_coral.png",
    "horn_coral_block.png",
    "horn_coral_fan.png",
    "ice.png",
    "iron_block.png",
    "iron_ore.png",
    "jungle_leaves.png",
    "jungle_log_side.png",
    "jungle_log_top.png",
    "jungle_planks.png",
    "kelp.png",
    "kelp_plant.png",
    "ladder.png",
    "lava_flow.png",
    "lava_still.png",
    "lever.png",
    "magma_block.png",
    "mangrove_leaves.png",
    "mangrove_log_side.png",
    "mangrove_log_top.png",
    "mangrove_planks.png",
    "moss_block.png",
    "mossy_cobblestone.png",
    "mud.png",
    "oak_door_bottom.png",
    "oak_door_bottom_back.png",
    "oak_door_top.png",
    "oak_door_top_back.png",
    "oak_leaves.png",
    "oak_log_side.png",
    "oak_log_top.png",
    "oak_planks.png",
    "obsidian.png",
    "packed_ice.png",
    "piston_arm.png",
    "piston_arm_down.png",
    "piston_arm_left.png",
    "piston_arm_right.png",
    "piston_bottom.png",
    "piston_inner.png",
    "piston_side.png",
    "piston_side_down.png",
    "piston_side_left.png",
    "piston_side_right.png",
    "piston_top.png",
    "piston_top_sticky.png",
    "podzol_side.png",
    "podzol_top.png",
    "red_sandstone.png",
    "red_sandstone_bottom.png",
    "red_sandstone_top.png",
    "sand.png",
    "sandstone.png",
    "sandstone_bottom.png",
    "sandstone_top.png",
    "seagrass.png",
    "slime_block.png",
    "snow.png",
    "spruce_leaves.png",
    "spruce_log_side.png",
    "spruce_log_top.png",
    "spruce_planks.png",
    "stone.png",
    "stone_spike_base.png",
    "stone_spike_middle.png",
    "stone_spike_tip.png",
    "tall_seagrass_bottom.png",
    "tall_seagrass_top.png",
    "tube_coral.png",
    "tube_coral_block.png",
    "tube_coral_fan.png",
    "tuff.png",
    "tuff_coal_ore.png",
    "tuff_copper_ore.png",
    "tuff_gold_ore.png",
    "tuff_iron_ore.png",
    "water_flow.png",
    "water_still.png",
];

/// The shipped packs as the server loads them: the engine pack, then the game pack.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test support only (feature `test-support`): the shipped packs always load, \
              which `game_content`'s own tests check"
)]
pub fn shipped() -> crate::LoadedPacks {
    crate::load_packs(&[
        crate::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: ENGINE_BLOCK_FILES,
            tag_files: &[],
            item_files: &[],
            body_files: &[],
        },
        crate::PackSource {
            dir: GAME_DIR,
            manifest: GAME_MANIFEST,
            block_files: GAME_BLOCK_FILES,
            tag_files: GAME_TAG_FILES,
            item_files: GAME_ITEM_FILES,
            body_files: GAME_BODY_FILES,
        },
    ])
    .expect("the shipped packs load")
}

/// The registry of the shipped packs ([`shipped`]).
#[must_use]
pub fn shipped_registry() -> game_voxel::BlockRegistry {
    shipped().registry
}

/// The rules of the shipped packs' fluids ([`shipped`]), by block type name.
#[must_use]
pub fn shipped_fluids() -> std::collections::BTreeMap<String, crate::FluidRule> {
    shipped().fluids
}

/// The engine pack and the game pack with `game_block_files` in place of its `blocks/` (a test
/// adding or removing a game block: start from [`GAME_BLOCK_FILES`]; a file `x.ron` is the
/// block `mossholm_survival:x`).
pub fn shipped_with<S: AsRef<str>>(
    game_block_files: &[(S, S)],
) -> Result<crate::LoadedPacks, crate::LoadError> {
    let engine: Vec<(&str, &str)> = ENGINE_BLOCK_FILES.to_vec();
    let game: Vec<(&str, &str)> = game_block_files
        .iter()
        .map(|(name, src)| (name.as_ref(), src.as_ref()))
        .collect();
    crate::load_packs(&[
        crate::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &engine,
            tag_files: &[],
            item_files: &[],
            body_files: &[],
        },
        crate::PackSource {
            dir: GAME_DIR,
            manifest: GAME_MANIFEST,
            block_files: &game,
            tag_files: GAME_TAG_FILES,
            item_files: GAME_ITEM_FILES,
            body_files: GAME_BODY_FILES,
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

/// The game pack's looks, as [`crate::PackLooks`] for [`crate::load_appearances`].
#[must_use]
pub fn game_looks() -> crate::PackLooks<'static, &'static str> {
    crate::PackLooks {
        dir: GAME_DIR,
        id: GAME_PACK_ID,
        appearance_files: GAME_APPEARANCE_FILES,
        texture_files: GAME_TEXTURE_FILES,
        texture_meta_files: GAME_TEXTURE_META_FILES,
        tags: &GAME_TAGS,
    }
}

/// Every block tag of the shipped packs.
static GAME_TAGS: std::sync::LazyLock<std::collections::BTreeMap<String, crate::BlockTag>> =
    std::sync::LazyLock::new(|| shipped().tags);

/// A `worldgen.ron` text without its `features` section (the shipped oaks of step W5) and what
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

    /// `(file name, contents)` of a folder of a pack of `content/`, dotfiles left out, sorted.
    fn on_disk(folder: &str, read: bool) -> Vec<(String, String)> {
        let dir = format!("{}/../../content/{folder}", env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<(String, String)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                let contents = if read {
                    std::fs::read_to_string(&path).unwrap()
                } else {
                    String::new()
                };
                (name, contents)
            })
            .filter(|(name, _)| !name.starts_with('.'))
            .collect();
        files.sort();
        files
    }

    fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files
            .iter()
            .map(|&(name, src)| (name.to_owned(), src.to_owned()))
            .collect()
    }

    /// The one place this crate touches the disk, in a test: the embedded lists must be the
    /// folders, so a file added on disk and forgotten here fails loudly.
    #[test]
    fn embeds_every_shipped_block_file() {
        assert_eq!(owned(ENGINE_BLOCK_FILES), on_disk("mossholm/blocks", true));
        assert_eq!(
            owned(GAME_BLOCK_FILES),
            on_disk("mossholm_survival/blocks", true)
        );
    }

    #[test]
    fn embeds_every_shipped_appearance_file() {
        assert_eq!(
            owned(GAME_APPEARANCE_FILES),
            on_disk("mossholm_survival/assets/blocks", true)
        );
    }

    #[test]
    fn embeds_every_shipped_tag_file() {
        assert_eq!(
            owned(GAME_TAG_FILES),
            on_disk("mossholm_survival/block_tags", true)
        );
    }

    #[test]
    fn embeds_every_shipped_item_file() {
        assert_eq!(
            owned(GAME_ITEM_FILES),
            on_disk("mossholm_survival/items", true)
        );
    }

    #[test]
    fn embeds_every_shipped_body_file() {
        assert_eq!(
            owned(GAME_BODY_FILES),
            on_disk("mossholm_survival/bodies", true)
        );
    }

    #[test]
    fn embeds_every_shipped_family_file() {
        assert_eq!(
            owned(GAME_FAMILY_FILES),
            on_disk("mossholm_survival/families", true)
        );
    }

    #[test]
    fn lists_every_shipped_texture() {
        let names: Vec<String> = on_disk("mossholm_survival/assets/textures/blocks", false)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let (meta, names): (Vec<String>, Vec<String>) = names
            .into_iter()
            .partition(|name| name.ends_with(".mossmeta"));
        assert_eq!(GAME_TEXTURE_FILES, names);
        let listed: Vec<&str> = GAME_TEXTURE_META_FILES
            .iter()
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(listed, meta);
    }
}
