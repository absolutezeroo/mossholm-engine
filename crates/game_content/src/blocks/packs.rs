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

pub use choice::{
    ChosenPacks, FormerIds, PackChoice, add_ons_of, choose_game, choose_packs, game_pack_of,
    packs_left_out, packs_made_for,
};

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{AIR_NAME, BlockRegistry, registry::MAX_BLOCK_NAME_LEN};

use super::tags::{BlockTag, PackTags, TagDecl, parse_tag_files, resolve_tags};
use super::{
    BlockDrops, BlockEntry, CollapseRule, Component, FallRule, Flooding, FluidRule, RevertRule,
    build_registry, parse_block_files, validate,
};
use crate::bodies::{BodySource, PackBodies, load_bodies};
use crate::gauges::{GaugeSource, PackGauges, load_gauges};
use crate::items::{ItemJoins, ItemPack, ItemRegistry, StrikesRules, load_hand, load_items};
use crate::modes::{ModeSource, ModeTable, load_modes};
use crate::screens::{MAX_SCREENS, ScreenDefs, SlotHolder, load_definitions};
use crate::skies::{PackSkies, SkyPack, load_skies};
use crate::{
    ContentError, LoadError,
    pack::{ENGINE_PACK_ID, PackManifest},
};

/// One pack's files as the caller read them: its folder as shown in messages
/// (`content/mossholm_survival`), the text of its `pack.ron`, its `blocks/` files
/// (`(path relative to blocks/, contents)`, as [`crate::blocks::load_engine_pack`] takes them), its
/// `block_tags/` files (ADR 0040), its `items/` files (ADR 0023), its `bodies/` files (ADR 0055),
/// its `screens/` files (ADR 0071), its `skies/` files (ADR 0080), its `gauges/` files
/// (ADR 0086) and its `modes/` files (ADR 0099), listed the same way; a folder that is not there has none.
#[derive(Clone, Copy, Debug)]
pub struct PackSource<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a str,
    pub block_files: &'a [(S, S)],
    pub tag_files: &'a [(S, S)],
    pub item_files: &'a [(S, S)],
    pub body_files: &'a [(S, S)],
    pub screen_files: &'a [(S, S)],
    pub sky_files: &'a [(S, S)],
    pub gauge_files: &'a [(S, S)],
    pub mode_files: &'a [(S, S)],
    /// `hand.ron` alone, or nothing: how a bare hand strikes (ADR 0101).
    pub hand_files: &'a [(S, S)],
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
    /// Every screen's definition (ADR 0071).
    pub screens: ScreenDefs,
    /// Every sky's rules, and which one worlds have (ADR 0080).
    pub skies: PackSkies,
    /// Every gauge and its rules (ADR 0086).
    pub gauges: PackGauges,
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
    /// once the server has read the tables (`loot/`).
    pub drops: BTreeMap<String, BlockDrops>,
    /// The tags the item files join, resolved once `item_tags/` is read
    /// ([`crate::items::load_item_tags`]).
    pub item_joins: Vec<ItemJoins>,
}

