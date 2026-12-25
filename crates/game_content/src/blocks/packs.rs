//! Loading an ordered set of packs (ADR 0011, ADR 0039): the engine pack `mossholm` and the
//! packs built on it (the game pack `mossholm_survival`, later mods), each read from its own
//! files, ordered by their dependencies (topological, ties broken by pack id, never the order
//! they were found in), each registering only its own namespace. No I/O: the caller reads the
//! folders.
//!
//! This is ADR 0011's minimal subset ADR 0039 needs: hard dependencies with semver ranges, no
//! optional dependency and no override yet (two packs never define one name: namespaces
//! differ, and a pack only registers its own).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{AIR_NAME, BlockRegistry};

use super::tags::{BlockTag, PackTags, TagDecl, parse_tag_files, resolve_tags};
use super::{
    BlockEntry, CollapseRule, Component, FallRule, Flooding, FluidRule, RevertRule, build_registry,
    parse_block_files, validate,
};
use crate::bodies::{BodySource, PackBodies, load_bodies};
use crate::items::{ItemPack, ItemRegistry, load_items};
use crate::{ContentError, ENGINE_PACK_ID, LoadError, PackManifest};

/// One pack's files as the caller read them: its folder as shown in messages
/// (`content/mossholm_survival`), the text of its `pack.ron`, its `blocks/` files
/// (`(path relative to blocks/, contents)`, as [`crate::load_engine_pack`] takes them), its
/// `block_tags/` files (ADR 0040), its `items/` files (ADR 0023) and its `bodies/` files (ADR 0055),
/// listed the same way; a folder that is not there has none.
#[derive(Clone, Copy, Debug)]
pub struct PackSource<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a str,
    pub block_files: &'a [(S, S)],
    pub tag_files: &'a [(S, S)],
    pub item_files: &'a [(S, S)],
    pub body_files: &'a [(S, S)],
}

/// A set of packs loaded together: the registry of all their blocks, the manifests in load
/// order (the engine pack first), and each block type's source file (pack id, then the path
/// inside the pack), for off-game tools.
#[derive(Clone, Debug)]
pub struct LoadedPacks {
    pub registry: BlockRegistry,
    /// Every item type: the block items and those of the `items/` files (ADR 0023).
    pub items: ItemRegistry,
    /// Every body, and which one players have (ADR 0055).
    pub bodies: PackBodies,
    pub manifests: Vec<PackManifest>,
    pub sources: BTreeMap<String, String>,
    /// Every block tag of the packs with its members, by id (ADR 0040).
    pub tags: BTreeMap<String, BlockTag>,
    /// Each block type's `collapse` component (ADR 0045), by type name: server-side data,
    /// never in the registry, its snapshot or its hash (clients see the cells change).
    pub collapse: BTreeMap<String, CollapseRule>,
    /// Each fluid type's spread and contact (ADR 0047), by type name: server-side data, never
    /// in the registry, its snapshot or its hash (its motion is, shared).
    pub fluids: BTreeMap<String, FluidRule>,
    /// Each `floodable` type and the fluids that wash it away (ADR 0047), by type name:
    /// server-side data, as `fluids`.
    pub floodable: BTreeMap<String, Flooding>,
    /// Each type whose press goes back by itself (ADR 0041, `interact`'s `revert`), by type
    /// name: server-side data, as `collapse`.
    pub reverts: BTreeMap<String, RevertRule>,
    /// Each type's `falls` component (ADR 0045), by type name: server-side data, as `collapse`.
    pub falls: BTreeMap<String, FallRule>,
    /// The blocks that push, and how blocks take it (ADR 0057): server-side data, as `collapse`.
    pub pushes: super::components::Pushes,
    /// What blocks answer to what happens to them (ADR 0058): server-side data, as `collapse`.
    pub responds: super::components::Responds,
    /// The blocks that change as time passes (ADR 0053): server-side data, as `collapse`.
    pub timed: super::components::Timed,
    /// The blocks that take the cells around them (ADR 0060): server-side data, as `collapse`.
    pub spreads: super::components::Spreads,
}

impl LoadedPacks {
    /// The pack `id` of the set, if loaded.
    #[must_use]
    pub fn manifest(&self, id: &str) -> Option<&PackManifest> {
        self.manifests.iter().find(|manifest| manifest.id == id)
    }

