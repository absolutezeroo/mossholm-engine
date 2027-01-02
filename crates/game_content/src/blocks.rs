//! `blocks/<name>.ron`: block definitions (one per file), their validation, and the `core`
//! registry; a world's own ids from its persisted name table (`ids.rs`, ADR 0009).

mod components;
mod drops;
mod idle;
mod ids;
mod packs;
mod positions;
mod properties;
mod shapes;
mod tags;
mod validate;

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    ContentError, LoadError, file_stem,
    pack::{ENGINE_PACK_ID, PackManifest},
    parse_ron_borrowed,
};
use game_voxel::{
    AIR_NAME, BlockFlags, BlockRegistry,
    registry::{BlockDef, BlockTypeDef},
};

pub(crate) use components::state_values;
pub use components::{
    BadLanding, BodyDeed, CollapseOwns, CollapseRule, Component, Condition, ContainerSide, Counted,
    EXTENDED, FLUID_AMOUNTS, FallRule, Family, Flooding, FluidContact, FluidMotionSpec,
    FluidOutcome, FluidOutcomes, FluidReaction, FluidRenewal, FluidRule, FluidSide,
    FluidSourceState, FluidSpread, FluidSpreadRule, FluidTurns, HURTS_MS_RANGE, Hears, Hurts,
    InFluid, LEADS_MS_RANGE, Leads, LeadsFor, LeadsTo, MAX_BODY_REACH, MAX_COLLAPSE_CELLS,
    MAX_COMPONENT_BYTES, MAX_COMPONENTS, MAX_CONTAINER_SIDES, MAX_COVERS, MAX_EFFECT_NAME_BYTES,
    MAX_FALL_DELAY_MS, MAX_FALL_DISTANCE, MAX_FALL_SPAN, MAX_FLUID_DELAY_MS, MAX_MOVED, MAX_NEAR,
    MAX_NEAR_CELLS, MAX_OWNED_BLOCKS, MAX_PARAM_DEPTH, MAX_PERMUTATIONS, MAX_PUSH_REACH,
    MAX_PUSH_STRENGTH, MAX_RESERVOIR_SIDES, MAX_RESPONSE_ACTIONS, MAX_RESPONSE_NAMES,
    MAX_RESPONSE_TEST_DEPTH, MAX_RESPONSE_TESTS, MAX_RESPONSES, MAX_REVERT_MS, MAX_SENSED_AWAY,
    MAX_SENSED_CELLS, MAX_SENSED_KEEPS_MS, MAX_SENSED_NAMES, MAX_SENSED_SIDE, MAX_SENSED_SPEED,
    MAX_SENSED_STEPS, MAX_SIGNAL, MAX_SIGNAL_CHANGES, MAX_SIGNAL_DELAY_MS, MAX_SIGNAL_DELAYS,
    MAX_SIGNAL_GIVES, MAX_SIGNAL_READS, MAX_SPREAD_MS, MAX_SPREAD_READS, MAX_THROWN_TIMES,
    MAX_TIMED_JITTER, MAX_TIMED_MS, MAX_TIMED_PERCENT, MAX_TIMED_SPEEDS, MAX_WORD_BYTES,
    MAX_WORKED_RULES, MIN_REVERT_MS, MIN_SPREAD_MS, MIN_TIMED_MS, MatchRule, Matches, MoveRule,
    Movers, MovingBlock, NetworkOffer, Networks, Passes, Permutation, Placed, PourRule,
    PushReaction, Pushed, PusherRule, PusherState, Pushes, ReservoirRule, ReservoirSide,
    ReservoirSideRule, Reservoirs, Responds, Response, ResponseAction, ResponseBodies,
    ResponseChange, ResponseEvent, ResponseRule, ResponseTest, RevertRule, SOURCE_AMOUNT, Scope,
    ScriptParam, ScriptedBlock, SenseRule, Senses, Shown, SideRule, SidedBlock, SignalCarried,
    SignalCarries, SignalCompared, SignalCompares, SignalDelay, SignalGiven, SignalGives,
    SignalRead, SignalReads, SignalRule, Signals, SpreadReach, SpreadRule, Spreads, StateTouch,
    Steps, Sticks, SupportSide, Timed, TimedEnd, TimedRule, TimedSpan, TimedSpeed, TypeResponses,
    WORK_SPEEDS, WorkGauge, WorkedAbove, WorkedRule, WorkingBlock, load_moved, load_reservoirs,
    load_sensed, scope,
};
pub use drops::{
    ALWAYS, BlockDrops, Drops, LootChoice, LootCount, LootEntry, LootTool, LootWhen,
    MAX_DROPS_BYTES, MAX_LOOT_ENTRIES, MAX_LOOT_ITEMS, MAX_LOOT_WEIGHT, ToolOfClass, Way,
};
pub(crate) use drops::{Gives, problems as loot_problems};
pub use idle::{IdleComponent, idle_components};
pub(crate) use ids::read_value;
pub use ids::{
    BlockTableError, HowResolved, Resolution, UNKNOWN_BLOCK_COLOR, WorldBlocks, assign_block_ids,
};
pub use packs::{
    ChosenPacks, FormerIds, LoadedPacks, PackChoice, PackSource, PackTexts, ServerRules,
    add_ons_of, block_tags, choose_game, choose_packs, game_pack_of, load_order, load_packs,
    packs_left_out, packs_made_for, parse_manifests,
};
pub use properties::PropertyKind;
pub use shapes::{LocalFace, ShapeSpec, SupportSpec};
pub(crate) use shapes::{fine_turn_of, is_flipped, orientation_of, tapered_part, turn_of};
pub use tags::{BlockTag, NamedTags};
pub use validate::validate;

