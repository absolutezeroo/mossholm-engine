//! Loading an ordered set of packs (ADR 0011, ADR 0039): the engine pack `mossholm` and the
//! packs built on it (the game pack `mossholm_survival`, later mods), each read from its own
//! files, ordered by their dependencies (topological, ties broken by pack id, never the order
//! they were found in), each registering only its own namespace. No I/O: the caller reads the
//! folders.
//!
//! This is ADR 0011's minimal subset ADR 0039 needs: hard dependencies with semver ranges, no
//! optional dependency and no override yet (two packs never define one name: namespaces
//! differ, and a pack only registers its own). Which of the packs of a content folder a world
//! plays with is [`choice`]'s.

mod choice;
mod rules;
mod shown;

pub use choice::{
    ChosenPacks, FormerIds, PackChoice, add_ons_of, choose_game, choose_packs, game_pack_of,
    packs_left_out, packs_made_for,
};
pub use rules::ServerRules;

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{AIR_NAME, BlockRegistry, registry::MAX_BLOCK_NAME_LEN};

use super::components::{Covers, Named};
use super::tags::{BlockTag, PackTags, TagDecl, parse_tag_files, resolve_tags};
use super::{BlockDrops, BlockEntry, Component, build_registry, parse_block_files, validate};
use crate::block_names::TaggedBlocks;
use crate::bodies::{BodySource, LoadedBodies, PackBodies, load_bodies};
use crate::gauges::{GaugeSource, LoadedGauges, PackGauges, load_gauges};
use crate::items::{
    ItemBlock, ItemChanges, ItemError, ItemJoins, ItemPack, ItemRegistry, ItemType, LoadedItems,
    StrikesRules, ThrownItems, item_at, load_hand, load_items,
};
use crate::modes::{ModeSource, ModeTable, load_modes};
use crate::projectiles::{FlightTable, LoadedProjectiles, ProjectilePack, load_projectiles};
use crate::screens::{ScreenDef, ScreenDefs, load_definitions};
use crate::skies::{LoadedSkies, PackSkies, SkyPack, load_skies};
use crate::{
    ContentError, LoadError,
    pack::{ENGINE_PACK_ID, PackManifest},
};

/// One pack's files as the caller read them: its folder as shown in messages
/// (`content/mossholm_survival`), the text of its `pack.ron`, its `blocks/` files
/// (`(path relative to blocks/, contents)`, as [`crate::blocks::load_engine_pack`] takes them), its
/// `tags/blocks/` files (ADR 0040), its `items/` and `item_changes/` files (ADR 0023), its `projectiles/` files (ADR 0106), its `bodies/` and
/// `body_changes/` files (ADR 0055), its `screens/` files (ADR 0071), its `world/skies/` files (ADR 0080), its
/// `rules/gauges/` and `rules/gauge_changes/` files (ADR 0086) and its `rules/modes/` and `rules/mode_changes/` files (ADR 0099),
/// listed the same way; a folder that is not there has none.
#[derive(Clone, Copy, Debug)]
pub struct PackSource<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a str,
    pub block_files: &'a [(S, S)],
    pub tag_files: &'a [(S, S)],
    pub item_files: &'a [(S, S)],
    pub item_change_files: &'a [(S, S)],
    pub projectile_files: &'a [(S, S)],
    pub body_files: &'a [(S, S)],
    pub body_change_files: &'a [(S, S)],
    pub screen_files: &'a [(S, S)],
    pub sky_files: &'a [(S, S)],
    pub gauge_files: &'a [(S, S)],
    pub gauge_change_files: &'a [(S, S)],
    pub mode_files: &'a [(S, S)],
    pub mode_change_files: &'a [(S, S)],
    /// `hand.ron` alone, or nothing: how a bare hand strikes (ADR 0101).
    pub hand_files: &'a [(S, S)],
}

/// The files of one pack that [`load_packs`] takes, read and owned: [`Self::source`] lends them. A field a
/// folder, `(file name, contents)` as [`PackSource`] has them.
#[derive(Clone, Debug)]
pub struct PackTexts {
    /// The pack's folder as messages show it.
    pub dir: String,
    /// The text of its `pack.ron`.
    pub manifest: String,
    pub blocks: Vec<(String, String)>,
    pub block_tags: Vec<(String, String)>,
    pub items: Vec<(String, String)>,
    pub item_changes: Vec<(String, String)>,
    pub projectiles: Vec<(String, String)>,
    pub bodies: Vec<(String, String)>,
    pub body_changes: Vec<(String, String)>,
    pub screens: Vec<(String, String)>,
    pub skies: Vec<(String, String)>,
    pub gauges: Vec<(String, String)>,
    pub gauge_changes: Vec<(String, String)>,
    pub modes: Vec<(String, String)>,
    pub mode_changes: Vec<(String, String)>,
    /// `hand.ron` alone, or nothing.
    pub hand: Vec<(String, String)>,
}