    /// The set's game pack (`game: true`), when exactly one pack is a game (ADR 0039
    /// amendment: with none or several, the server is told which).
    pub fn game_pack(&self) -> Result<&PackManifest, ContentError> {
        game_pack_of(&self.manifests)
    }
}

/// The one manifest of `manifests` that says `game: true` (ADR 0039 amendment); none or several
/// is an error naming them. For readers that only list manifests (the client's looks).
pub fn game_pack_of(manifests: &[PackManifest]) -> Result<&PackManifest, ContentError> {
    let mut games = manifests.iter().filter(|manifest| manifest.game);
    match (games.next(), games.next()) {
        (Some(game), None) => Ok(game),
        (None, _) => Err(ContentError::NoGamePack),
        (Some(_), Some(_)) => {
            let mut ids: Vec<String> = manifests
                .iter()
                .filter(|manifest| manifest.game)
                .map(|manifest| manifest.id.clone())
                .collect();
            ids.sort();
            Err(ContentError::SeveralGamePacks(ids))
        }
    }
}

/// The readers of tags (ADR 0040): a `requires_support` naming `#ns:tag` in `on`, a `connects`
/// group, a `push` naming `#ns:tag` in `sticks` and a `responds`, a `timed` or a `spreads` naming one,
/// each must name a declared tag of the block's own pack or of a pack it hard-depends on.
fn check_tag_readers(
    packs: &[PackTags<'_>],
    tags: &BTreeMap<String, BlockTag>,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    for pack in packs {
        let reachable: BTreeSet<&str> = std::iter::once(pack.manifest.id.as_str())
            .chain(pack.manifest.depends.iter().map(|dep| dep.id.as_str()))
            .collect();
        for block in pack.blocks {
            for placed in super::components::every_component(block) {
                let named: Vec<&str> = match &placed.component {
                    Component::RequiresSupport { on, .. } => on
                        .iter()
                        .filter_map(|name| name.strip_prefix('#'))
                        .collect(),
                    Component::Connects { group } => vec![group.as_str()],
                    Component::Joins { groups } => groups.iter().map(String::as_str).collect(),
                    Component::Responds { .. } => {
                        super::components::responds_tags_of(&placed.component)
                    }
                    Component::Timed { .. } => super::components::timed_tags_of(&placed.component),
                    Component::Spreads { .. } => {
                        super::components::spread_tags_of(&placed.component)
                    }
                    other => super::components::push_tags_of(other),
                };
                for tag in named {
                    let namespace = tag.split_once(':').map_or("", |(namespace, _)| namespace);
                    if !tags.contains_key(tag) {
                        errors.push(ContentError::UnknownTag {
                            file: block.file.clone(),
                            tag: tag.to_owned(),
                        });
                    } else if !reachable.contains(namespace) {
                        errors.push(ContentError::TagOutOfReach {
                            file: block.file.clone(),
                            tag: tag.to_owned(),
                            pack: pack.manifest.id.clone(),
                        });
                    }
                }
            }
        }
    }
    errors
}

/// The game pack a world takes among `manifests`: `requested` (a world's `game_pack`, or the
/// server's setting) when given, which must be a game pack there, else the only game pack.
pub fn choose_game<'a>(
    manifests: &'a [PackManifest],
    requested: Option<&str>,
) -> Result<&'a PackManifest, ContentError> {
    let Some(id) = requested else {
        return game_pack_of(manifests);
    };
    match manifests.iter().find(|manifest| manifest.id == id) {
        Some(manifest) if manifest.game => Ok(manifest),
        Some(_) => Err(ContentError::NotAGamePack(id.to_owned())),
        None => Err(ContentError::GamePackAbsent(id.to_owned())),
    }
}

/// The ids of the packs a world of `game` loads (ADR 0039 amendment): the engine pack, `game`
/// and every pack it depends on, directly or not; never the content folder's other packs.
/// A dependency absent from `manifests` is left for [`load_packs`] to report.
#[must_use]
pub fn pack_set(manifests: &[PackManifest], game: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::from([ENGINE_PACK_ID.to_owned()]);
    let mut todo = vec![game.to_owned()];
    while let Some(id) = todo.pop() {
        if !set.insert(id.clone()) && id != ENGINE_PACK_ID {
            continue;
        }
        if let Some(manifest) = manifests.iter().find(|manifest| manifest.id == id) {
            todo.extend(
                manifest
                    .depends
                    .iter()
                    .filter(|dep| !set.contains(&dep.id))
                    .map(|dep| dep.id.clone()),
            );
        }
    }
    set
}