/// The render bucket of a block (ADR 0022 stage D, amendment of 2026-12-20): `opaque` (the
/// default) or `cutout`, whose textures' transparent texels are holes (leaves). A cutout block
/// is never `opaque`: it hides none of its neighbours' faces. One drawn blended is a look alone:
/// `opaque: false` here, and `translucent` in its appearance file.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Render {
    #[default]
    Opaque,
    Cutout,
}

/// Whether a block's file makes an item of it (ADR 0023): one that is placeable does, unless it
/// says `item: none`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockItem {
    #[default]
    Made,
    None,
}

/// One block, the contents of `blocks/<name>.ron` (ADR 0011, amendment of 2026-12-08):
///
/// ```ron
/// // content/mymod/blocks/floor.ron: the block `mymod:floor`
/// (breakable: false, placeable: false, color: (48, 48, 52))
/// ```
///
/// The full name is **derived from the path**, `<pack id>:<file stem>`, so the file has no
/// `name` field (writing one is an unknown-field error): file and name can never disagree.
/// Omitted flags default to a standard full cube (all `true`); `color` is required.
///
/// How the block *looks* is not here: textures live in the client-side appearance file
/// `assets/blocks/<name>.ron` (ADR 0022, [`AppearanceEntry`](crate::appearance::AppearanceEntry)).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockEntry {
    /// `namespace:path`, from the file name ([`load_engine_pack`]).
    pub name: String,
    /// The file, as messages name it (`content/mymod/blocks/floor.ron`).
    pub file: String,
    pub solid: bool,
    pub opaque: bool,
    pub breakable: bool,
    pub placeable: bool,
    /// Whether it makes a block item (ADR 0023).
    pub item: BlockItem,
    /// What mining it takes (ADR 0021 and 0023); `None`: it breaks at once.
    pub mining: Option<game_voxel::mining::Mining>,
    /// What it gives when it goes; `None`: itself.
    pub drops: Option<BlockDrops>,
    /// The render bucket (ADR 0022 stage D): `BlockFlags::CUTOUT` on every state when cutout.
    pub render: Render,
    /// Map colour, sRGB 0-255: one colour per block for maps (the `worldmap` example, a
    /// future minimap) and other flat uses; terrain rendering uses the textures instead.
    pub color: [u8; 3],
    /// The block's properties (ADR 0033), by name; none for a block without states.
    /// Those its traits generate are not here ([`Component`]).
    pub properties: BTreeMap<String, PropertyKind>,
    /// The default state's values, by property name; a property left out takes its first
    /// value.
    pub default: BTreeMap<String, String>,
    /// Block names (`namespace:path`, any namespace) this block replaces: rows of a
    /// world's table under these names resolve to this block. Never a block a loaded pack
    /// defines, never claimed by two blocks, of one pack or of two.
    pub aliases: Vec<String>,
    /// Former names of its properties, each with the name it has today: `{ "open": "opened" }`.
    pub property_aliases: BTreeMap<String, String>,
    /// Removed values and the current value their keys resolve to, by property:
    /// `{ "facing": { "north_east": "north" } }`.
    pub value_aliases: BTreeMap<String, BTreeMap<String, String>>,
    /// The block tags it joins (ADR 0040): tags of its own pack or of a pack it hard-depends
    /// on, each declared by a `tags/blocks/` file; checked by the pack set's loader.
    pub tags: Vec<String>,
    /// The block's components (ADR 0033), in file order.
    pub components: Vec<Placed>,
    /// Components for some states only.
    pub permutations: Vec<Permutation>,
}