impl PackTexts {
    /// Those of the pack whose folder is shown as `dir` and whose `pack.ron` is `manifest`. `folder` gives the files
    /// of a folder of the pack, none when it is not there; `file`, a file of the pack's own folder.
    pub fn read<E>(
        dir: String,
        manifest: String,
        mut folder: impl FnMut(&'static str) -> Result<Vec<(String, String)>, E>,
        file: impl FnOnce(&'static str) -> Result<Option<String>, E>,
    ) -> Result<Self, E> {
        const HAND: &str = "player/hand.ron";
        Ok(Self {
            dir,
            manifest,
            blocks: folder("blocks")?,
            block_tags: folder("tags/blocks")?,
            items: folder("items")?,
            item_changes: folder("item_changes")?,
            projectiles: folder("projectiles")?,
            bodies: folder("bodies")?,
            body_changes: folder("body_changes")?,
            screens: folder("screens")?,
            skies: folder("world/skies")?,
            gauges: folder("rules/gauges")?,
            gauge_changes: folder("rules/gauge_changes")?,
            modes: folder("rules/modes")?,
            mode_changes: folder("rules/mode_changes")?,
            hand: (file(HAND)?.into_iter())
                .map(|text| (HAND.to_owned(), text))
                .collect(),
        })
    }

    #[must_use]
    pub fn source(&self) -> PackSource<'_, String> {
        PackSource {
            dir: &self.dir,
            manifest: &self.manifest,
            block_files: &self.blocks,
            tag_files: &self.block_tags,
            item_files: &self.items,
            item_change_files: &self.item_changes,
            projectile_files: &self.projectiles,
            body_files: &self.bodies,
            body_change_files: &self.body_changes,
            screen_files: &self.screens,
            sky_files: &self.skies,
            gauge_files: &self.gauges,
            gauge_change_files: &self.gauge_changes,
            mode_files: &self.modes,
            mode_change_files: &self.mode_changes,
            hand_files: &self.hand,
        }
    }
}

/// A set of packs loaded together: the registry of all their blocks, the manifests in load
/// order (the engine pack first), and each block type's source file (pack id, then the path
/// inside the pack), for off-game tools.
#[derive(Clone, Debug)]
pub struct LoadedPacks {
    pub registry: BlockRegistry,
    /// Every item type: the block items and those of the `items/` files (ADR 0023).
    pub items: ItemRegistry,
    /// The items that packs changed (`item_changes/`), by name: for whoever reads what they name ([`Self::item_pack`])
    /// or says what is wrong of one ([`Self::item_at`]). Neither in the content hash nor sent.
    pub item_changes: BTreeMap<String, ItemChanges>,
    /// Every body as the packs have changed it, and which one players have (ADR 0055).
    pub bodies: PackBodies,
    /// The files of `body_changes/` that each changed body is made with, by its name: for whoever says what is wrong
    /// of a body. Neither in the content hash nor sent.
    pub body_changes: BTreeMap<String, Vec<String>>,
    /// Every screen's definition (ADR 0071).
    pub screens: ScreenDefs,
    /// Every sky's rules, and which one worlds have (ADR 0080).
    pub skies: PackSkies,
    /// Every gauge and its rules, as the packs have changed them (ADR 0086).
    pub gauges: PackGauges,
    /// The files of `rules/gauge_changes/` that each changed gauge is made with, by its name: for whoever says what is
    /// wrong of a gauge ([`Self::gauge_at`]). Neither in the content hash nor sent.
    pub gauge_changes: BTreeMap<String, Vec<String>>,
    /// Every mode, and the one a new world proposes (ADR 0099).
    pub modes: ModeTable,
    pub manifests: Vec<PackManifest>,
    pub sources: BTreeMap<String, String>,
    /// Each block type's components as its file writes them, by type name, then by component
    /// (with its condition in a permutation): what the content report compares, whichever side
    /// reads them.
    pub components: BTreeMap<String, BTreeMap<String, String>>,
    /// Every block tag of the packs with its members, by id (ADR 0040).
    pub tags: BTreeMap<String, BlockTag>,
    /// What the blocks do on their own, for the server alone.
    pub rules: ServerRules,
    /// What the blocks whose file says so give when they go, by type name: what it names is looked for
    /// once the server has read the tables (`crafting/loot/`).
    pub drops: BTreeMap<String, BlockDrops>,
    /// The tags the item files join, resolved once `tags/items/` is read
    /// ([`crate::pack_rules::load_item_tags`]).
    pub item_joins: Vec<ItemJoins>,
}

impl LoadedPacks {
    /// The gauge `name` as messages show it where one of its rules is wrong: with the files that changed it, which may be
    /// the ones at fault.
    pub(crate) fn gauge_at(&self, name: &str) -> String {
        match self.gauge_changes.get(name) {
            Some(files) => format!("gauge `{name}`, changed by {}", files.join(", ")),
            None => format!("gauge `{name}`"),
        }
    }