/// The packs of `manifests` a world of `game` does not load ([`pack_set`]), in id order, each
/// with why, in words for whoever put it in the folder: an author's first pack would else do
/// nothing without a word.
#[must_use]
pub fn packs_left_out(manifests: &[PackManifest], game: &str) -> Vec<(String, String)> {
    let set = pack_set(manifests, game);
    let mut left: Vec<(String, String)> = manifests
        .iter()
        .filter(|manifest| !set.contains(&manifest.id))
        .map(|manifest| {
            let why = if manifest.game {
                format!("it is another game than `{game}`")
            } else {
                format!("neither the game pack `{game}` nor a pack it needs depends on it")
            };
            (manifest.id.clone(), why)
        })
        .collect();
    left.sort();
    left
}

/// Every block tag of `packs` with its members (ADR 0040), read from their files alone: for a
/// client, which gets the registry of the server and never builds one. The same as
/// [`LoadedPacks::tags`] for packs that load; only what tags need is checked here.
pub fn block_tags<S: AsRef<str>>(
    packs: &[PackSource<'_, S>],
) -> Result<BTreeMap<String, BlockTag>, LoadError> {
    let manifests = parse_manifests(packs.iter().map(|pack| (pack.dir, pack.manifest)))?;
    let mut errors = Vec::new();
    let mut read = Vec::with_capacity(packs.len());
    for (pack, manifest) in packs.iter().zip(manifests) {
        let (blocks, found) = parse_block_files(&manifest, pack.dir, pack.block_files);
        errors.extend(found);
        let (tags, found) = parse_tag_files(&manifest, pack.dir, pack.tag_files);
        errors.extend(found);
        read.push((pack.dir, manifest, blocks, tags));
    }
    let pack_tags: Vec<PackTags<'_>> = read
        .iter()
        .map(|(dir, manifest, blocks, tags)| PackTags {
            manifest,
            dir,
            blocks,
            tags,
        })
        .collect();
    let (tags, found) = resolve_tags(&pack_tags);
    errors.extend(found);
    if errors.is_empty() {
        Ok(tags)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Loads `packs` together (module doc). The engine pack ([`ENGINE_PACK_ID`]) must be among them
/// and define `mossholm:air`; every other pack depends on it. Ids:
/// air first, then each pack's blocks in load order, a pack's sorted by name, so the same set
/// of packs always gives the same content ids whatever order they are passed in. Every error of
/// every pack is reported at once.
pub fn load_packs<S: AsRef<str>>(packs: &[PackSource<'_, S>]) -> Result<LoadedPacks, LoadError> {
    let manifests = parse_manifests(packs.iter().map(|pack| (pack.dir, pack.manifest)))?;
    let order = load_order(&manifests).map_err(LoadError::Invalid)?;
    let mut errors: Vec<ContentError> = Vec::new();
    let mut loaded: Vec<(PackManifest, Vec<BlockEntry>)> = Vec::with_capacity(order.len());
    let mut declared: Vec<Vec<TagDecl>> = Vec::with_capacity(order.len());
    let mut dirs: Vec<&str> = Vec::with_capacity(order.len());
    let mut item_files: Vec<&[(S, S)]> = Vec::with_capacity(order.len());
    let mut body_files: Vec<&[(S, S)]> = Vec::with_capacity(order.len());
    let mut sources = BTreeMap::new();
    for index in order {
        let (Some(pack), Some(manifest)) = (packs.get(index), manifests.get(index)) else {
            continue;
        };
        let (blocks, found) = parse_block_files(manifest, pack.dir, pack.block_files);
        errors.extend(found);
        let (tags, found) = parse_tag_files(manifest, pack.dir, pack.tag_files);
        errors.extend(found);
        declared.push(tags);
        dirs.push(pack.dir);
        item_files.push(pack.item_files);
        body_files.push(pack.body_files);
        errors.extend(validate(manifest, &blocks));
        // A block's name is `<pack id>:<file stem>`: only the engine pack can define air.
        if manifest.id == ENGINE_PACK_ID && !blocks.iter().any(|block| block.name == AIR_NAME) {
            errors.push(ContentError::MissingAir);
        }
        for block in &blocks {
            let inside = block
                .file
                .strip_prefix(pack.dir)
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(&block.file);
            sources.insert(block.name.clone(), format!("{}/{inside}", manifest.id));
        }
        loaded.push((manifest.clone(), blocks));
    }
    let pack_tags: Vec<PackTags<'_>> = loaded
        .iter()
        .zip(&declared)
        .zip(&dirs)
        .map(|(((manifest, blocks), tags), dir)| PackTags {
            manifest,
            dir,
            blocks,
            tags,
        })
        .collect();
    let (tags, found) = resolve_tags(&pack_tags);
    errors.extend(found);
    errors.extend(check_tag_readers(&pack_tags, &tags));
    let named: BTreeMap<&str, super::components::Named<'_>> = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .map(|block| (block.name.as_str(), super::components::Named::of(block)))
        .collect();
    let turned = super::components::Turned::of(loaded.iter().flat_map(|(_, blocks)| blocks));
    let losses = super::components::losses(loaded.iter().flat_map(|(_, blocks)| blocks));
    let tag_values = super::components::TagValues::of(&tags, |name| named.get(name).copied());
    let covers = super::components::Covers::of(
        loaded.iter().flat_map(|(_, blocks)| blocks),
        &tags,
        |name| named.get(name).copied(),
    );
    for block in loaded.iter().flat_map(|(_, blocks)| blocks) {
        errors.extend(super::components::fluid_name_problems(
            block,
            |name| named.get(name).copied(),
            &turned,
        ));
        errors.extend(super::components::becomes_name_problems(
            block,
            |name| named.get(name).copied(),
            &losses,
        ));
        errors.extend(super::components::push_name_problems(block, |name| {
            named.get(name).copied()
        }));
        errors.extend(super::components::responds_name_problems(
            block,
            |name| named.get(name).copied(),
            &tag_values,
        ));
        errors.extend(super::components::timed_name_problems(
            block,
            |name| named.get(name).copied(),
            &tag_values,
        ));
        errors.extend(super::components::spread_name_problems(
            block,
            |name| named.get(name).copied(),
            &tag_values,
            &covers,
        ));
    }
    let item_packs: Vec<ItemPack<'_, S>> = loaded
        .iter()
        .zip(&dirs)
        .zip(&item_files)
        .map(|(((manifest, blocks), dir), item_files)| ItemPack {
            dir,
            manifest,
            blocks,
            item_files,
        })
        .collect();
    let items = load_items(&item_packs, &mut errors);
    let body_packs: Vec<BodySource<'_, S>> = loaded
        .iter()
        .zip(&dirs)
        .zip(&body_files)
        .map(|(((manifest, _), dir), files)| BodySource {
            dir,
            manifest,
            files,
        })
        .collect();
    let bodies = match load_bodies(&body_packs) {
        Ok(bodies) => bodies,
        Err(LoadError::Invalid(found)) => {
            errors.extend(found);
            PackBodies::default()
        }
        Err(other) => return Err(other),
    };
    let registry = build_registry(errors, &loaded, &tags)?;
    // Every item was held to the same rules as it was read, against the same blocks.
    let items = ItemRegistry::new(items, &registry).map_err(|error| {
        LoadError::Invalid(vec![ContentError::Item {
            at: "the items".to_owned(),
            error,
        }])
    })?;
    let collapse = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), super::components::type_collapse(block)?)))
        .collect();
    let fluids = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| {
            Some((
                block.name.clone(),
                super::components::type_fluid_rule(block)?,
            ))
        })
        .collect();
    let floodable = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), super::components::type_flooding(block)?)))
        .collect();
    let reverts = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), super::components::type_revert(block)?)))
        .collect();
    let falls = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), super::components::type_falls(block)?)))
        .collect();
    let pushes = super::components::Pushes::of(
        loaded.iter().flat_map(|(_, blocks)| blocks),
        &registry,
        &tags,
    );
    let responds = super::components::Responds::of(
        loaded.iter().flat_map(|(_, blocks)| blocks),
        &registry,
        &tags,
    );
    let timed = super::components::Timed::of(
        loaded.iter().flat_map(|(_, blocks)| blocks),
        &registry,
        &tags,
    );
    let spreads = super::components::Spreads::of(
        loaded.iter().flat_map(|(_, blocks)| blocks),
        &registry,
        &tags,
        &covers,
    );
    Ok(LoadedPacks {
        registry,
        items,
        bodies,
        collapse,
        fluids,
        floodable,
        reverts,
        falls,
        pushes,
        responds,
        timed,
        spreads,
        manifests: loaded.into_iter().map(|(manifest, _)| manifest).collect(),
        sources,
        tags,
    })
}