impl BlockEntry {
    /// Whether it makes an item of its own name, which places it (ADR 0023).
    fn makes_item(&self) -> bool {
        self.placeable && self.item == BlockItem::Made && self.name != AIR_NAME
    }

    /// The block's type: its properties and default (every error found otherwise).
    fn block_type(&self) -> Result<BlockTypeDef, Vec<ContentError>> {
        properties::block_type(self)
    }

    /// The definitions of every state of `def` (this block's type), in state index order:
    /// the block's flags and colour, `REPLACEABLE` where the state's components hold
    /// `replaceable`, `PLACEABLE` only on the default state (ADR 0033); `SOLID`
    /// from the state's collision when the type declares shapes (ADR 0034
    /// decision 3), else from the file's `solid`; `OPAQUE` from the file's `opaque`, except on
    /// a branching block thinner than its cell.
    fn state_defs(&self, def: &BlockTypeDef) -> Vec<BlockDef> {
        let flag = |on: bool, f: BlockFlags| if on { f } else { BlockFlags::default() };
        let default = default_index(def);
        def.state_keys()
            .into_iter()
            .enumerate()
            .map(|(index, key)| {
                let replaceable = components::of_state(self, def, index)
                    .iter()
                    .any(|component| matches!(component, Component::Replaceable));
                BlockDef {
                    name: key,
                    flags: flag(
                        def.shapes
                            .get(index)
                            .map_or(self.solid, |shapes| !shapes.collision.is_empty()),
                        BlockFlags::SOLID,
                    )
                    .union(flag(
                        self.opaque && fills_its_cell(def, index),
                        BlockFlags::OPAQUE,
                    ))
                    .union(flag(self.breakable, BlockFlags::BREAKABLE))
                    .union(flag(
                        self.placeable && index == default,
                        BlockFlags::PLACEABLE,
                    ))
                    .union(flag(replaceable, BlockFlags::REPLACEABLE))
                    .union(flag(self.render == Render::Cutout, BlockFlags::CUTOUT))
                    .union(flag(components::is_fluid(self), BlockFlags::LIQUID)),
                    color: self.color,
                }
            })
            .collect()
    }
}

/// Whether state `index` of `def` may be opaque: any state but a branching block thinner
/// than its cell (light, the sky and sight pass beside it).
fn fills_its_cell(def: &BlockTypeDef, index: usize) -> bool {
    def.branching.as_ref().is_none_or(|branching| {
        branching.radii.get(index).copied() == Some(game_voxel::shape::MAX_BRANCH_RADIUS)
    })
}

/// The state index of `def`'s default state (the last property varies fastest).
fn default_index(def: &BlockTypeDef) -> usize {
    def.properties
        .iter()
        .zip(&def.default)
        .fold(0, |index, (property, value)| {
            index * property.values.len() + usize::from(*value)
        })
}

