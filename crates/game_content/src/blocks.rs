//! `blocks/<name>.ron`: block definitions (one per file), their validation, and the `core`
//! registry; a world's own ids from its persisted name table (`ids.rs`, ADR 0009).

mod components;
mod ids;
mod packs;
mod properties;
mod shapes;
mod tags;

use std::collections::{BTreeMap, BTreeSet};

use crate::{ContentError, ENGINE_PACK_ID, LoadError, PackManifest, file_stem, parse_ron_borrowed};
use game_voxel::{
    AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockTypeDef, MAX_BLOCK_NAME_LEN, is_valid_name,
};

pub use components::{
    BadLanding, CollapseOwns, CollapseRule, Component, Condition, EXTENDED, FallRule, Family,
    Flooding, FluidContact, FluidMotionSpec, FluidOutcome, FluidOutcomes, FluidReaction,
    FluidRenewal, FluidRule, FluidSide, FluidSourceState, FluidSpread, FluidSpreadRule, FluidTurns,
    InFluid, MAX_COLLAPSE_CELLS, MAX_COMPONENT_BYTES, MAX_COMPONENTS, MAX_COVERS,
    MAX_FALL_DELAY_MS, MAX_FALL_DISTANCE, MAX_FALL_SPAN, MAX_FLUID_DELAY_MS, MAX_NEAR,
    MAX_NEAR_CELLS, MAX_OWNED_BLOCKS, MAX_PARAM_DEPTH, MAX_PERMUTATIONS, MAX_PUSH_REACH,
    MAX_PUSH_STRENGTH, MAX_RESPONSE_ACTIONS, MAX_RESPONSE_NAMES, MAX_RESPONSE_TEST_DEPTH,
    MAX_RESPONSE_TESTS, MAX_RESPONSES, MAX_REVERT_MS, MAX_SPREAD_MS, MAX_SPREAD_READS,
    MAX_TIMED_JITTER, MAX_TIMED_MS, MAX_TIMED_PERCENT, MAX_TIMED_SPEEDS, MAX_WORD_BYTES,
    MIN_REVERT_MS, MIN_SPREAD_MS, MIN_TIMED_MS, Permutation, Placed, PushReaction, Pushed,
    PusherRule, PusherState, Pushes, Responds, Response, ResponseAction, ResponseChange,
    ResponseEvent, ResponseRule, ResponseTest, RevertRule, Scope, ScriptParam, SpreadReach,
    SpreadRule, Spreads, Sticks, SupportSide, Timed, TimedEnd, TimedRule, TimedSpan, TimedSpeed,
    TypeResponses, scope,
};
pub use ids::{
    BlockTableError, HowResolved, Resolution, UNKNOWN_BLOCK_COLOR, WorldBlocks, assign_block_ids,
};
pub use packs::{
    LoadedPacks, PackSource, block_tags, choose_game, game_pack_of, load_order, load_packs,
    pack_set, parse_manifests,
};
pub use properties::PropertyKind;
pub use shapes::{LocalFace, ShapeSpec, SupportSpec};
pub(crate) use shapes::{fine_turn_of, is_flipped, orientation_of, tapered_part, turn_of};
pub use tags::{BlockTag, NamedTags};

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
/// `assets/blocks/<name>.ron` (ADR 0022, [`AppearanceEntry`](crate::AppearanceEntry)).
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
    /// The render bucket (ADR 0022 stage D): `BlockFlags::CUTOUT` on every state when cutout.
    pub render: Render,
    /// Map colour, sRGB 0-255: one colour per block for maps (the `worldmap` example, a
    /// future minimap) and other flat uses; terrain rendering uses the textures instead.
    pub color: [u8; 3],
    /// The block's properties (step B1-3, ADR 0033), by name; none for a block without states.
    /// Those its traits generate are not here ([`Component`]).
    pub properties: BTreeMap<String, PropertyKind>,
    /// The default state's values, by property name; a property left out takes its first
    /// value.
    pub default: BTreeMap<String, String>,
    /// Block names (`namespace:path`, any namespace) this block replaces (step B1-4): rows of a
    /// world's table under these names resolve to this block. Never a block a loaded pack
    /// defines, never claimed by two blocks, of one pack or of two.
    pub aliases: Vec<String>,
    /// Removed values and the current value their keys resolve to, by property:
    /// `{ "facing": { "north_east": "north" } }`.
    pub value_aliases: BTreeMap<String, BTreeMap<String, String>>,
    /// The block tags it joins (ADR 0040): tags of its own pack or of a pack it hard-depends
    /// on, each declared by a `block_tags/` file; checked by the pack set's loader.
    pub tags: Vec<String>,
    /// The block's components (step B1-6a, ADR 0033), in file order.
    pub components: Vec<Placed>,
    /// Components for some states only.
    pub permutations: Vec<Permutation>,
}

impl BlockEntry {
    /// The block's type: its properties and default (every error found otherwise).
    fn block_type(&self) -> Result<BlockTypeDef, Vec<ContentError>> {
        properties::block_type(self)
    }