    /// The pack that what the item `name` says is held to, for the names it may say: its own, which a changed item has
    /// with what the packs that changed it may name too.
    pub(crate) fn item_pack(&self, name: &str) -> Option<&PackManifest> {
        let changed = self.item_changes.get(name).map(|changes| &changes.pack);
        changed.or_else(|| self.manifest(name.split_once(':')?.0))
    }

    /// The file of the item `name` as messages show it, with those that changed it, which may be the ones at fault.
    pub(crate) fn item_at(&self, name: &str) -> String {
        item_at(name, &self.item_changes)
    }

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

/// One pack of a set: its files, and what those that need no other pack say.
struct ReadPack<'a, S> {
    files: &'a PackSource<'a, S>,
    manifest: &'a PackManifest,
    blocks: Vec<BlockEntry>,
    tags: Vec<TagDecl>,
    /// How a bare hand strikes, where the pack says it.
    hand: Option<StrikesRules>,
    /// Its screens, by full name.
    screens: Vec<(String, ScreenDef)>,
}

impl<'a, S: AsRef<str>> ReadPack<'a, S> {
    /// Reads the pack alone; what is wrong goes in `errors`, in the order of the files here.
    fn of(
        files: &'a PackSource<'a, S>,
        manifest: &'a PackManifest,
        errors: &mut Vec<ContentError>,
    ) -> Self {
        let (blocks, found) = parse_block_files(manifest, files.dir, files.block_files);
        errors.extend(found);
        let (tags, found) = parse_tag_files(manifest, files.dir, files.tag_files);
        errors.extend(found);
        let hand = load_hand(files.dir, manifest, files.hand_files, errors);
        let mut screens = Vec::with_capacity(files.screen_files.len());
        for (stem, screen) in load_definitions(files.dir, files.screen_files, errors) {
            let name = format!("{}:{stem}", manifest.id);
            if name.len() > MAX_BLOCK_NAME_LEN {
                errors.push(ContentError::Screen {
                    at: format!("{}/screens/{stem}.ron", files.dir),
                    message: format!("`{name}` is past {MAX_BLOCK_NAME_LEN} bytes"),
                });
            }
            screens.push((name, screen));
        }
        errors.extend(validate(manifest, &blocks));
        // A block's name is `<pack id>:<file stem>`: only the engine pack can define air.
        if manifest.id == ENGINE_PACK_ID && !blocks.iter().any(|block| block.name == AIR_NAME) {
            errors.push(ContentError::MissingAir);
        }
        Self {
            files,
            manifest,
            blocks,
            tags,
            hand,
            screens,
        }
    }