/// The block file `source` reduced to the tags it names, still a block file: what a client
/// reads of a server's blocks (`crate::assets::served_form`).
pub(crate) fn tags_alone(source: &str) -> Result<String, crate::ParseError> {
    let file = parse_ron_borrowed::<components::BlockFile<'_>>(source)?;
    // A RON list of strings is written as Rust writes it.
    Ok(format!("(color: (0, 0, 0), tags: {:?})\n", file.tags))
}

/// Parses every block file, deriving each name from its file name; returns the blocks that
/// parsed and an error per bad file, naming it (`{pack_dir}/blocks/floor.ron:3:5: ...`).
fn parse_block_files<S: AsRef<str>>(
    pack: &PackManifest,
    pack_dir: &str,
    files: &[(S, S)],
) -> (Vec<BlockEntry>, Vec<ContentError>) {
    let (mut blocks, mut errors) = (Vec::new(), Vec::new());
    for (path, src) in files {
        let path = path.as_ref();
        let file = format!("{pack_dir}/blocks/{path}");
        let Some(stem) = file_stem(path, "ron") else {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            continue;
        };
        let src = src.as_ref();
        let shell = match parse_ron_borrowed::<components::BlockFile<'_>>(src) {
            Ok(shell) => shell,
            Err(error) => {
                errors.push(ContentError::Parse { file, error });
                continue;
            }
        };
        let mining = shell.mining.map(game_voxel::mining::Mining::from);
        if mining.as_ref().is_some_and(|mining| !mining.is_valid()) {
            errors.push(ContentError::InvalidMining { file });
            continue;
        }
        let drops = match shell.drops.map(|raw| drops::read(&file, src, raw)) {
            Some(Err(error)) => {
                errors.push(error);
                None
            }
            Some(Ok(drops)) => Some(drops),
            None => None,
        };
        match components::components_of(&file, src, &shell.components, shell.permutations) {
            Ok((components, permutations)) => blocks.push(BlockEntry {
                name: format!("{}:{stem}", pack.id),
                file,
                solid: shell.solid,
                opaque: shell.opaque,
                breakable: shell.breakable,
                placeable: shell.placeable,
                item: shell.item,
                mining,
                drops,
                render: shell.render,
                color: shell.color,
                properties: shell.properties,
                default: shell.default,
                aliases: shell.aliases,
                property_aliases: shell.property_aliases,
                value_aliases: shell.value_aliases,
                tags: shell.tags,
                components,
                permutations,
            }),
            Err(found) => errors.extend(found),
        }
    }
    (blocks, errors)
}

/// Builds the registry from the engine pack alone.
///
/// Id order: `mossholm:air` is `BlockId(0)`, the other blocks follow **sorted by name** (never
/// file or `HashMap` order), so the same content always gives the same ids. These are the
/// **content's** ids, and the order new names join a world in: a world runs with the ids of
/// its own persisted name table ([`assign_block_ids`]), where adding a block never shifts the
/// others.
pub fn build_engine_registry(
    pack: &PackManifest,
    blocks: &[BlockEntry],
) -> Result<BlockRegistry, LoadError> {
    build_engine_registry_after(Vec::new(), pack, blocks)
}

/// [`build_engine_registry`], reporting `errors` (found earlier, such as bad files) together
/// with its own.
fn build_engine_registry_after(
    mut errors: Vec<ContentError>,
    pack: &PackManifest,
    blocks: &[BlockEntry],
) -> Result<BlockRegistry, LoadError> {
    errors.extend(validate(pack, blocks));
    if pack.id != ENGINE_PACK_ID {
        errors.push(ContentError::NotEngine(pack.id.clone()));
    } else if !blocks.iter().any(|b| b.name == AIR_NAME) {
        errors.push(ContentError::MissingAir);
    }
    build_registry(errors, &[(pack, blocks)], &BTreeMap::new())
}