/// The manifests of `packs`, each given as its folder (as shown to the user) and the text of its
/// `pack.ron`, in the same order. Every one that does not parse and every one whose folder is not
/// named after it, all at once: nothing else can be read of a set of packs before that is mended.
pub fn parse_manifests<'a>(
    packs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<Vec<PackManifest>, LoadError> {
    let mut manifests = Vec::new();
    let mut errors = Vec::new();
    for (dir, text) in packs {
        match crate::parse_manifest(text) {
            Ok(manifest) => {
                // A pack is found where its id says.
                if folder_name(dir) != manifest.id {
                    errors.push(ContentError::PackFolder {
                        dir: dir.to_owned(),
                        id: manifest.id.clone(),
                    });
                }
                manifests.push(manifest);
            }
            Err(error) => errors.push(ContentError::Parse {
                file: format!("{dir}/pack.ron"),
                error,
            }),
        }
    }
    if errors.is_empty() {
        Ok(manifests)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The last component of a folder path as shown to the user, either separator.
fn folder_name(dir: &str) -> &str {
    let dir = dir.trim_end_matches(['/', '\\']);
    dir.rsplit(['/', '\\']).next().unwrap_or(dir)
}

/// The order `manifests` load in (indexes into it): topological over their hard dependencies,
/// ties broken by pack id (ADR 0011). Refused, with every reason: a pack id given twice, the
/// engine pack absent, a pack other than the engine not depending on it, a dependency absent or
/// outside its version range, a cycle.
pub fn load_order(manifests: &[PackManifest]) -> Result<Vec<usize>, Vec<ContentError>> {
    let mut errors = Vec::new();
    let mut by_id: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, manifest) in manifests.iter().enumerate() {
        if by_id.insert(manifest.id.as_str(), index).is_some() {
            errors.push(ContentError::DuplicatePack(manifest.id.clone()));
        }
    }
    if !by_id.contains_key(ENGINE_PACK_ID) {
        errors.push(ContentError::MissingEnginePack);
    }
    // Edges from a dependency to the pack that needs it.
    let mut needs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for manifest in manifests {
        let id = manifest.id.as_str();
        needs.entry(id).or_default();
        if id != ENGINE_PACK_ID && !manifest.depends.iter().any(|dep| dep.id == ENGINE_PACK_ID) {
            errors.push(ContentError::EngineDependency(manifest.id.clone()));
        }
        for dep in &manifest.depends {
            match by_id.get(dep.id.as_str()).and_then(|&i| manifests.get(i)) {
                None => errors.push(ContentError::MissingDependency {
                    pack: manifest.id.clone(),
                    dependency: dep.id.clone(),
                    range: dep.version.to_string(),
                }),
                Some(found) if !dep.version.matches(&found.version) => {
                    errors.push(ContentError::DependencyVersion {
                        pack: manifest.id.clone(),
                        dependency: dep.id.clone(),
                        range: dep.version.to_string(),
                        found: found.version.to_string(),
                    });
                }
                Some(_) => {
                    needs.entry(id).or_default().insert(dep.id.as_str());
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // Kahn's algorithm, the ready packs in id order.
    let mut waiting: BTreeMap<&str, BTreeSet<&str>> = needs;
    let mut order = Vec::with_capacity(manifests.len());
    while let Some(ready) = waiting
        .iter()
        .find(|(_, deps)| deps.is_empty())
        .map(|(&id, _)| id)
    {
        waiting.remove(ready);
        for deps in waiting.values_mut() {
            deps.remove(ready);
        }
        if let Some(&index) = by_id.get(ready) {
            order.push(index);
        }
    }
    if !waiting.is_empty() {
        return Err(vec![ContentError::DependencyCycle(
            waiting.keys().map(|id| (*id).to_owned()).collect(),
        )]);
    }
    Ok(order)
}

#[cfg(test)]
mod tests;