/// What the blocks of a set of packs do on their own, by type name: server-side data, never in the
/// registry, its snapshot or its hash (clients see the cells change). One value from here to the
/// server's systems: a block mechanism more is a field more, which whoever takes it apart must name.
#[derive(Clone, Debug, Default)]
pub struct ServerRules {
    /// Each block type's `collapse` component (ADR 0045).
    pub collapse: BTreeMap<String, CollapseRule>,
    /// Each fluid type's spread and contact (ADR 0047); its motion is in the registry, shared.
    pub fluids: BTreeMap<String, FluidRule>,
    /// Each `floodable` type and the fluids that wash it away (ADR 0047).
    pub floodable: BTreeMap<String, Flooding>,
    /// Each type whose press goes back by itself (ADR 0041, `interact`'s `revert`).
    pub reverts: BTreeMap<String, RevertRule>,
    /// Each type's `falls` component (ADR 0045).
    pub falls: BTreeMap<String, FallRule>,
    /// The blocks that push, and how blocks take it (ADR 0057).
    pub pushes: super::components::Pushes,
    /// What blocks answer to what happens to them (ADR 0058).
    pub responds: super::components::Responds,
    /// The blocks that change as time passes (ADR 0053).
    pub timed: super::components::Timed,
    /// The blocks that take the cells around them (ADR 0060).
    pub spreads: super::components::Spreads,
    /// The blocks that give, carry and read a signal (ADR 0075).
    pub signals: super::components::Signals,
    /// The blocks that count what is around them, their items named once the server has read the packs'
    /// tags of them ([`super::load_sensed`]).
    pub senses: super::components::Senses,
    /// The cores of the structures players build, and the structures, once the server has read them
    /// ([`crate::structures::load_structures`], ADR 0094).
    pub matches: super::components::Matches,
    pub structures: crate::structures::PackStructures,
    /// The kinds of network each type offers, and on which faces in each state.
    pub networks: super::components::Networks,
    /// What each state of a type that harms or cushions does to bodies, by state index (ADR 0086).
    pub touch: BTreeMap<String, Vec<super::components::StateTouch>>,
    /// The kinds of harm, once the server has read them ([`crate::harms::load_harms`]).
    pub harms: crate::harms::PackHarms,
    /// The statuses, once the server has read them ([`crate::statuses::load_statuses`]).
    pub statuses: crate::statuses::PackStatuses,
    /// What the items that are consumed do to who consumes them (ADR 0086).
    pub consumed: crate::items::ConsumedItems,
    /// What the items do for whoever has them in hand (ADR 0086).
    pub held: crate::items::HeldItems,
    /// What goes into the items that hold stacks, their items named once the server has read the packs' tags
    /// of them ([`crate::items::load_holders`]).
    pub holders: crate::items::HolderItems,
    /// What the items do to who is struck with them (ADR 0101).
    pub striking: crate::items::StrikingItems,
    /// What becomes of the items that lie in the world (ADR 0091).
    pub lying: crate::items::LyingItems,
    /// Each type's `script` component: what a mod's script reads of the block (ADR 0050).
    pub scripted: BTreeMap<String, super::components::ScriptedBlock>,
    /// Each type's `container` component: the screen, `pack:name`, that shows what a cell of it
    /// holds (ADR 0088).
    pub containers: BTreeMap<String, String>,
    /// Each type's `opens` component: the screen, `pack:name`, that its use opens.
    pub opens: BTreeMap<String, String>,
    /// The types that declare `keeps_data`, by name.
    pub keeps_data: BTreeSet<String>,
    /// The types that work by themselves (ADR 0092), by name.
    pub works: BTreeMap<String, super::components::WorkingBlock>,
    /// The rules of the types that what a player holds changes, by name, as their files write them: the
    /// recipes' table has them resolved ([`crate::recipes::RecipeTable::worked`]).
    pub worked: BTreeMap<String, Vec<super::components::WorkedRule>>,
    /// What moves without a player: the sides of containers, and the blocks that gather and throw (ADR 0095),
    /// their items named once the server has read the packs' tags of them ([`super::load_moved`]).
    pub movers: super::components::Movers,
    /// The blocks that keep a fluid, and those that move it (ADR 0098), the fluids they accept named once
    /// every pack is read ([`super::load_reservoirs`]).
    pub reservoirs: super::components::Reservoirs,
    /// The items that burn in them.
    pub fuels: crate::items::FuelItems,
    /// The items that hold a fluid, as their files write them: the recipes' table has them resolved
    /// ([`crate::recipes::WorkedTable::pours`]).
    pub pouring: crate::items::PouringItems,
    /// The slots of the blocks' containers that say what they take, by screen: `slot_rules` looks
    /// for the items.
    pub accepts: BTreeMap<String, Vec<(std::ops::Range<u16>, crate::screens::Accepts)>>,
    /// What those slots take, once the server has read the recipes and the tags of items.
    pub slots: crate::screens::SlotRules,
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
    let mut sky_files: Vec<&[(S, S)]> = Vec::with_capacity(order.len());
    let mut gauge_files: Vec<&[(S, S)]> = Vec::with_capacity(order.len());
    let mut mode_files: Vec<&[(S, S)]> = Vec::with_capacity(order.len());
    let mut hand: Option<StrikesRules> = None;
    let mut sources = BTreeMap::new();
    let mut screens = BTreeMap::new();
    let mut accepts = BTreeMap::new();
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
        sky_files.push(pack.sky_files);
        gauge_files.push(pack.gauge_files);
        mode_files.push(pack.mode_files);
        let struck = load_hand(pack.dir, manifest, pack.hand_files, &mut errors);
        hand = hand.or(struck);
        for (stem, mut screen) in load_definitions(pack.dir, pack.screen_files, &mut errors) {
            let name = format!("{}:{stem}", manifest.id);
            if name.len() > MAX_BLOCK_NAME_LEN {
                errors.push(ContentError::Screen {
                    at: format!("{}/screens/{stem}.ron", pack.dir),
                    message: format!("`{name}` is past {MAX_BLOCK_NAME_LEN} bytes"),
                });
            }
            let accepted = screen.take_accepted();
            if !accepted.is_empty() {
                accepts.insert(name.clone(), accepted);
            }
            screens.insert(name, screen);
        }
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
    let (items, consumed, lying, fuels, pouring, held, holders, mut striking, item_joins) =
        load_items(&item_packs, &mut errors);
    striking.hand = hand;
    for (manifest, _) in &loaded {
        if let Some(stem) = &manifest.inventory_screen
            && !screens.contains_key(&format!("{}:{stem}", manifest.id))
        {
            errors.push(ContentError::InventoryScreen {
                pack: manifest.id.clone(),
                name: stem.clone(),
            });
        }
    }
    let keeps_data: BTreeSet<String> = (loaded.iter())
        .flat_map(|(_, blocks)| blocks)
        .filter(|block| super::components::type_keeps_data(block))
        .map(|block| block.name.clone())
        .collect();
    let containers: BTreeMap<String, String> = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| {
            let screen = super::components::type_container(block)?;
            let shown = screens
                .get(screen)
                .map_or(0, |screen| screen.slots_of(SlotHolder::Block));
            if shown == 0 {
                errors.push(ContentError::Screen {
                    at: block.file.clone(),
                    message: format!(
                        "`container`: `{screen}` is no screen with a `from: Block` slot group"
                    ),
                });
            }
            Some((block.name.clone(), screen.to_owned()))
        })
        .collect();
    let mut works = BTreeMap::new();
    for block in loaded.iter().flat_map(|(_, blocks)| blocks) {
        let screen = super::components::type_container(block).and_then(|name| screens.get(name));
        match super::components::working(block, screen) {
            None => {}
            Some(Ok(working)) => {
                works.insert(block.name.clone(), working);
            }
            Some(Err(wrong)) => {
                errors.extend(wrong.into_iter().map(|message| ContentError::Screen {
                    at: block.file.clone(),
                    message,
                }));
            }
        }
    }
    for block in loaded.iter().flat_map(|(_, blocks)| blocks) {
        let screen = super::components::type_container(block).map(|name| screens.get(name));
        let wrong = super::components::group_problems(block, screen).into_iter();
        errors.extend(wrong.map(|message| ContentError::Screen {
            at: block.file.clone(),
            message,
        }));
    }
    for (name, screen) in holders.screens() {
        let held = screens.get(screen);
        let shown = held.map_or(0, |screen| screen.slots_of(SlotHolder::Held));
        // One whose own file is wrong is no item, and told already.
        let slots = (items.iter().find(|item| item.name == name))
            .and_then(|item| item.holds)
            .map_or(shown, |holds| holds.slots);
        let problem = if shown == 0 {
            format!("`screen`: `{screen}` is no screen with a `from: Held` slot group")
        } else if shown > slots {
            format!("`screen`: `{screen}` shows {shown} slots `from: Held`, and it holds {slots}")
        } else {
            continue;
        };
        let (pack, stem) = name.split_once(':').unwrap_or(("", name));
        errors.push(ContentError::Item {
            at: format!("{pack}/items/{stem}.ron"),
            error: crate::items::ItemError::BadHolder {
                name: name.to_owned(),
                problem,
            },
        });
    }
    let mut opens = BTreeMap::new();
    for block in loaded.iter().flat_map(|(_, blocks)| blocks) {
        let Some(screen) = super::components::type_opens(block) else {
            continue;
        };
        let problem = match screens.get(screen) {
            None => Some(format!("`opens`: no loaded pack has the screen `{screen}`")),
            Some(shown) if shown.slots_of(SlotHolder::Block) > 0 => Some(format!(
                "`opens`: `{screen}` has a `from: Block` slot group, for a block with `container`"
            )),
            Some(shown) if shown.slots_of(SlotHolder::Held) > 0 => Some(format!(
                "`opens`: `{screen}` has a `from: Held` slot group, for an item that `holds` stacks"
            )),
            Some(_) => None,
        };
        errors.extend(problem.map(|message| ContentError::Screen {
            at: block.file.clone(),
            message,
        }));
        opens.insert(block.name.clone(), screen.to_owned());
    }
    if screens.len() > MAX_SCREENS {
        errors.push(ContentError::Screen {
            at: "the screens".to_owned(),
            message: format!("{} screens, at most {MAX_SCREENS}", screens.len()),
        });
    }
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
    let sky_packs: Vec<SkyPack<'_, S>> = loaded
        .iter()
        .zip(&dirs)
        .zip(&sky_files)
        .map(|(((manifest, _), dir), files)| SkyPack {
            dir,
            manifest,
            files,
        })
        .collect();
    let skies = match load_skies(&sky_packs) {
        Ok(skies) => skies,
        Err(LoadError::Invalid(found)) => {
            errors.extend(found);
            PackSkies::default()
        }
        Err(other) => return Err(other),
    };
    let gauge_packs: Vec<GaugeSource<'_, S>> = loaded
        .iter()
        .zip(&dirs)
        .zip(&gauge_files)
        .map(|(((manifest, _), dir), files)| GaugeSource {
            dir,
            manifest,
            files,
        })
        .collect();
    let gauges = match load_gauges(&gauge_packs) {
        Ok(gauges) => gauges,
        Err(LoadError::Invalid(found)) => {
            errors.extend(found);
            PackGauges::default()
        }
        Err(other) => return Err(other),
    };
    let mode_packs: Vec<ModeSource<'_, S>> = loaded
        .iter()
        .zip(&dirs)
        .zip(&mode_files)
        .map(|(((manifest, _), dir), files)| ModeSource {
            dir,
            manifest,
            files,
        })
        .collect();
    let modes = match load_modes(&mode_packs, &screens) {
        Ok(modes) => modes,
        Err(LoadError::Invalid(found)) => {
            errors.extend(found);
            ModeTable::default()
        }
        Err(other) => return Err(other),
    };
    let registry = build_registry(errors, &loaded, &tags)
        .map_err(|error| super::positions::placed(error, packs, &manifests))?;
    // Every item was held to the same rules as it was read, against the same blocks.
    let hand = striking.hand.as_ref().map(StrikesRules::told);
    let items = ItemRegistry::new(items, &registry).and_then(|items| items.with_hand(hand));
    let items = items.map_err(|error| {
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
    let signals =
        super::components::Signals::of(loaded.iter().flat_map(|(_, blocks)| blocks), &registry);
    let senses =
        super::components::senses_of(loaded.iter().flat_map(|(_, blocks)| blocks), &registry);
    let movers = super::components::moving(
        loaded
            .iter()
            .flat_map(|(_, blocks)| blocks)
            .filter_map(|block| {
                let screen = super::components::type_container(block)?;
                Some((block, screens.get(screen)?))
            }),
        &registry,
    );
    let worked = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), super::components::type_worked(block)?)))
        .collect();
    let reservoirs =
        super::components::reservoirs_of(loaded.iter().flat_map(|(_, blocks)| blocks), &registry);
    let matches = super::components::matches_of(loaded.iter().flat_map(|(_, blocks)| blocks));
    let networks =
        super::components::networks_of(loaded.iter().flat_map(|(_, blocks)| blocks), &registry);
    let touch = super::components::touches(loaded.iter().flat_map(|(_, blocks)| blocks), &registry);
    let scripted = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), super::components::type_script(block)?)))
        .collect();
    let drops = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .filter_map(|block| Some((block.name.clone(), block.drops.clone()?)))
        .collect();
    let components = loaded
        .iter()
        .flat_map(|(_, blocks)| blocks)
        .map(|block| (block.name.clone(), super::components::written(block)))
        .collect();
    Ok(LoadedPacks {
        registry,
        items,
        bodies,
        screens: ScreenDefs::new(screens),
        skies,
        gauges,
        modes,
        components,
        rules: ServerRules {
            collapse,
            fluids,
            floodable,
            reverts,
            falls,
            pushes,
            responds,
            timed,
            spreads,
            signals,
            senses,
            matches,
            networks,
            structures: crate::structures::PackStructures::default(),
            touch,
            harms: crate::harms::PackHarms::default(),
            statuses: crate::statuses::PackStatuses::default(),
            consumed,
            held,
            holders,
            striking,
            lying,
            scripted,
            containers,
            opens,
            keeps_data,
            works,
            worked,
            movers,
            reservoirs,
            fuels,
            pouring,
            accepts,
            slots: crate::screens::SlotRules::default(),
        },
        drops,
        item_joins,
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