/// The former names (`aliases` and `former_ids`) of `types` that another of them has today or
/// claims too, whatever packs they come from: a world's rows under such a name would become
/// blocks of the pack loaded first, without a word. One a pack's own check refused (`told`) is
/// not reported again.
fn contested_aliases(types: &[BlockTypeDef], told: &[ContentError]) -> Vec<ContentError> {
    let names: BTreeSet<&str> = types.iter().map(|def| def.name.as_str()).collect();
    let mut claimed: BTreeMap<&str, &str> = BTreeMap::new();
    let mut errors = Vec::new();
    for def in types {
        for alias in &def.aliases {
            let refused = |error: &ContentError| matches!(error, ContentError::InvalidAlias { alias: name, .. } if name == alias);
            if told.iter().any(refused) {
                continue;
            }
            if names.contains(alias.as_str()) {
                errors.push(ContentError::InvalidAlias {
                    block: def.name.clone(),
                    alias: alias.clone(),
                    reason: "another block has this name",
                });
            } else if let Some(first) = claimed.insert(alias, &def.name) {
                errors.push(ContentError::SharedAlias {
                    alias: alias.clone(),
                    first: first.to_owned(),
                    second: def.name.clone(),
                });
            }
        }
    }
    errors
}

/// The registry of `packs`' blocks, each pack already validated (`errors` holds what was found
/// so far, reported with this function's own). Id order: `mossholm:air` first, then each pack
/// in the order given (the load order), a pack's blocks sorted by name (never file or
/// `HashMap` order).
fn build_registry(
    mut errors: Vec<ContentError>,
    packs: &[(&PackManifest, &[BlockEntry])],
    tags: &BTreeMap<String, BlockTag>,
) -> Result<BlockRegistry, LoadError> {
    let mut sorted: Vec<(&PackManifest, &BlockEntry)> = Vec::new();
    if let Some(air) = packs
        .iter()
        .find_map(|&(pack, blocks)| Some((pack, blocks.iter().find(|b| b.name == AIR_NAME)?)))
    {
        sorted.push(air);
    }
    for &(pack, blocks) in packs {
        let mut own: Vec<&BlockEntry> = blocks.iter().filter(|b| b.name != AIR_NAME).collect();
        own.sort_by(|a, b| a.name.cmp(&b.name));
        sorted.extend(own.into_iter().map(|block| (pack, block)));
    }
    let mut types = Vec::with_capacity(sorted.len());
    for (pack, block) in &sorted {
        match block.block_type() {
            Ok(mut def) => {
                // The pack's former ids: `former:path` resolves to this block.
                if let Some((_, path)) = block.name.split_once(':') {
                    for former in &pack.former_ids {
                        let alias = format!("{former}:{path}");
                        if !def.aliases.contains(&alias) {
                            def.aliases.push(alias);
                        }
                    }
                }
                types.push(def);
            }
            Err(found) => errors.extend(found),
        }
    }
    let contested = contested_aliases(&types, &errors);
    errors.extend(contested);
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    // Each block's states together, in state index order (ADR 0033).
    let defs: Vec<BlockDef> = sorted
        .iter()
        .zip(&types)
        .flat_map(|((_, block), def)| block.state_defs(def))
        .collect();
    let entries = sorted.iter().map(|(_, block)| *block);
    if let Some(error) = validate::too_many_named(entries, types.len(), defs.len()) {
        return Err(LoadError::Invalid(vec![error]));
    }
    // ADR 0040: the tags a type's `on` names (`#ns:tag`), which shared code reads, go into the
    // registry (and so its snapshot); the others stay with the loader.
    let named: BTreeSet<&str> = types
        .iter()
        .flat_map(|def| &def.support_on)
        .filter_map(|name| name.strip_prefix('#'))
        .collect();
    let tag_defs: Vec<game_voxel::registry::BlockTagDef> = tags
        .iter()
        .filter(|(id, _)| named.contains(id.as_str()))
        .map(|(id, tag)| game_voxel::registry::BlockTagDef {
            name: id.clone(),
            members: tag.members.iter().cloned().collect(),
        })
        .collect();
    // The snapshot's bound (one membership per id over the tags it carries): what loads here
    // always makes a snapshot clients accept.
    let memberships: usize = tag_defs.iter().map(|tag| tag.members.len()).sum();
    if memberships > defs.len() {
        return Err(LoadError::Invalid(vec![ContentError::OutOfRange {
            at: "tags/blocks".to_owned(),
            expected: "the tags `on` lists name hold at most one member per block id in all",
        }]));
    }
    Ok(BlockRegistry::with_types_and_tags(defs, types, tag_defs)?)
}