    /// The file of each of its blocks, from the pack's id on, by the block's name.
    fn sources(&self) -> impl Iterator<Item = (String, String)> {
        self.blocks.iter().map(|block| {
            let inside = (block.file.strip_prefix(self.files.dir))
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(&block.file);
            (block.name.clone(), format!("{}/{inside}", self.manifest.id))
        })
    }
}

/// What is wrong of the blocks that the components of `blocks` name, block by block; `known` is the block of a name.
fn name_problems<'a>(
    blocks: &[&'a BlockEntry],
    known: impl Fn(&str) -> Option<Named<'a>> + Copy,
    (tags, covers): (&BTreeMap<String, BlockTag>, &Covers),
) -> Vec<ContentError> {
    let turned = super::components::Turned::of(blocks.iter().copied());
    let losses = super::components::losses(blocks.iter().copied());
    let values = super::components::TagValues::of(tags, known);
    let mut errors = Vec::new();
    for &block in blocks {
        errors.extend(super::components::fluid_name_problems(
            block, known, &turned,
        ));
        errors.extend(super::components::becomes_name_problems(
            block, known, &losses,
        ));
        errors.extend(super::components::push_name_problems(block, known));
        errors.extend(super::components::responds_name_problems(
            block, known, &values,
        ));
        errors.extend(super::components::timed_name_problems(
            block, known, &values,
        ));
        errors.extend(super::components::spread_name_problems(
            block, known, &values, covers,
        ));
    }
    errors
}

/// Loads `packs` together (module doc). The engine pack ([`ENGINE_PACK_ID`]) must be among them
/// and define `mossholm:air`; every other pack depends on it. Ids:
/// air first, then each pack's blocks in load order, a pack's sorted by name, so the same set
/// of packs always gives the same content ids whatever order they are passed in. Every error of
/// every pack is reported at once.
///
/// The packs are one list, in load order, that each kind of files is read from: a kind more is a step more, never a
/// list beside it.
pub fn load_packs<S: AsRef<str>>(packs: &[PackSource<'_, S>]) -> Result<LoadedPacks, LoadError> {
    let manifests = parse_manifests(packs.iter().map(|pack| (pack.dir, pack.manifest)))?;
    let order = load_order(&manifests).map_err(LoadError::Invalid)?;
    let mut errors: Vec<ContentError> = Vec::new();
    let mut read: Vec<ReadPack<'_, S>> = (order.into_iter())
        .filter_map(|index| Some((packs.get(index)?, manifests.get(index)?)))
        .map(|(files, manifest)| ReadPack::of(files, manifest, &mut errors))
        .collect();
    // The first pack that says it.
    let hand = read.iter_mut().find_map(|pack| pack.hand.take());
    let mut screens = BTreeMap::new();
    let mut accepts = BTreeMap::new();
    for pack in &mut read {
        for (name, mut screen) in std::mem::take(&mut pack.screens) {
            let accepted = screen.take_accepted();
            if !accepted.is_empty() {
                accepts.insert(name.clone(), accepted);
            }
            screens.insert(name, screen);
        }
    }
    let blocks: Vec<&BlockEntry> = read.iter().flat_map(|pack| &pack.blocks).collect();
    let pack_tags: Vec<PackTags<'_>> = (read.iter())
        .map(|pack| PackTags {
            manifest: pack.manifest,
            dir: pack.files.dir,
            blocks: &pack.blocks,
            tags: &pack.tags,
        })
        .collect();
    let (tags, found) = resolve_tags(&pack_tags);
    errors.extend(found);
    errors.extend(check_tag_readers(&pack_tags, &tags));
    let named: BTreeMap<&str, Named<'_>> = (blocks.iter())
        .map(|&block| (block.name.as_str(), Named::of(block)))
        .collect();
    let covers = Covers::of(blocks.iter().copied(), &tags, |name| {
        named.get(name).copied()
    });
    errors.extend(name_problems(
        &blocks,
        |name| named.get(name).copied(),
        (&tags, &covers),
    ));
    let item_packs: Vec<ItemPack<'_, S>> = (read.iter())
        .map(|pack| ItemPack {
            dir: pack.files.dir,
            manifest: pack.manifest,
            blocks: (pack.blocks.iter())
                .map(|block| ItemBlock {
                    name: &block.name,
                    makes_item: block.makes_item(),
                })
                .collect(),
            item_files: pack.files.item_files,
            item_changes: pack.files.item_change_files,
        })
        .collect();
    let tagged: TaggedBlocks<'_> = (tags.iter())
        .map(|(name, tag)| (name.as_str(), &tag.members))
        .collect();
    let LoadedItems {
        mut items,
        rules: mut item_rules,
        joins: item_joins,
        changes: item_changes,
    } = load_items(&item_packs, &tagged, &mut errors);
    let projectile_packs: Vec<ProjectilePack<'_, S>> = (read.iter())
        .map(|pack| ProjectilePack {
            dir: pack.files.dir,
            manifest: pack.manifest,
            files: pack.files.projectile_files,
        })
        .collect();
    let known: BTreeSet<&str> = named.keys().copied().collect();
    let LoadedProjectiles {
        flights,
        rules: projectiles,
    } = load_projectiles(&projectile_packs, (&known, &tagged), &mut errors);
    fly_as(&mut items, (&item_rules.thrown, &flights), &mut errors);
    item_rules.striking.hand = hand;
    for manifest in read.iter().map(|pack| pack.manifest) {
        if let Some(stem) = &manifest.inventory_screen
            && !screens.contains_key(&format!("{}:{stem}", manifest.id))
        {
            errors.push(ContentError::InventoryScreen {
                pack: manifest.id.clone(),
                name: stem.clone(),
            });
        }
    }
    let shown = shown::shown(
        blocks.iter().copied(),
        (&items, &item_rules.holders, &item_changes),
        &screens,
        &mut errors,
    );
    let body_packs: Vec<BodySource<'_, S>> = (read.iter())
        .map(|pack| BodySource {
            dir: pack.files.dir,
            manifest: pack.manifest,
            files: pack.files.body_files,
            changes: pack.files.body_change_files,
        })
        .collect();
    let LoadedBodies {
        bodies,
        noises,
        changed_by,
    } = or_told(load_bodies(&body_packs), &mut errors)?;
    let sky_packs: Vec<SkyPack<'_, S>> = (read.iter())
        .map(|pack| SkyPack {
            dir: pack.files.dir,
            manifest: pack.manifest,
            files: pack.files.sky_files,
        })
        .collect();
    let LoadedSkies { skies, daylight } = or_told(load_skies(&sky_packs), &mut errors)?;
    let gauge_packs: Vec<GaugeSource<'_, S>> = (read.iter())
        .map(|pack| GaugeSource {
            dir: pack.files.dir,
            manifest: pack.manifest,
            files: pack.files.gauge_files,
            changes: pack.files.gauge_change_files,
        })
        .collect();
    let LoadedGauges {
        gauges,
        changed_by: gauge_changes,
    } = or_told(load_gauges(&gauge_packs), &mut errors)?;
    let mode_packs: Vec<ModeSource<'_, S>> = (read.iter())
        .map(|pack| ModeSource {
            dir: pack.files.dir,
            manifest: pack.manifest,
            files: pack.files.mode_files,
            changes: pack.files.mode_change_files,
        })
        .collect();
    let modes = or_told(load_modes(&mode_packs, &screens), &mut errors)?;
    let pack_blocks: Vec<(&PackManifest, &[BlockEntry])> = (read.iter())
        .map(|pack| (pack.manifest, pack.blocks.as_slice()))
        .collect();
    let registry = build_registry(errors, &pack_blocks, &tags)
        .map_err(|error| super::positions::placed(error, packs, &manifests))?;
    // Every item was held to the same rules as it was read, against the same blocks.
    let hand = item_rules.striking.hand.as_ref().map(StrikesRules::told);
    let items = ItemRegistry::new(items, &registry)
        .and_then(|items| items.with_hand(hand))
        .and_then(|items| items.with_flights(flights));
    let items = items.map_err(|error| {
        LoadError::Invalid(vec![ContentError::Item {
            at: "the items".to_owned(),
            error,
        }])
    })?;
    let mut rules = ServerRules::of(
        &blocks,
        (&registry, &tags, &covers),
        (&screens, shown, accepts),
        item_rules,
        (noises, daylight),
    );
    rules.projectiles = projectiles;
    let drops = (blocks.iter())
        .filter_map(|block| Some((block.name.clone(), block.drops.clone()?)))
        .collect();
    let components = (blocks.iter())
        .map(|block| (block.name.clone(), super::components::written(block)))
        .collect();
    Ok(LoadedPacks {
        registry,
        items,
        item_changes,
        bodies,
        body_changes: changed_by,
        screens: ScreenDefs::new(screens),
        skies,
        gauges,
        gauge_changes,
        modes,
        components,
        rules,
        drops,
        item_joins,
        manifests: read.iter().map(|pack| pack.manifest.clone()).collect(),
        sources: read.iter().flat_map(|pack| pack.sources()).collect(),
        tags,
    })
}

/// Gives each of `items` the number of the projectile it flies as, among `flights`; one that is none goes in `errors`.
fn fly_as(
    items: &mut [ItemType],
    (thrown, flights): (&ThrownItems, &FlightTable),
    errors: &mut Vec<ContentError>,
) {
    for item in items {
        let Some(projectile) = thrown.projectile_of(&item.name) else {
            continue;
        };
        item.projectile = flights.number(projectile);
        if item.projectile.is_none() {
            errors.push(ContentError::Item {
                at: "the items".to_owned(),
                error: ItemError::BadThrown {
                    name: item.name.clone(),
                    section: "projectile",
                    problem: format!("no loaded pack has the projectile `{projectile}`"),
                },
            });
        }
    }
}

/// What was `read`, or nothing with its mistakes added to `errors`, so that those of the other files are told with
/// them. Any other error ends the load.
fn or_told<T: Default>(
    read: Result<T, LoadError>,
    errors: &mut Vec<ContentError>,
) -> Result<T, LoadError> {
    match read {
        Err(LoadError::Invalid(found)) => {
            errors.extend(found);
            Ok(T::default())
        }
        read => read,
    }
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
        match crate::pack::parse_manifest(text) {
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