    /// The definitions of every state of `def` (this block's type), in state index order:
    /// the block's flags and colour, `REPLACEABLE` where the state's components hold
    /// `replaceable`, `PLACEABLE` only on the default state (step B1-6b, ADR 0033); `SOLID`
    /// from the state's collision when the type declares shapes (step B3-1b, ADR 0034
    /// decision 3), else from the file's `solid`; `OPAQUE` from the file's `opaque`, except on
    /// a branching block thinner than its cell (forests stage B2).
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
/// than its cell (forests stage B2: light, the sky and sight pass beside it).
fn fills_its_cell(def: &BlockTypeDef, index: usize) -> bool {
    def.branching.as_ref().is_none_or(|branching| {
        branching.radii.get(index).copied() == Some(game_voxel::MAX_BRANCH_RADIUS)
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
        match components::components_of(&file, src, &shell.components, shell.permutations) {
            Ok((components, permutations)) => blocks.push(BlockEntry {
                name: format!("{}:{stem}", pack.id),
                file,
                solid: shell.solid,
                opaque: shell.opaque,
                breakable: shell.breakable,
                placeable: shell.placeable,
                render: shell.render,
                color: shell.color,
                properties: shell.properties,
                default: shell.default,
                aliases: shell.aliases,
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

/// Checks the rules serde cannot, and returns **every** violation (empty = valid):
/// manifest and dependency ids, block names, namespace = pack id, duplicates.
#[must_use]
pub fn validate(pack: &PackManifest, blocks: &[BlockEntry]) -> Vec<ContentError> {
    let mut errors = Vec::new();
    pack.check(&mut errors);
    let mut seen = BTreeSet::new();
    for block in blocks {
        match block.name.split_once(':') {
            Some((ns, _)) if is_valid_name(&block.name) => {
                if ns != pack.id {
                    errors.push(ContentError::WrongNamespace {
                        name: block.name.clone(),
                        pack: pack.id.clone(),
                    });
                }
            }
            _ => errors.push(ContentError::InvalidName(block.name.clone())),
        }
        if block.name.len() > MAX_BLOCK_NAME_LEN {
            errors.push(ContentError::NameTooLong {
                name: block.name.clone(),
                len: block.name.len(),
            });
        }
        if !seen.insert(block.name.as_str()) {
            errors.push(ContentError::Duplicate(block.name.clone()));
        }
        if block.render == Render::Cutout && block.opaque {
            errors.push(ContentError::OpaqueCutout(block.name.clone()));
        }
        errors.extend(components::check(pack, block));
    }
    // The blocks a `requires_support` names in `on` (step B3-5a): blocks of the pack, each
    // once, and all lists together at most one name per block of the pack (the snapshot's
    // bound is one per id, and a pack has at least one id per block: what loads here always
    // makes a snapshot clients accept).
    let mut on_left = blocks.len();
    for block in blocks {
        for placed in &block.components {
            let Component::RequiresSupport { on, .. } = &placed.component else {
                continue;
            };
            for (index, name) in on.iter().enumerate() {
                // `#ns:tag` (ADR 0040) is checked by the pack set's loader.
                let problem = if name.starts_with('#') {
                    if name.len() > MAX_BLOCK_NAME_LEN {
                        Some(format!(
                            "`on` names a tag of {} bytes, past the {MAX_BLOCK_NAME_LEN} a name may have",
                            name.len()
                        ))
                    } else {
                        on.get(..index)
                            .is_some_and(|before| before.contains(name))
                            .then(|| format!("`on` names `{name}` twice"))
                    }
                } else if !seen.contains(name.as_str()) {
                    Some(format!(
                        "`on` names `{name}`, which is no block of the pack"
                    ))
                } else if on.get(..index).is_some_and(|before| before.contains(name)) {
                    Some(format!("`on` names `{name}` twice"))
                } else {
                    None
                };
                if let Some(message) = problem {
                    errors.push(ContentError::Component {
                        file: block.file.clone(),
                        line: placed.line,
                        col: placed.col,
                        at: "requires_support".to_owned(),
                        message,
                    });
                }
            }
            if let Some(left) = on_left.checked_sub(on.len()) {
                on_left = left;
            } else {
                on_left = 0;
                errors.push(ContentError::Component {
                    file: block.file.clone(),
                    line: placed.line,
                    col: placed.col,
                    at: "requires_support".to_owned(),
                    message: format!(
                        "the `on` lists of the pack name more blocks in all than the pack has \
                         ({}): name fewer",
                        blocks.len()
                    ),
                });
            }
        }
    }
    // The blocks a `collapse` owns (ADR 0045): blocks of the pack, each once, never a member
    // (a member falls by its links; owned, it would also go by stamps, twice).
    let members: BTreeSet<&str> = blocks
        .iter()
        .filter(|block| {
            block
                .components
                .iter()
                .any(|placed| matches!(placed.component, Component::Collapse { .. }))
        })
        .map(|block| block.name.as_str())
        .collect();
    for block in blocks {
        for placed in &block.components {
            let Component::Collapse {
                owns: Some(owns), ..
            } = &placed.component
            else {
                continue;
            };
            for (index, name) in owns.blocks.iter().enumerate() {
                let problem = if !seen.contains(name.as_str()) {
                    Some(format!(
                        "`owns` names `{name}`, which is no block of the pack"
                    ))
                } else if members.contains(name.as_str()) {
                    Some(format!(
                        "`owns` names `{name}`, a member of a structure: members fall by their links"
                    ))
                } else if owns
                    .blocks
                    .get(..index)
                    .is_some_and(|before| before.contains(name))
                {
                    Some(format!("`owns` names `{name}` twice"))
                } else {
                    None
                };
                if let Some(message) = problem {
                    errors.push(ContentError::Component {
                        file: block.file.clone(),
                        line: placed.line,
                        col: placed.col,
                        at: "collapse".to_owned(),
                        message,
                    });
                }
            }
        }
    }
    errors.extend(components::fall_name_problems(blocks));
    // Block aliases (step B1-4): valid names, never a defined block, claimed once.
    let mut claimed: BTreeMap<&str, &str> = BTreeMap::new();
    for block in blocks {
        for alias in &block.aliases {
            let problem = if !is_valid_name(alias) {
                Some("not a `namespace:path` name")
            } else if seen.contains(alias.as_str()) {
                Some("a block of the pack has this name")
            } else if claimed.insert(alias, &block.name).is_some() {
                Some("another block claims it too")
            } else {
                None
            };
            if let Some(reason) = problem {
                errors.push(ContentError::InvalidAlias {
                    block: block.name.clone(),
                    alias: alias.clone(),
                    reason,
                });
            }
        }
    }
    errors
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
    build_registry(errors, &[(pack.clone(), blocks.to_vec())], &BTreeMap::new())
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
    packs: &[(PackManifest, Vec<BlockEntry>)],
    tags: &BTreeMap<String, BlockTag>,
) -> Result<BlockRegistry, LoadError> {
    let mut sorted: Vec<(&PackManifest, &BlockEntry)> = Vec::new();
    if let Some(air) = packs
        .iter()
        .find_map(|(pack, blocks)| Some((pack, blocks.iter().find(|b| b.name == AIR_NAME)?)))
    {
        sorted.push(air);
    }
    for (pack, blocks) in packs {
        let mut own: Vec<&BlockEntry> = blocks.iter().filter(|b| b.name != AIR_NAME).collect();
        own.sort_by(|a, b| a.name.cmp(&b.name));
        sorted.extend(own.into_iter().map(|block| (pack, block)));
    }
    let mut types = Vec::with_capacity(sorted.len());
    for (pack, block) in &sorted {
        match block.block_type() {
            Ok(mut def) => {
                // The pack's former ids (step B1-4b): `former:path` resolves to this block.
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
    // ADR 0040: the tags a type's `on` names (`#ns:tag`), which shared code reads, go into the
    // registry (and so its snapshot); the others stay with the loader.
    let named: BTreeSet<&str> = types
        .iter()
        .flat_map(|def| &def.support_on)
        .filter_map(|name| name.strip_prefix('#'))
        .collect();
    let tag_defs: Vec<game_voxel::BlockTagDef> = tags
        .iter()
        .filter(|(id, _)| named.contains(id.as_str()))
        .map(|(id, tag)| game_voxel::BlockTagDef {
            name: id.clone(),
            members: tag.members.iter().cloned().collect(),
        })
        .collect();
    // The snapshot's bound (one membership per id over the tags it carries): what loads here
    // always makes a snapshot clients accept.
    let memberships: usize = tag_defs.iter().map(|tag| tag.members.len()).sum();
    if memberships > defs.len() {
        return Err(LoadError::Invalid(vec![ContentError::OutOfRange {
            at: "block_tags".to_owned(),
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

/// A pack loaded with what its registry does not keep (owner's audit V3, O01-b): its manifest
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
    let pack = crate::parse_manifest(manifest).map_err(|error| LoadError::Manifest {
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
    let registry = build_engine_registry_after(errors, &pack, &blocks)?;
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
mod tests {
    use super::*;
    use crate::parse_manifest;
    use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_BLOCK_FILES};
    use game_voxel::BlockId;

    fn core() -> PackManifest {
        // As the shipped manifest: the base pack was `core` before step B1-4b.
        parse_manifest(
            r#"(id: "mossholm", former_ids: ["core"], version: "0.1.0", api_version: 1)"#,
        )
        .unwrap()
    }

    fn entry(name: &str) -> BlockEntry {
        BlockEntry {
            name: name.to_owned(),
            solid: true,
            opaque: true,
            breakable: true,
            placeable: true,
            render: crate::blocks::Render::Opaque,
            color: [1, 2, 3],
            file: format!("{ENGINE_DIR}/blocks/test.ron"),
            properties: BTreeMap::new(),
            default: BTreeMap::new(),
            aliases: Vec::new(),
            value_aliases: BTreeMap::new(),
            tags: Vec::new(),
            components: Vec::new(),
            permutations: Vec::new(),
        }
    }

    /// `load_engine_pack` on the engine manifest and `files`.
    fn load(files: &[(&str, &str)]) -> Result<BlockRegistry, LoadError> {
        load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, files)
    }

    const AIR: (&str, &str) = ("air.ron", "(solid: false, color: (0, 0, 0))");

    /// Step B1-3: a block file with properties loads as one id per state, its states
    /// together in state index order, typed; a bad property fails with the others' errors.
    #[test]
    fn a_block_with_properties_loads_one_id_per_state() {
        let furnace = (
            "furnace.ron",
            r#"(color: (90, 90, 90), properties: { "aspect": enum(["north", "east"]), "lit": bool }, default: { "lit": "true" })"#,
        );
        let r = load(&[AIR, furnace, ("stone.ron", "(color: (1, 1, 1))")]).unwrap();
        let names: Vec<_> = r.iter().map(|(_, name, _, _)| name).collect();
        assert_eq!(
            names,
            [
                "mossholm:air",
                "mossholm:furnace[aspect=north,lit=false]",
                "mossholm:furnace[aspect=north,lit=true]",
                "mossholm:furnace[aspect=east,lit=false]",
                "mossholm:furnace[aspect=east,lit=true]",
                "mossholm:stone"
            ]
        );
        let block = r.type_of("mossholm:furnace").unwrap();
        assert_eq!(
            r.default_state(block).and_then(|id| r.name(id)),
            Some("mossholm:furnace[aspect=north,lit=true]")
        );
        let lit = r.property_id(block, "lit").unwrap();
        let first = r.id_of("mossholm:furnace[aspect=north,lit=false]").unwrap();
        assert_eq!(
            r.with_property(first, lit, 1),
            r.id_of("mossholm:furnace[aspect=north,lit=true]")
        );

        let bad = (
            "lamp.ron",
            r#"(color: (1, 1, 1), properties: { "lit": enum([]) })"#,
        );
        let Err(LoadError::Invalid(errors)) = load(&[AIR, bad, ("x.ron", "(colour: (1, 1, 1))")])
        else {
            panic!("expected errors");
        };
        assert_eq!(errors.len(), 2, "{errors:?}");
    }

    #[test]
    fn shipped_engine_pack_loads() {
        let r = crate::test_support::shipped_registry();
        let names: Vec<_> = r.iter().map(|(_, name, _, _)| name).collect();
        assert_eq!(
            names,
            [
                "mossholm:air",
                "mossholm_survival:acacia_branch[radius=1]",
                "mossholm_survival:acacia_branch[radius=2]",
                "mossholm_survival:acacia_branch[radius=3]",
                "mossholm_survival:acacia_branch[radius=4]",
                "mossholm_survival:acacia_branch[radius=5]",
                "mossholm_survival:acacia_branch[radius=6]",
                "mossholm_survival:acacia_branch[radius=7]",
                "mossholm_survival:acacia_branch[radius=8]",
                "mossholm_survival:acacia_leaves[placed=false]",
                "mossholm_survival:acacia_leaves[placed=true]",
                "mossholm_survival:acacia_log[axis=x]",
                "mossholm_survival:acacia_log[axis=y]",
                "mossholm_survival:acacia_log[axis=z]",
                "mossholm_survival:acacia_log_slab[half_cell=bottom]",
                "mossholm_survival:acacia_log_slab[half_cell=top]",
                "mossholm_survival:acacia_log_slab[half_cell=double]",
                "mossholm_survival:acacia_log_slab[half_cell=north]",
                "mossholm_survival:acacia_log_slab[half_cell=south]",
                "mossholm_survival:acacia_log_slab[half_cell=east]",
                "mossholm_survival:acacia_log_slab[half_cell=west]",
                "mossholm_survival:acacia_planks",
                "mossholm_survival:acacia_planks_fence",
                "mossholm_survival:acacia_planks_slab[half_cell=bottom]",
                "mossholm_survival:acacia_planks_slab[half_cell=top]",
                "mossholm_survival:acacia_planks_slab[half_cell=double]",
                "mossholm_survival:acacia_planks_slab[half_cell=north]",
                "mossholm_survival:acacia_planks_slab[half_cell=south]",
                "mossholm_survival:acacia_planks_slab[half_cell=east]",
                "mossholm_survival:acacia_planks_slab[half_cell=west]",
                "mossholm_survival:acacia_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:acacia_planks_stairs[facing=north,half=top]",
                "mossholm_survival:acacia_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:acacia_planks_stairs[facing=east,half=top]",
                "mossholm_survival:acacia_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:acacia_planks_stairs[facing=south,half=top]",
                "mossholm_survival:acacia_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:acacia_planks_stairs[facing=west,half=top]",
                "mossholm_survival:amber_lamp[lit=false]",
                "mossholm_survival:amber_lamp[lit=true]",
                "mossholm_survival:bedrock",
                "mossholm_survival:birch_branch[radius=1]",
                "mossholm_survival:birch_branch[radius=2]",
                "mossholm_survival:birch_branch[radius=3]",
                "mossholm_survival:birch_branch[radius=4]",
                "mossholm_survival:birch_branch[radius=5]",
                "mossholm_survival:birch_branch[radius=6]",
                "mossholm_survival:birch_branch[radius=7]",
                "mossholm_survival:birch_branch[radius=8]",
                "mossholm_survival:birch_leaves[placed=false]",
                "mossholm_survival:birch_leaves[placed=true]",
                "mossholm_survival:birch_log[axis=x]",
                "mossholm_survival:birch_log[axis=y]",
                "mossholm_survival:birch_log[axis=z]",
                "mossholm_survival:birch_log_slab[half_cell=bottom]",
                "mossholm_survival:birch_log_slab[half_cell=top]",
                "mossholm_survival:birch_log_slab[half_cell=double]",
                "mossholm_survival:birch_log_slab[half_cell=north]",
                "mossholm_survival:birch_log_slab[half_cell=south]",
                "mossholm_survival:birch_log_slab[half_cell=east]",
                "mossholm_survival:birch_log_slab[half_cell=west]",
                "mossholm_survival:birch_planks",
                "mossholm_survival:birch_planks_fence",
                "mossholm_survival:birch_planks_slab[half_cell=bottom]",
                "mossholm_survival:birch_planks_slab[half_cell=top]",
                "mossholm_survival:birch_planks_slab[half_cell=double]",
                "mossholm_survival:birch_planks_slab[half_cell=north]",
                "mossholm_survival:birch_planks_slab[half_cell=south]",
                "mossholm_survival:birch_planks_slab[half_cell=east]",
                "mossholm_survival:birch_planks_slab[half_cell=west]",
                "mossholm_survival:birch_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:birch_planks_stairs[facing=north,half=top]",
                "mossholm_survival:birch_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:birch_planks_stairs[facing=east,half=top]",
                "mossholm_survival:birch_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:birch_planks_stairs[facing=south,half=top]",
                "mossholm_survival:birch_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:birch_planks_stairs[facing=west,half=top]",
                "mossholm_survival:bookshelf",
                "mossholm_survival:cherry_branch[radius=1]",
                "mossholm_survival:cherry_branch[radius=2]",
                "mossholm_survival:cherry_branch[radius=3]",
                "mossholm_survival:cherry_branch[radius=4]",
                "mossholm_survival:cherry_branch[radius=5]",
                "mossholm_survival:cherry_branch[radius=6]",
                "mossholm_survival:cherry_branch[radius=7]",
                "mossholm_survival:cherry_branch[radius=8]",
                "mossholm_survival:cherry_leaves[placed=false]",
                "mossholm_survival:cherry_leaves[placed=true]",
                "mossholm_survival:cherry_log[axis=x]",
                "mossholm_survival:cherry_log[axis=y]",
                "mossholm_survival:cherry_log[axis=z]",
                "mossholm_survival:cherry_log_slab[half_cell=bottom]",
                "mossholm_survival:cherry_log_slab[half_cell=top]",
                "mossholm_survival:cherry_log_slab[half_cell=double]",
                "mossholm_survival:cherry_log_slab[half_cell=north]",
                "mossholm_survival:cherry_log_slab[half_cell=south]",
                "mossholm_survival:cherry_log_slab[half_cell=east]",
                "mossholm_survival:cherry_log_slab[half_cell=west]",
                "mossholm_survival:cherry_planks",
                "mossholm_survival:cherry_planks_fence",
                "mossholm_survival:cherry_planks_slab[half_cell=bottom]",
                "mossholm_survival:cherry_planks_slab[half_cell=top]",
                "mossholm_survival:cherry_planks_slab[half_cell=double]",
                "mossholm_survival:cherry_planks_slab[half_cell=north]",
                "mossholm_survival:cherry_planks_slab[half_cell=south]",
                "mossholm_survival:cherry_planks_slab[half_cell=east]",
                "mossholm_survival:cherry_planks_slab[half_cell=west]",
                "mossholm_survival:cherry_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:cherry_planks_stairs[facing=north,half=top]",
                "mossholm_survival:cherry_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:cherry_planks_stairs[facing=east,half=top]",
                "mossholm_survival:cherry_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:cherry_planks_stairs[facing=south,half=top]",
                "mossholm_survival:cherry_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:cherry_planks_stairs[facing=west,half=top]",
                "mossholm_survival:coal_ore",
                "mossholm_survival:coarse_dirt",
                "mossholm_survival:cobblestone",
                // Shaped since step B3-2b: a slab of seven states (bottom, top, double, then
                // the four vertical halves of step M1), stairs of eight (four facings, two
                // halves); their default states are the placeable ones.
                "mossholm_survival:cobblestone_slab[half_cell=bottom]",
                "mossholm_survival:cobblestone_slab[half_cell=top]",
                "mossholm_survival:cobblestone_slab[half_cell=double]",
                "mossholm_survival:cobblestone_slab[half_cell=north]",
                "mossholm_survival:cobblestone_slab[half_cell=south]",
                "mossholm_survival:cobblestone_slab[half_cell=east]",
                "mossholm_survival:cobblestone_slab[half_cell=west]",
                "mossholm_survival:cobblestone_stairs[facing=north,half=bottom]",
                "mossholm_survival:cobblestone_stairs[facing=north,half=top]",
                "mossholm_survival:cobblestone_stairs[facing=east,half=bottom]",
                "mossholm_survival:cobblestone_stairs[facing=east,half=top]",
                "mossholm_survival:cobblestone_stairs[facing=south,half=bottom]",
                "mossholm_survival:cobblestone_stairs[facing=south,half=top]",
                "mossholm_survival:cobblestone_stairs[facing=west,half=bottom]",
                "mossholm_survival:cobblestone_stairs[facing=west,half=top]",
                // Connected (ADR 0034 amendment of 2026-12-19): one state, its arms read from
                // its neighbours.
                "mossholm_survival:cobblestone_wall",
                "mossholm_survival:cobweb",
                "mossholm_survival:conveyor_belt[facing=north]",
                "mossholm_survival:conveyor_belt[facing=east]",
                "mossholm_survival:conveyor_belt[facing=south]",
                "mossholm_survival:conveyor_belt[facing=west]",
                "mossholm_survival:copper_ore",
                "mossholm_survival:crystal_bud[stage=0]",
                "mossholm_survival:crystal_bud[stage=1]",
                "mossholm_survival:crystal_bud[stage=2]",
                "mossholm_survival:crystal_bud[stage=3]",
                "mossholm_survival:dark_oak_branch[radius=1]",
                "mossholm_survival:dark_oak_branch[radius=2]",
                "mossholm_survival:dark_oak_branch[radius=3]",
                "mossholm_survival:dark_oak_branch[radius=4]",
                "mossholm_survival:dark_oak_branch[radius=5]",
                "mossholm_survival:dark_oak_branch[radius=6]",
                "mossholm_survival:dark_oak_branch[radius=7]",
                "mossholm_survival:dark_oak_branch[radius=8]",
                "mossholm_survival:dark_oak_leaves[placed=false]",
                "mossholm_survival:dark_oak_leaves[placed=true]",
                "mossholm_survival:dark_oak_log[axis=x]",
                "mossholm_survival:dark_oak_log[axis=y]",
                "mossholm_survival:dark_oak_log[axis=z]",
                "mossholm_survival:dark_oak_log_slab[half_cell=bottom]",
                "mossholm_survival:dark_oak_log_slab[half_cell=top]",
                "mossholm_survival:dark_oak_log_slab[half_cell=double]",
                "mossholm_survival:dark_oak_log_slab[half_cell=north]",
                "mossholm_survival:dark_oak_log_slab[half_cell=south]",
                "mossholm_survival:dark_oak_log_slab[half_cell=east]",
                "mossholm_survival:dark_oak_log_slab[half_cell=west]",
                "mossholm_survival:dark_oak_planks",
                "mossholm_survival:dark_oak_planks_fence",
                "mossholm_survival:dark_oak_planks_slab[half_cell=bottom]",
                "mossholm_survival:dark_oak_planks_slab[half_cell=top]",
                "mossholm_survival:dark_oak_planks_slab[half_cell=double]",
                "mossholm_survival:dark_oak_planks_slab[half_cell=north]",
                "mossholm_survival:dark_oak_planks_slab[half_cell=south]",
                "mossholm_survival:dark_oak_planks_slab[half_cell=east]",
                "mossholm_survival:dark_oak_planks_slab[half_cell=west]",
                "mossholm_survival:dark_oak_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:dark_oak_planks_stairs[facing=north,half=top]",
                "mossholm_survival:dark_oak_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:dark_oak_planks_stairs[facing=east,half=top]",
                "mossholm_survival:dark_oak_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:dark_oak_planks_stairs[facing=south,half=top]",
                "mossholm_survival:dark_oak_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:dark_oak_planks_stairs[facing=west,half=top]",
                "mossholm_survival:dirt",
                "mossholm_survival:dripstone_block",
                "mossholm_survival:dripstone_spike[half=bottom]",
                "mossholm_survival:dripstone_spike[half=top]",
                "mossholm_survival:fan[facing=down]",
                "mossholm_survival:fan[facing=up]",
                "mossholm_survival:fan[facing=north]",
                "mossholm_survival:fan[facing=east]",
                "mossholm_survival:fan[facing=south]",
                "mossholm_survival:fan[facing=west]",
                "mossholm_survival:glass",
                "mossholm_survival:glow_crystal",
                "mossholm_survival:gold_ore",
                "mossholm_survival:grass_block",
                "mossholm_survival:gravel",
                "mossholm_survival:iron_ore",
                "mossholm_survival:jungle_branch[radius=1]",
                "mossholm_survival:jungle_branch[radius=2]",
                "mossholm_survival:jungle_branch[radius=3]",
                "mossholm_survival:jungle_branch[radius=4]",
                "mossholm_survival:jungle_branch[radius=5]",
                "mossholm_survival:jungle_branch[radius=6]",
                "mossholm_survival:jungle_branch[radius=7]",
                "mossholm_survival:jungle_branch[radius=8]",
                "mossholm_survival:jungle_leaves[placed=false]",
                "mossholm_survival:jungle_leaves[placed=true]",
                "mossholm_survival:jungle_log[axis=x]",
                "mossholm_survival:jungle_log[axis=y]",
                "mossholm_survival:jungle_log[axis=z]",
                "mossholm_survival:jungle_log_slab[half_cell=bottom]",
                "mossholm_survival:jungle_log_slab[half_cell=top]",
                "mossholm_survival:jungle_log_slab[half_cell=double]",
                "mossholm_survival:jungle_log_slab[half_cell=north]",
                "mossholm_survival:jungle_log_slab[half_cell=south]",
                "mossholm_survival:jungle_log_slab[half_cell=east]",
                "mossholm_survival:jungle_log_slab[half_cell=west]",
                "mossholm_survival:jungle_planks",
                "mossholm_survival:jungle_planks_fence",
                "mossholm_survival:jungle_planks_slab[half_cell=bottom]",
                "mossholm_survival:jungle_planks_slab[half_cell=top]",
                "mossholm_survival:jungle_planks_slab[half_cell=double]",
                "mossholm_survival:jungle_planks_slab[half_cell=north]",
                "mossholm_survival:jungle_planks_slab[half_cell=south]",
                "mossholm_survival:jungle_planks_slab[half_cell=east]",
                "mossholm_survival:jungle_planks_slab[half_cell=west]",
                "mossholm_survival:jungle_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:jungle_planks_stairs[facing=north,half=top]",
                "mossholm_survival:jungle_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:jungle_planks_stairs[facing=east,half=top]",
                "mossholm_survival:jungle_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:jungle_planks_stairs[facing=south,half=top]",
                "mossholm_survival:jungle_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:jungle_planks_stairs[facing=west,half=top]",
                "mossholm_survival:ladder[facing=north]",
                "mossholm_survival:ladder[facing=east]",
                "mossholm_survival:ladder[facing=south]",
                "mossholm_survival:ladder[facing=west]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=0]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=1]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=2]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=3]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=4]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=5]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=6]",
                "mossholm_survival:lava[fluid_falling=false,fluid_level=7]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=0]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=1]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=2]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=3]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=4]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=5]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=6]",
                "mossholm_survival:lava[fluid_falling=true,fluid_level=7]",
                "mossholm_survival:lever[facing=north,pressed=false]",
                "mossholm_survival:lever[facing=north,pressed=true]",
                "mossholm_survival:lever[facing=east,pressed=false]",
                "mossholm_survival:lever[facing=east,pressed=true]",
                "mossholm_survival:lever[facing=south,pressed=false]",
                "mossholm_survival:lever[facing=south,pressed=true]",
                "mossholm_survival:lever[facing=west,pressed=false]",
                "mossholm_survival:lever[facing=west,pressed=true]",
                "mossholm_survival:mangrove_branch[radius=1]",
                "mossholm_survival:mangrove_branch[radius=2]",
                "mossholm_survival:mangrove_branch[radius=3]",
                "mossholm_survival:mangrove_branch[radius=4]",
                "mossholm_survival:mangrove_branch[radius=5]",
                "mossholm_survival:mangrove_branch[radius=6]",
                "mossholm_survival:mangrove_branch[radius=7]",
                "mossholm_survival:mangrove_branch[radius=8]",
                "mossholm_survival:mangrove_leaves[placed=false]",
                "mossholm_survival:mangrove_leaves[placed=true]",
                "mossholm_survival:mangrove_log[axis=x]",
                "mossholm_survival:mangrove_log[axis=y]",
                "mossholm_survival:mangrove_log[axis=z]",
                "mossholm_survival:mangrove_log_slab[half_cell=bottom]",
                "mossholm_survival:mangrove_log_slab[half_cell=top]",
                "mossholm_survival:mangrove_log_slab[half_cell=double]",
                "mossholm_survival:mangrove_log_slab[half_cell=north]",
                "mossholm_survival:mangrove_log_slab[half_cell=south]",
                "mossholm_survival:mangrove_log_slab[half_cell=east]",
                "mossholm_survival:mangrove_log_slab[half_cell=west]",
                "mossholm_survival:mangrove_planks",
                "mossholm_survival:mangrove_planks_fence",
                "mossholm_survival:mangrove_planks_slab[half_cell=bottom]",
                "mossholm_survival:mangrove_planks_slab[half_cell=top]",
                "mossholm_survival:mangrove_planks_slab[half_cell=double]",
                "mossholm_survival:mangrove_planks_slab[half_cell=north]",
                "mossholm_survival:mangrove_planks_slab[half_cell=south]",
                "mossholm_survival:mangrove_planks_slab[half_cell=east]",
                "mossholm_survival:mangrove_planks_slab[half_cell=west]",
                "mossholm_survival:mangrove_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:mangrove_planks_stairs[facing=north,half=top]",
                "mossholm_survival:mangrove_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:mangrove_planks_stairs[facing=east,half=top]",
                "mossholm_survival:mangrove_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:mangrove_planks_stairs[facing=south,half=top]",
                "mossholm_survival:mangrove_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:mangrove_planks_stairs[facing=west,half=top]",
                "mossholm_survival:moss_block",
                "mossholm_survival:mud",
                // Oriented since step B1-9: one id per axis, `y` the default (placeable) one.
                "mossholm_survival:oak_branch[radius=1]",
                "mossholm_survival:oak_branch[radius=2]",
                "mossholm_survival:oak_branch[radius=3]",
                "mossholm_survival:oak_branch[radius=4]",
                "mossholm_survival:oak_branch[radius=5]",
                "mossholm_survival:oak_branch[radius=6]",
                "mossholm_survival:oak_branch[radius=7]",
                "mossholm_survival:oak_branch[radius=8]",
                "mossholm_survival:oak_door[facing=north,open=false,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=north,open=false,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=north,open=false,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=north,open=false,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=north,open=true,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=north,open=true,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=north,open=true,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=north,open=true,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=east,open=false,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=east,open=false,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=east,open=false,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=east,open=false,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=east,open=true,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=east,open=true,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=east,open=true,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=east,open=true,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=south,open=false,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=south,open=false,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=south,open=false,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=south,open=false,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=south,open=true,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=south,open=true,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=south,open=true,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=south,open=true,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=west,open=false,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=west,open=false,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=west,open=false,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=west,open=false,part=1,powered=true]",
                "mossholm_survival:oak_door[facing=west,open=true,part=0,powered=false]",
                "mossholm_survival:oak_door[facing=west,open=true,part=0,powered=true]",
                "mossholm_survival:oak_door[facing=west,open=true,part=1,powered=false]",
                "mossholm_survival:oak_door[facing=west,open=true,part=1,powered=true]",
                "mossholm_survival:oak_leaves[placed=false]",
                "mossholm_survival:oak_leaves[placed=true]",
                "mossholm_survival:oak_log[axis=x]",
                "mossholm_survival:oak_log[axis=y]",
                "mossholm_survival:oak_log[axis=z]",
                "mossholm_survival:oak_log_slab[half_cell=bottom]",
                "mossholm_survival:oak_log_slab[half_cell=top]",
                "mossholm_survival:oak_log_slab[half_cell=double]",
                "mossholm_survival:oak_log_slab[half_cell=north]",
                "mossholm_survival:oak_log_slab[half_cell=south]",
                "mossholm_survival:oak_log_slab[half_cell=east]",
                "mossholm_survival:oak_log_slab[half_cell=west]",
                "mossholm_survival:oak_planks",
                "mossholm_survival:oak_planks_fence",
                "mossholm_survival:oak_planks_gate[facing=north,open=closed]",
                "mossholm_survival:oak_planks_gate[facing=north,open=front]",
                "mossholm_survival:oak_planks_gate[facing=north,open=back]",
                "mossholm_survival:oak_planks_gate[facing=east,open=closed]",
                "mossholm_survival:oak_planks_gate[facing=east,open=front]",
                "mossholm_survival:oak_planks_gate[facing=east,open=back]",
                "mossholm_survival:oak_planks_gate[facing=south,open=closed]",
                "mossholm_survival:oak_planks_gate[facing=south,open=front]",
                "mossholm_survival:oak_planks_gate[facing=south,open=back]",
                "mossholm_survival:oak_planks_gate[facing=west,open=closed]",
                "mossholm_survival:oak_planks_gate[facing=west,open=front]",
                "mossholm_survival:oak_planks_gate[facing=west,open=back]",
                "mossholm_survival:oak_planks_slab[half_cell=bottom]",
                "mossholm_survival:oak_planks_slab[half_cell=top]",
                "mossholm_survival:oak_planks_slab[half_cell=double]",
                "mossholm_survival:oak_planks_slab[half_cell=north]",
                "mossholm_survival:oak_planks_slab[half_cell=south]",
                "mossholm_survival:oak_planks_slab[half_cell=east]",
                "mossholm_survival:oak_planks_slab[half_cell=west]",
                "mossholm_survival:oak_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:oak_planks_stairs[facing=north,half=top]",
                "mossholm_survival:oak_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:oak_planks_stairs[facing=east,half=top]",
                "mossholm_survival:oak_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:oak_planks_stairs[facing=south,half=top]",
                "mossholm_survival:oak_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:oak_planks_stairs[facing=west,half=top]",
                "mossholm_survival:oak_shelf[facing=north]",
                "mossholm_survival:oak_shelf[facing=east]",
                "mossholm_survival:oak_shelf[facing=south]",
                "mossholm_survival:oak_shelf[facing=west]",
                "mossholm_survival:oak_signpost[rotation=0]",
                "mossholm_survival:oak_signpost[rotation=1]",
                "mossholm_survival:oak_signpost[rotation=2]",
                "mossholm_survival:oak_signpost[rotation=3]",
                "mossholm_survival:oak_signpost[rotation=4]",
                "mossholm_survival:oak_signpost[rotation=5]",
                "mossholm_survival:oak_signpost[rotation=6]",
                "mossholm_survival:oak_signpost[rotation=7]",
                "mossholm_survival:oak_signpost[rotation=8]",
                "mossholm_survival:oak_signpost[rotation=9]",
                "mossholm_survival:oak_signpost[rotation=10]",
                "mossholm_survival:oak_signpost[rotation=11]",
                "mossholm_survival:oak_signpost[rotation=12]",
                "mossholm_survival:oak_signpost[rotation=13]",
                "mossholm_survival:oak_signpost[rotation=14]",
                "mossholm_survival:oak_signpost[rotation=15]",
                "mossholm_survival:obsidian",
                "mossholm_survival:piston[extended=0,facing=down,on=false,powered=false]",
                "mossholm_survival:piston[extended=0,facing=down,on=false,powered=true]",
                "mossholm_survival:piston[extended=0,facing=down,on=true,powered=false]",
                "mossholm_survival:piston[extended=0,facing=down,on=true,powered=true]",
                "mossholm_survival:piston[extended=0,facing=up,on=false,powered=false]",
                "mossholm_survival:piston[extended=0,facing=up,on=false,powered=true]",
                "mossholm_survival:piston[extended=0,facing=up,on=true,powered=false]",
                "mossholm_survival:piston[extended=0,facing=up,on=true,powered=true]",
                "mossholm_survival:piston[extended=0,facing=north,on=false,powered=false]",
                "mossholm_survival:piston[extended=0,facing=north,on=false,powered=true]",
                "mossholm_survival:piston[extended=0,facing=north,on=true,powered=false]",
                "mossholm_survival:piston[extended=0,facing=north,on=true,powered=true]",
                "mossholm_survival:piston[extended=0,facing=east,on=false,powered=false]",
                "mossholm_survival:piston[extended=0,facing=east,on=false,powered=true]",
                "mossholm_survival:piston[extended=0,facing=east,on=true,powered=false]",
                "mossholm_survival:piston[extended=0,facing=east,on=true,powered=true]",
                "mossholm_survival:piston[extended=0,facing=south,on=false,powered=false]",
                "mossholm_survival:piston[extended=0,facing=south,on=false,powered=true]",
                "mossholm_survival:piston[extended=0,facing=south,on=true,powered=false]",
                "mossholm_survival:piston[extended=0,facing=south,on=true,powered=true]",
                "mossholm_survival:piston[extended=0,facing=west,on=false,powered=false]",
                "mossholm_survival:piston[extended=0,facing=west,on=false,powered=true]",
                "mossholm_survival:piston[extended=0,facing=west,on=true,powered=false]",
                "mossholm_survival:piston[extended=0,facing=west,on=true,powered=true]",
                "mossholm_survival:piston[extended=1,facing=down,on=false,powered=false]",
                "mossholm_survival:piston[extended=1,facing=down,on=false,powered=true]",
                "mossholm_survival:piston[extended=1,facing=down,on=true,powered=false]",
                "mossholm_survival:piston[extended=1,facing=down,on=true,powered=true]",
                "mossholm_survival:piston[extended=1,facing=up,on=false,powered=false]",
                "mossholm_survival:piston[extended=1,facing=up,on=false,powered=true]",
                "mossholm_survival:piston[extended=1,facing=up,on=true,powered=false]",
                "mossholm_survival:piston[extended=1,facing=up,on=true,powered=true]",
                "mossholm_survival:piston[extended=1,facing=north,on=false,powered=false]",
                "mossholm_survival:piston[extended=1,facing=north,on=false,powered=true]",
                "mossholm_survival:piston[extended=1,facing=north,on=true,powered=false]",
                "mossholm_survival:piston[extended=1,facing=north,on=true,powered=true]",
                "mossholm_survival:piston[extended=1,facing=east,on=false,powered=false]",
                "mossholm_survival:piston[extended=1,facing=east,on=false,powered=true]",
                "mossholm_survival:piston[extended=1,facing=east,on=true,powered=false]",
                "mossholm_survival:piston[extended=1,facing=east,on=true,powered=true]",
                "mossholm_survival:piston[extended=1,facing=south,on=false,powered=false]",
                "mossholm_survival:piston[extended=1,facing=south,on=false,powered=true]",
                "mossholm_survival:piston[extended=1,facing=south,on=true,powered=false]",
                "mossholm_survival:piston[extended=1,facing=south,on=true,powered=true]",
                "mossholm_survival:piston[extended=1,facing=west,on=false,powered=false]",
                "mossholm_survival:piston[extended=1,facing=west,on=false,powered=true]",
                "mossholm_survival:piston[extended=1,facing=west,on=true,powered=false]",
                "mossholm_survival:piston[extended=1,facing=west,on=true,powered=true]",
                "mossholm_survival:piston_head[facing=down]",
                "mossholm_survival:piston_head[facing=up]",
                "mossholm_survival:piston_head[facing=north]",
                "mossholm_survival:piston_head[facing=east]",
                "mossholm_survival:piston_head[facing=south]",
                "mossholm_survival:piston_head[facing=west]",
                "mossholm_survival:podzol",
                "mossholm_survival:red_sandstone",
                "mossholm_survival:sand",
                "mossholm_survival:sandstone",
                "mossholm_survival:slime_block",
                "mossholm_survival:snow_block",
                "mossholm_survival:spruce_branch[radius=1]",
                "mossholm_survival:spruce_branch[radius=2]",
                "mossholm_survival:spruce_branch[radius=3]",
                "mossholm_survival:spruce_branch[radius=4]",
                "mossholm_survival:spruce_branch[radius=5]",
                "mossholm_survival:spruce_branch[radius=6]",
                "mossholm_survival:spruce_branch[radius=7]",
                "mossholm_survival:spruce_branch[radius=8]",
                "mossholm_survival:spruce_leaves[placed=false]",
                "mossholm_survival:spruce_leaves[placed=true]",
                "mossholm_survival:spruce_log[axis=x]",
                "mossholm_survival:spruce_log[axis=y]",
                "mossholm_survival:spruce_log[axis=z]",
                "mossholm_survival:spruce_log_slab[half_cell=bottom]",
                "mossholm_survival:spruce_log_slab[half_cell=top]",
                "mossholm_survival:spruce_log_slab[half_cell=double]",
                "mossholm_survival:spruce_log_slab[half_cell=north]",
                "mossholm_survival:spruce_log_slab[half_cell=south]",
                "mossholm_survival:spruce_log_slab[half_cell=east]",
                "mossholm_survival:spruce_log_slab[half_cell=west]",
                "mossholm_survival:spruce_planks",
                "mossholm_survival:spruce_planks_fence",
                "mossholm_survival:spruce_planks_slab[half_cell=bottom]",
                "mossholm_survival:spruce_planks_slab[half_cell=top]",
                "mossholm_survival:spruce_planks_slab[half_cell=double]",
                "mossholm_survival:spruce_planks_slab[half_cell=north]",
                "mossholm_survival:spruce_planks_slab[half_cell=south]",
                "mossholm_survival:spruce_planks_slab[half_cell=east]",
                "mossholm_survival:spruce_planks_slab[half_cell=west]",
                "mossholm_survival:spruce_planks_stairs[facing=north,half=bottom]",
                "mossholm_survival:spruce_planks_stairs[facing=north,half=top]",
                "mossholm_survival:spruce_planks_stairs[facing=east,half=bottom]",
                "mossholm_survival:spruce_planks_stairs[facing=east,half=top]",
                "mossholm_survival:spruce_planks_stairs[facing=south,half=bottom]",
                "mossholm_survival:spruce_planks_stairs[facing=south,half=top]",
                "mossholm_survival:spruce_planks_stairs[facing=west,half=bottom]",
                "mossholm_survival:spruce_planks_stairs[facing=west,half=top]",
                "mossholm_survival:sticky_piston[extended=0,facing=down,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=down,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=down,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=down,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=up,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=up,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=up,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=up,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=north,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=north,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=north,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=north,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=east,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=east,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=east,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=east,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=south,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=south,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=south,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=south,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=west,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=west,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=0,facing=west,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=0,facing=west,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=down,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=down,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=down,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=down,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=up,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=up,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=up,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=up,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=north,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=north,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=north,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=north,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=east,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=east,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=east,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=east,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=south,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=south,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=south,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=south,on=true,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=west,on=false,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=west,on=false,powered=true]",
                "mossholm_survival:sticky_piston[extended=1,facing=west,on=true,powered=false]",
                "mossholm_survival:sticky_piston[extended=1,facing=west,on=true,powered=true]",
                "mossholm_survival:sticky_piston_head[facing=down]",
                "mossholm_survival:sticky_piston_head[facing=up]",
                "mossholm_survival:sticky_piston_head[facing=north]",
                "mossholm_survival:sticky_piston_head[facing=east]",
                "mossholm_survival:sticky_piston_head[facing=south]",
                "mossholm_survival:sticky_piston_head[facing=west]",
                "mossholm_survival:stone",
                "mossholm_survival:stone_button[facing=north,pressed=false]",
                "mossholm_survival:stone_button[facing=north,pressed=true]",
                "mossholm_survival:stone_button[facing=east,pressed=false]",
                "mossholm_survival:stone_button[facing=east,pressed=true]",
                "mossholm_survival:stone_button[facing=south,pressed=false]",
                "mossholm_survival:stone_button[facing=south,pressed=true]",
                "mossholm_survival:stone_button[facing=west,pressed=false]",
                "mossholm_survival:stone_button[facing=west,pressed=true]",
                "mossholm_survival:stone_pressure_plate[pressed=false]",
                "mossholm_survival:stone_pressure_plate[pressed=true]",
                "mossholm_survival:stone_slab[half_cell=bottom]",
                "mossholm_survival:stone_slab[half_cell=top]",
                "mossholm_survival:stone_slab[half_cell=double]",
                "mossholm_survival:stone_slab[half_cell=north]",
                "mossholm_survival:stone_slab[half_cell=south]",
                "mossholm_survival:stone_slab[half_cell=east]",
                "mossholm_survival:stone_slab[half_cell=west]",
                "mossholm_survival:stone_spike[half=bottom]",
                "mossholm_survival:stone_spike[half=top]",
                "mossholm_survival:stone_stairs[facing=north,half=bottom]",
                "mossholm_survival:stone_stairs[facing=north,half=top]",
                "mossholm_survival:stone_stairs[facing=east,half=bottom]",
                "mossholm_survival:stone_stairs[facing=east,half=top]",
                "mossholm_survival:stone_stairs[facing=south,half=bottom]",
                "mossholm_survival:stone_stairs[facing=south,half=top]",
                "mossholm_survival:stone_stairs[facing=west,half=bottom]",
                "mossholm_survival:stone_stairs[facing=west,half=top]",
                "mossholm_survival:stone_wall",
                "mossholm_survival:water[fluid_falling=false,fluid_level=0]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=1]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=2]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=3]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=4]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=5]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=6]",
                "mossholm_survival:water[fluid_falling=false,fluid_level=7]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=0]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=1]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=2]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=3]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=4]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=5]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=6]",
                "mossholm_survival:water[fluid_falling=true,fluid_level=7]"
            ]
        );
        // The shipped fence and walls (the owner's choices of 2026-12-19): stone walls join
        // each other whatever the stone, and full faces; the wood fence joins neither the
        // walls nor (by its group) anything but wood and full faces. A smooth wall in line.
        let id = |name: &str| r.id_of(name).unwrap();
        let (fence, wall, cobble_wall) = (
            id("mossholm_survival:oak_planks_fence"),
            id("mossholm_survival:stone_wall"),
            id("mossholm_survival:cobblestone_wall"),
        );
        let mask = |block: BlockId, north: BlockId, south: BlockId| {
            r.connection_mask(block, |face| match face {
                game_voxel::Face::NegZ => Some(game_voxel::Cell::single(north)),
                game_voxel::Face::PosZ => Some(game_voxel::Cell::single(south)),
                _ => Some(game_voxel::Cell::single(BlockId::AIR)),
            })
        };
        let stone = id("mossholm_survival:stone");
        assert_eq!(mask(wall, cobble_wall, stone), 0b0101);
        assert_eq!(mask(fence, wall, fence), 0b0100);
        assert_eq!(mask(fence, stone, BlockId::AIR), 0b0001);
        let straight = r.collision_at(wall, Some(game_voxel::ShapeVariant::Connected(0b0101)));
        assert_eq!(
            straight.boxes().len(),
            1,
            "a smooth wall in line: {straight:?}"
        );
        assert_eq!(r.flags(BlockId::AIR), BlockFlags::default());
        let bedrock = r.flags(r.id_of("mossholm_survival:bedrock").unwrap());
        assert!(bedrock.contains(BlockFlags::SOLID.union(BlockFlags::OPAQUE)));
        assert!(
            !bedrock.contains(BlockFlags::BREAKABLE) && !bedrock.contains(BlockFlags::PLACEABLE)
        );
        let grass = r.id_of("mossholm_survival:grass_block").unwrap();
        assert!(r.is(grass, BlockFlags::BREAKABLE) && r.is(grass, BlockFlags::PLACEABLE));
        assert_eq!(r.color(grass), Some([115, 199, 84]));
        let log = |axis: &str| {
            r.id_of(&format!("mossholm_survival:oak_log[axis={axis}]"))
                .unwrap()
        };
        assert!(r.is(log("y"), BlockFlags::PLACEABLE));
        assert!(!r.is(log("x"), BlockFlags::PLACEABLE) && !r.is(log("z"), BlockFlags::PLACEABLE));
        // The shipped slab and stairs: their shapes, solid in every state.
        let slab = |half: &str| {
            r.id_of(&format!(
                "mossholm_survival:cobblestone_slab[half_cell={half}]"
            ))
            .unwrap()
        };
        assert!(!r.collision(slab("bottom")).is_full() && r.collision(slab("double")).is_full());
        // The four shipped slabs (owner's request of 2026-12-19): any two of different
        // materials share a cell as opposite halves (ADR 0036 amendment), one of each slab
        // completes its own double, and a slab's look turns with its vertical halves.
        let slabs = ["cobblestone", "stone", "oak_planks", "oak_log"];
        let half = |slab: &str, side: &str| {
            r.id_of(&format!("mossholm_survival:{slab}_slab[half_cell={side}]"))
                .unwrap()
        };
        for low in slabs {
            assert!(r.is(half(low, "bottom"), BlockFlags::PLACEABLE), "{low}");
            for high in slabs {
                let cell = r
                    .normalize_cell(half(low, "bottom"), half(high, "top"))
                    .unwrap();
                if low == high {
                    assert_eq!(cell, game_voxel::Cell::single(half(low, "double")));
                } else {
                    assert!(cell.is_mixed(), "{low} under {high}");
                    assert!(r.cell_collision(cell).is_full(), "{low} under {high}");
                }
            }
        }
        let stairs = r
            .id_of("mossholm_survival:cobblestone_stairs[facing=north,half=bottom]")
            .unwrap();
        assert!(r.is(stairs, BlockFlags::PLACEABLE));
        assert_eq!(r.collision(stairs).boxes().len(), 2);
        assert!(
            r.ids()
                .filter(|&id| r.name(id).is_some_and(|name| name.contains("cobblestone_")))
                .all(|id| r.is(id, BlockFlags::SOLID))
        );
    }

    /// The move from the single `blocks.ron` list to one file per block (ADR 0011 amendment,
    /// step B0) changes no id, flag or colour: the registry equals the one built from the
    /// last `blocks.ron`, whose entries are copied here in their file order. Blocks added
    /// since (step B2) are left out.
    #[test]
    fn one_file_per_block_keeps_the_blocks_ron_registry() {
        let full = |name: &str, color| BlockEntry {
            color,
            ..entry(name)
        };
        let old_blocks_ron = [
            BlockEntry {
                solid: false,
                opaque: false,
                breakable: false,
                placeable: false,
                ..full("mossholm:air", [0, 0, 0])
            },
            full("mossholm:stone", [140, 145, 158]),
            full("mossholm:dirt", [148, 107, 69]),
            full("mossholm:grass_block", [115, 199, 84]),
            full("mossholm:sand", [237, 217, 153]),
            BlockEntry {
                breakable: false,
                placeable: false,
                ..full("mossholm:bedrock", [48, 48, 52])
            },
        ];
        let before = build_engine_registry(&core(), &old_blocks_ron).unwrap();
        // The game's files loaded under the engine pack's namespace, as the one pack of B0.
        let b0_files: Vec<(&str, &str)> = (ENGINE_BLOCK_FILES.iter().chain(GAME_BLOCK_FILES))
            .copied()
            .filter(|(file, _)| {
                let name = format!("mossholm:{}", file.trim_end_matches(".ron"));
                old_blocks_ron.iter().any(|b| b.name == name)
            })
            .collect();
        assert_eq!(b0_files.len(), old_blocks_ron.len());
        assert_eq!(load(&b0_files).unwrap(), before);
        // Nor does the order of the listing matter.
        let mut reversed = b0_files;
        reversed.reverse();
        assert_eq!(load(&reversed).unwrap(), before);
    }

    #[test]
    fn id_comes_from_the_file_name() {
        let r = load(&[AIR, ("my_block_2.ron", "(color: (1, 2, 3))")]).unwrap();
        assert_eq!(r.id_of("mossholm:my_block_2"), Some(BlockId(1)));
        assert_eq!(r.color(BlockId(1)), Some([1, 2, 3]));
    }

    /// The block file `test.ron` of the engine pack holding `src`, parsed.
    fn parse_one(src: &str) -> Result<BlockEntry, Vec<ContentError>> {
        let (mut blocks, errors) = parse_block_files(&core(), ENGINE_DIR, &[("test.ron", src)]);
        if errors.is_empty() {
            Ok(blocks.remove(0))
        } else {
            Err(errors)
        }
    }

    #[test]
    fn flags_default_to_a_full_cube() {
        let block = parse_one("(color: (1, 2, 3))").unwrap();
        assert_eq!(block, entry("mossholm:test"));
    }

    #[test]
    fn a_name_field_is_rejected() {
        let err = load(&[AIR, ("x.ron", r#"(name: "mossholm:y", color: (1, 2, 3))"#)]).unwrap_err();
        assert!(
            err.to_string().contains("Unexpected field named `name`"),
            "{err}"
        );
    }

    #[test]
    fn parse_errors_name_their_file_and_position() {
        let err = load(&[
            AIR,
            ("dirt.ron", "(color: (1, 2, 3), sold: false)"),
            (
                "stone.ron",
                "// stone\n\n(\n    sold: false,\n    color: (1, 2, 3),\n)",
            ),
        ])
        .unwrap_err();
        let shown = err.to_string();
        assert!(
            shown.contains("\n  - content/mossholm/blocks/dirt.ron:1:"),
            "{shown}"
        );
        assert!(
            shown.contains(
                "\n  - content/mossholm/blocks/stone.ron:4:5: Unexpected field named `sold`"
            ),
            "{shown}"
        );
        assert!(shown.starts_with("2 content error(s)"), "{shown}");
    }

    #[test]
    fn missing_color_is_rejected() {
        let errors = parse_one("()").unwrap_err();
        assert!(errors[0].to_string().contains("color"), "{errors:?}");
    }

    #[test]
    fn bad_file_names_are_all_reported() {
        let bad = [
            "Stone.ron",
            "stone.RON",
            "stone.json",
            "stone.ron.bak",
            "st-one.ron",
            ".ron",
            ".hidden.ron",
            "wood/",
            "wood/oak.ron",
            "README",
        ];
        let mut files = vec![AIR];
        files.extend(bad.iter().map(|&name| (name, "(color: (1, 2, 3))")));
        let expected: Vec<_> = bad
            .iter()
            .map(|name| ContentError::InvalidFileName {
                file: format!("content/mossholm/blocks/{name}"),
                extension: "ron",
            })
            .collect();
        assert_eq!(load(&files), Err(LoadError::Invalid(expected)));
    }

    #[test]
    fn manifest_errors_name_their_file() {
        let err = load_engine_pack(ENGINE_DIR, "(id: \"core\")", &[AIR]).unwrap_err();
        assert!(
            err.to_string().starts_with("content/mossholm/pack.ron:1:"),
            "{err}"
        );
    }

    #[test]
    fn duplicate_is_reported() {
        let errors = validate(&core(), &[entry("mossholm:x"), entry("mossholm:x")]);
        assert_eq!(errors, [ContentError::Duplicate("mossholm:x".into())]);
    }

    #[test]
    fn wrong_namespace_is_reported() {
        let errors = validate(&core(), &[entry("other:x")]);
        assert_eq!(
            errors,
            [ContentError::WrongNamespace {
                name: "other:x".into(),
                pack: "mossholm".into()
            }]
        );
    }

    #[test]
    fn invalid_names_are_reported() {
        for bad in [
            "stone",
            "core:Stone",
            "core:",
            "mossholm:st-one",
            "mossholm:a:b",
        ] {
            assert_eq!(
                validate(&core(), &[entry(bad)]),
                [ContentError::InvalidName(bad.into())],
                "{bad}"
            );
        }
    }

    #[test]
    fn a_name_past_the_cap_is_reported() {
        let long = format!("mossholm:{}", "a".repeat(MAX_BLOCK_NAME_LEN));
        assert_eq!(
            validate(&core(), &[entry(&long)]),
            [ContentError::NameTooLong {
                name: long.clone(),
                len: MAX_BLOCK_NAME_LEN + "mossholm:".len(),
            }]
        );
    }

    #[test]
    fn reports_every_error_at_once() {
        let pack = parse_manifest(
            r#"(id: "Bad-Id", version: "1.0.0", api_version: 1, depends: [(id: "no way", version: "*")])"#,
        )
        .unwrap();
        let errors = validate(
            &pack,
            &[entry("bad"), entry("mossholm:x"), entry("mossholm:x")],
        );
        assert_eq!(
            errors,
            [
                ContentError::InvalidPackId("Bad-Id".into()),
                ContentError::InvalidDependencyId("no way".into()),
                ContentError::InvalidName("bad".into()),
                ContentError::WrongNamespace {
                    name: "mossholm:x".into(),
                    pack: "Bad-Id".into()
                },
                ContentError::WrongNamespace {
                    name: "mossholm:x".into(),
                    pack: "Bad-Id".into()
                },
                ContentError::Duplicate("mossholm:x".into()),
            ]
        );
        let shown = LoadError::Invalid(errors).to_string();
        assert!(
            shown.starts_with("6 content error(s):\n  - invalid pack id"),
            "{shown}"
        );
    }

    #[test]
    fn engine_registry_needs_the_engine_pack_and_air() {
        assert_eq!(
            build_engine_registry(&core(), &[entry("mossholm:x")]),
            Err(LoadError::Invalid(vec![ContentError::MissingAir]))
        );
        let mut other = core();
        other.id = "other".into();
        assert_eq!(
            build_engine_registry(&other, &[entry("other:x")]),
            Err(LoadError::Invalid(vec![ContentError::NotEngine(
                "other".into()
            )]))
        );
    }

    #[test]
    fn ids_do_not_depend_on_file_order() {
        let mut blocks = vec![
            entry("mossholm:b"),
            entry("mossholm:a"),
            entry(AIR_NAME),
            entry("mossholm:c"),
        ];
        let first = build_engine_registry(&core(), &blocks).unwrap();
        blocks.reverse();
        assert_eq!(build_engine_registry(&core(), &blocks).unwrap(), first);
        assert_eq!(first.id_of(AIR_NAME), Some(BlockId::AIR));
        assert_eq!(first.id_of("mossholm:a"), Some(BlockId(1)));
        assert_eq!(first.id_of("mossholm:c"), Some(BlockId(3)));
    }
}