/// Parses, validates and builds the `core` registry from the contents of `pack.ron` and of
/// the files of its `blocks/` folder. No I/O: the caller reads the disk.
///
/// - `pack_dir` is only used in messages (`content/mossholm`): errors name
///   `{pack_dir}/pack.ron` and `{pack_dir}/blocks/<path>`.
/// - `block_files` holds `(path relative to blocks/, contents)` pairs. Every entry must be
///   `[a-z0-9_]+.ron`: the caller passes everything it finds (a subfolder as `name/`), and a
///   bad name is an error here, not a silent skip. The only exception is dotfiles (editor swap
///   files, `.gitkeep`), which the caller leaves out of its listing.
/// - Ids do not depend on the order of `block_files` (see [`build_engine_registry`]); callers
///   still sort them so that errors come in a stable order.
/// - Every bad file and every rule violation is reported at once in [`LoadError::Invalid`].
pub fn load_engine_pack<S: AsRef<str>>(
    pack_dir: &str,
    manifest: &str,
    block_files: &[(S, S)],
) -> Result<BlockRegistry, LoadError> {
    load_engine_pack_with_sources(pack_dir, manifest, block_files).map(|loaded| loaded.registry)
}

/// A pack loaded with what its registry does not keep: its manifest
/// and each block type's source file. Never part of the registry, its snapshot or its content
/// hash: a client holds the server's registry and only learns the namespace; this is for
/// off-game tools (the content report).
#[derive(Clone, Debug)]
pub struct LoadedPack {
    pub registry: BlockRegistry,
    pub manifest: PackManifest,
    /// Each block type's file, by type name: the pack id, then the file's path inside the
    /// pack (`mymod/blocks/floor.ron`), the same on every machine whatever the folder.
    pub sources: BTreeMap<String, String>,
}

/// [`load_engine_pack`], also returning the manifest and each block type's file
/// ([`LoadedPack`]). Same arguments and errors.
pub fn load_engine_pack_with_sources<S: AsRef<str>>(
    pack_dir: &str,
    manifest: &str,
    block_files: &[(S, S)],
) -> Result<LoadedPack, LoadError> {
    let pack = crate::pack::parse_manifest(manifest).map_err(|error| LoadError::Manifest {
        file: format!("{pack_dir}/pack.ron"),
        error,
    })?;
    let (blocks, mut errors) = parse_block_files(&pack, pack_dir, block_files);
    // No tag files here: a block joining a tag needs the pack set's loader (ADR 0040).
    errors.extend(
        tags::resolve_tags(&[tags::PackTags {
            manifest: &pack,
            dir: pack_dir,
            blocks: &blocks,
            tags: &[],
        }])
        .1,
    );
    let registry = build_engine_registry_after(errors, &pack, &blocks).map_err(|error| {
        let source = PackSource {
            dir: pack_dir,
            manifest,
            block_files,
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
        };
        positions::placed(error, &[source], std::slice::from_ref(&pack))
    })?;
    let sources = blocks
        .iter()
        .map(|block| {
            // `parse_block_files` names it `{pack_dir}/blocks/{path}`: keep what follows the
            // folder, which does not depend on where the pack lies.
            let inside = block
                .file
                .strip_prefix(pack_dir)
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(&block.file);
            (block.name.clone(), format!("{}/{inside}", pack.id))
        })
        .collect();
    Ok(LoadedPack {
        registry,
        manifest: pack,
        sources,
    })
}

#[cfg(test)]
mod tests;
