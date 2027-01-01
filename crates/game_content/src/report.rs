//! The content report: what a loaded pack costs against the
//! format's caps, per block type, in a canonical text that diffs well, and what changed since
//! an earlier report (`compare.rs`). Pure: the `content_report` example reads the pack folder
//! (`cargo xtask content-report`).
//!
//! The id counter alone does not say whether a registry fits: the snapshot's preimage
//! ([`encode_preimage`](crate::encode_preimage)) is capped at
//! [`MAX_SNAPSHOT_LEN`](game_voxel::registry::MAX_SNAPSHOT_LEN) bytes and grows with the length of every state key, so a long prefix
//! can reach that cap long before the 65,536 ids. The report counts both, and attributes
//! **every** preimage byte: each block type's rows (name, flags, colour, its row state) and
//! definition, the bytes shared by all (version byte, list lengths), the rows of no type
//! (a world's placeholders) and the shape tables. They add up to `encode_preimage(..).len()`
//! exactly (test `every_preimage_byte_is_attributed`): a layout change that forgets this
//! module fails there.
//!
//! Format 2 adds the provenance the registry does not keep (the
//! pack and its version, each type's file: [`ContentReport::of_pack`]) and one line per state
//! (canonical key, id, flags, the support each face offers: [`describe_state`](crate::describe::describe_state)).
//!
//! Format 17 (audit 2, COMPOSANTS-05) adds each block's components as its file writes them: the
//! registry holds only what clients share, so what the server alone reads (`timed`, `responds`,
//! `falls`, half of `fluid`, `pushes` and `interact`...) changed without a word.
//!
//! Format 28 adds how one has each thing (`making.rs`), so that an update tells what nobody can make any more.

mod compare;
mod making;
mod size;
mod stored;
#[cfg(test)]
mod tests;
mod text;
mod types;

pub use compare::{Capacity, Change, compare_reports, render_changes};
pub use making::{Making, WayReport, land_blocks};

use std::collections::BTreeMap;

use game_voxel::{BlockId, BlockRegistry, registry::BlockType};
use serde::{Deserialize, Serialize};

use crate::content_hash::{
    encode_bodies, encode_gauges, encode_items, encode_modes, encode_recipes, encode_screens,
    encode_skies,
};
use crate::gauges::GaugeTable;
use crate::modes::ModeTable;
use crate::recipes::RecipeTable;
use crate::screens::{ScreenDefs, SlotHolder};
use crate::skies::PackSkies;
use crate::{
    ParseError,
    appearance::ResolvedAppearances,
    blocks::{LoadedPack, LoadedPacks},
    bodies::PackBodies,
    items::ItemRegistry,
};
use size::{shape_table_len, string_len, tag_table_len, varint_len};
pub(crate) use types::{describe_cells, describe_fluid};
use types::{keep_longest, type_report};

/// Version of the report's RON form: a file of another version is refused, never misread
/// (2: packs, each type's file and per-state lines, O01-b; 3: what states need to stand as
/// `face area` and the blocks a type stands on; 4: block tags, ADR 0040; 5: each
/// state's light, ADR 0042; 6: each type's sky cap, ADR 0042's amendment of 2026-12-20; 7: each
/// type's branching; 8: each fluid type's motion, ADR 0047; 9: whether each
/// type holds fluid, ADR 0047's pair rule; 10: each state's movement surface, ADR 0051;
/// 12: how each state is climbed and moves bodies, ADR 0051; 13: a surface's sneaking bounce,
/// cap and sprint; 14: the most faces a cell of each type draws box by box; 15: what each type leaves
/// in its place, ADR 0033; 16: where the cells of each type's blocks lie, ADR 0056; 17: the item
/// types, ADR 0023; 18: what mining each type takes, ADR 0021; 19: the bodies, ADR 0055; 20: what
/// each body says; 21: each type's components as written, and a shape digest of shapes alone;
/// 22: the screen definitions, ADR 0071; 23: the skies' rules, ADR 0080;
/// 24: the gauges, ADR 0086; 25: the recipes, ADR 0092; 26: the modes, ADR 0099; 27: former names of properties, how much
/// each block keeps, and a digest of each state's shapes; 28: every way to have something).
pub const REPORT_FORMAT: u32 = 28;

/// Bytes one drawn face takes in the graphics card's memory: four vertices of twelve bytes and six
/// indices of four (`game_client`'s terrain mesh, checked against this figure when it compiles).
pub const MESH_FACE_BYTES: usize = 72;

/// The first 12 hex digits of the BLAKE3 of a table's bytes.
fn table_digest(encoded: &[u8]) -> String {
    let mut digest = blake3::hash(encoded).to_hex().to_string();
    digest.truncate(12);
    digest
}

/// Most ids a registry may have: every `BlockId` (a `u16`).
pub const MAX_IDS: usize = u16::MAX as usize + 1;

/// A registry's content report ([`ContentReport::new`]). Its RON form ([`to_ron`](Self::to_ron))
/// is what an update is compared against ([`compare_reports`]).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentReport {
    /// [`REPORT_FORMAT`] when written.
    pub format: u32,
    /// The packs loaded, in load order; empty when the report was made from a registry alone
    /// ([`ContentReport::new`]).
    pub packs: Vec<PackReport>,
    /// Rows of the registry (one per state, plus a world's placeholders and aliases).
    pub ids: usize,
    pub types: usize,
    /// `encode_preimage(..).len()`, against [`MAX_SNAPSHOT_LEN`](game_voxel::registry::MAX_SNAPSHOT_LEN).
    pub preimage_bytes: usize,
    /// The version byte and the three list lengths.
    pub shared_bytes: usize,
    /// Rows of no type (a world's placeholders; none in a pack's own registry) and their bytes.
    pub untyped_rows: usize,
    pub untyped_bytes: usize,
    /// The deduplicated shape tables, their bytes and sizes.
    pub shape_table_bytes: usize,
    /// The block tags shared code reads (ADR 0040), their bytes at the preimage's end.
    pub tag_table_bytes: usize,
    /// Item types (ADR 0023), and their bytes at the preimage's end.
    pub items: usize,
    pub item_table_bytes: usize,
    /// What the item table says, as a digest: a change may keep every total.
    pub item_table_digest: String,
    /// The bodies (ADR 0055), by name, and their bytes at the preimage's end.
    pub bodies: Vec<BodyReport>,
    pub body_table_bytes: usize,
    /// The screen definitions (ADR 0071), and their bytes at the preimage's end.
    pub screens: usize,
    pub screen_table_bytes: usize,
    /// The skies (ADR 0080), by name, and their bytes at the preimage's end.
    pub skies: Vec<SkyReport>,
    pub sky_table_bytes: usize,
    /// How many gauges (ADR 0086), and the bytes of their names and bounds after the skies.
    pub gauges: usize,
    pub gauge_table_bytes: usize,
    /// How many recipes (ADR 0092), and the bytes of them and of the kinds of places, at the end.
    pub recipes: usize,
    pub recipe_table_bytes: usize,
    /// How many modes (ADR 0099), and the bytes of their names and rules, last of all.
    pub modes: usize,
    pub mode_table_bytes: usize,
    pub shapes: usize,
    pub footprints: usize,
    pub shape_sets: usize,
    /// The longest row name (ties: the first in byte order), against [`MAX_BLOCK_NAME_LEN`](game_voxel::registry::MAX_BLOCK_NAME_LEN).
    pub longest_key: String,
    /// Array layers of the block textures, the missing texture included, against
    /// [`MAX_TEXTURE_LAYERS`](crate::appearance::MAX_TEXTURE_LAYERS); `None` when no appearances were given.
    pub texture_layers: Option<usize>,
    /// Every block type, by name.
    pub blocks: Vec<TypeReport>,
    /// Every block tag (ADR 0040), by id; empty when the report was made from a registry
    /// alone. Since format 4.
    pub tags: Vec<TagReport>,
    /// Every way to have something ([`Making::of`]); none when the recipes or the loot were not read.
    pub making: Making,
}

/// One body of a [`ContentReport`] (ADR 0055).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyReport {
    pub name: String,
    /// Whether players enter the world in it.
    pub players: bool,
    /// What it says, `based_on` included, in its file's units; the rest is the engine's own.
    pub values: Vec<(String, String)>,
}

/// The rules of one sky of a [`ContentReport`] (ADR 0080).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkyReport {
    pub name: String,
    /// Whether worlds have it.
    pub world: bool,
    /// What it says, with what other packs add to it.
    pub values: Vec<(String, String)>,
}

/// One block tag of a [`ContentReport`] (ADR 0040).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagReport {
    pub id: String,
    /// The pack that declares it, then the file inside it (`mymod/tags/blocks/ground.ron`).
    pub declared_in: String,
    pub description: String,
    /// Its member block types, sorted; empty: a reader sees an empty set.
    pub members: Vec<String>,
}

/// One block type of a [`ContentReport`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeReport {
    pub name: String,
    /// The file defining it: the pack id, then the path inside the pack
    /// (`mymod/blocks/floor.ron`); `None` when not known (a registry alone).
    pub defined_in: Option<String>,
    /// The product of its properties' value counts.
    pub states: usize,
    /// Sorted by name, as the registry keeps them.
    pub properties: Vec<PropertyReport>,
    /// Rows naming one of its states (its states, plus a world's aliases of them).
    pub ids: usize,
    /// Its longest row name (ties: the first in byte order).
    pub longest_key: String,
    /// Its rows' and its definition's preimage bytes.
    pub preimage_bytes: usize,
    /// Whether it declares shapes (`shape`, `support`), or its states keep their flags'.
    pub declared_shapes: bool,
    /// Distinct shape sets among its states.
    pub shape_sets: usize,
    /// Most faces a cell of it draws in a chunk full of it ([`game_voxel::mesher::most_box_faces`]);
    /// `None` when every state is a full cube, whose faces the mesher merges or hides.
    pub box_faces: Option<usize>,
    /// BLAKE3 (12 hex digits) of every state's collision, selection, offered support and
    /// occlusion, in state order: any change to a state's geometry changes it.
    pub shapes_digest: String,
    /// What its states need to stand: `none`, or each distinct need as `face
    /// area` (`down full`, `up footprint`), comma-separated.
    pub support: String,
    /// The block types it may stand on (`requires_support`'s `on`), sorted; empty: any.
    pub support_on: Vec<String>,
    pub connects: Option<String>,
    /// The sky light its states let through at most (`sky_cap`: leaves); `None`: no cap.
    pub sky_cap: Option<u8>,
    /// Its branching's `solid_from`, the thinnest radius that collides (its
    /// radii are its `radius` values); `None`: not branching.
    pub branching: Option<u8>,
    /// Its fluid motion (ADR 0047), in the encoded order: half-life and sprint half-life in
    /// milliseconds, then swim, sprint, rise, sink and current speeds in thousandths of a
    /// block per second; `None`: not a fluid.
    #[serde(default)]
    pub fluid: Option<[u16; 7]>,
    /// Whether a fluid may share its cells (`holds_fluid`, ADR 0047).
    #[serde(default)]
    pub holds_fluid: bool,
    /// What it leaves in its place (`becomes`, ADR 0033), as printed; `None`: nothing.
    #[serde(default)]
    pub leaves: Option<String>,
    /// What mining it takes (ADR 0021), as printed; `None`: it breaks at once.
    #[serde(default)]
    pub mining: Option<String>,
    /// Where the other cells of its blocks lie from the first one, its default state's
    /// (`multi_cell`, ADR 0056), in the order of its `part`s; empty: one cell.
    #[serde(default)]
    pub cells: Vec<[i32; 3]>,
    /// How such a block is placed, as printed; empty: one cell.
    #[serde(default)]
    pub placed_by: String,
    /// Its components as its file writes them, comments and layout aside, by name (`timed`, or
    /// `light when lit=true` in a permutation); empty when the report was made from a registry
    /// alone. Since format 17.
    pub components: BTreeMap<String, String>,
    /// The most its `reservoir` keeps (ADR 0098), in thousandths of a source; `None`: it has none, or the
    /// report was made from a registry alone.
    pub reservoir: Option<u32>,
    /// The slots its `container` shows (ADR 0088); `None` likewise.
    pub slots: Option<u32>,
    /// Block names it replaces, sorted.
    pub aliases: Vec<String>,
    /// Former names of its properties, sorted.
    pub property_aliases: Vec<PropertyAliasReport>,
    /// Removed values mapped to current ones, sorted.
    pub value_aliases: Vec<ValueAliasReport>,
    /// Each of its states, in state index order (not a world's alias rows of them).
    pub state_details: Vec<StateReport>,
}

/// One pack of a [`ContentReport`], from its manifest.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackReport {
    pub id: String,
    pub version: String,
}

/// One state of a [`TypeReport`] ([`describe_state`](crate::describe::describe_state)).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateReport {
    pub id: u16,
    /// Its canonical key.
    pub key: String,
    /// Its flags' names, in bit order ([`flag_names`](crate::describe::flag_names)).
    pub flags: Vec<String>,
    /// BLAKE3 (12 hex digits) of what bodies meet of it, its corner and connected variants included.
    pub collision: String,
    /// The same of its other shapes: what is aimed at, offered to neighbours, hidden, and needed to stand.
    pub shapes: String,
    /// What each face offers (`none`, `full`, `footprint`), in `Face::ALL` order (west, east,
    /// down, up, north, south: [`FACE_NAMES`](crate::describe::FACE_NAMES)).
    pub support: Vec<String>,
    /// The light it emits (ADR 0042), red, green, blue levels; `[0, 0, 0]` for none.
    pub emits: [u8; 3],
    /// What it takes from the block light entering it (ADR 0042), red, green, blue levels.
    #[serde(default)]
    pub dampens: [u8; 3],
    /// How it moves a body on it (ADR 0051), `surface_values`' order; ordinary ground is
    /// `[600, 1000, 1000, 0]`.
    pub surface: [u16; 7],
    /// How a body in its cell climbs (ADR 0051): up, down, sideways and sneaking speeds in
    /// thousandths of a block per second, then whether pushing and jumping go up; `None`: it
    /// does not.
    pub climb: Option<([u16; 4], [bool; 2])>,
    /// What it does to a body's motion (ADR 0051), one text per part (`carries north at 2000`).
    pub motion: Vec<String>,
}

/// One property of a [`TypeReport`]: its values in canonical order and its default.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropertyReport {
    pub name: String,
    pub values: Vec<String>,
    pub default: String,
}

/// A property alias: keys that write `from` name the property `to`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropertyAliasReport {
    pub from: String,
    pub to: String,
}

/// A value alias: `property`'s removed value `from` resolves to `to`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueAliasReport {
    pub property: String,
    pub from: String,
    pub to: String,
}

/// Why a report could not be read or written.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ReportError {
    #[error("report: {0}")]
    Parse(ParseError),
    #[error(
        "report format {found}, this build reads format {REPORT_FORMAT}: write a new one with \
         --out (a report is compared only with one of its own format)"
    )]
    Format { found: u32 },
    #[error("report: cannot write RON: {0}")]
    Write(String),
}

/// What one block type adds up while the rows are walked.
#[derive(Default)]
struct TypeTally {
    ids: usize,
    longest_key: String,
    row_bytes: usize,
    /// State index → its canonical id.
    states: BTreeMap<u16, BlockId>,
}

impl ContentReport {
    /// The report of `registry` and, when given, of the texture layers its appearances use.
    pub fn new(registry: &BlockRegistry, appearances: Option<&ResolvedAppearances>) -> Self {
        let defs = registry.type_defs();
        let typed = !defs.is_empty();
        let mut tallies: Vec<TypeTally> = defs.iter().map(|_| TypeTally::default()).collect();
        let (mut untyped_rows, mut untyped_bytes) = (0, 0);
        let mut longest_key = String::new();
        for (id, name, _, _) in registry.iter() {
            // Name, flags byte, three colour bytes (`content_hash::encode`).
            let name_bytes = string_len(name) + 4;
            keep_longest(&mut longest_key, name);
            let state = registry.block_type(id).zip(registry.state_index(id));
            let tally = state.and_then(|(block, _)| tallies.get_mut(usize::from(block.0)));
            match (state, tally) {
                (Some((block, index)), Some(tally)) => {
                    // Its row state: a tag byte, the type and the state index.
                    tally.row_bytes += name_bytes
                        + 1
                        + varint_len(usize::from(block.0))
                        + varint_len(usize::from(index));
                    tally.ids += 1;
                    keep_longest(&mut tally.longest_key, name);
                    if registry.canonical(id) == id {
                        tally.states.insert(index, id);
                    }
                }
                _ => {
                    untyped_rows += 1;
                    // A typed registry writes a `None` row state (one byte); an untyped one none.
                    untyped_bytes += name_bytes + usize::from(typed);
                }
            }
        }
        let mut blocks: Vec<TypeReport> = (0..=u16::MAX)
            .map(BlockType)
            .zip(defs.iter().zip(tallies))
            .map(|(block, (def, tally))| type_report(registry, block, def, tally))
            .collect();
        blocks.sort_by(|a, b| a.name.cmp(&b.name));
        let tables = registry.shape_tables();
        let rows_listed = if typed { registry.len() } else { 0 };
        let shared_bytes =
            1 + varint_len(registry.len()) + varint_len(defs.len()) + varint_len(rows_listed);
        let shape_table_bytes = shape_table_len(tables);
        let tag_table_bytes = tag_table_len(registry);
        // No item type, a hand that strikes nobody, no projectile and no improvement (`add_items`).
        let item_table_bytes = 3 * varint_len(0) + 1;
        // No body either, nor one players have.
        let body_table_bytes = varint_len(0) + 1;
        // No screen: the list's length alone (`add_screens`).
        let screen_table_bytes = varint_len(0);
        // No sky either, nor one worlds have (`add_skies`).
        let sky_table_bytes = varint_len(0) + 1;
        // No gauge: the list's length alone (`add_gauges`).
        let gauge_table_bytes = varint_len(0);
        // No recipe, kind of place, block that is worked nor fluid that is poured: the four lists' lengths alone ([`Self::add_recipes`]).
        let recipe_table_bytes = 4 * varint_len(0);
        // No mode either, nor one that worlds propose (`add_modes`).
        let mode_table_bytes = varint_len(0) + 1;
        let preimage_bytes = shared_bytes
            + untyped_bytes
            + shape_table_bytes
            + tag_table_bytes
            + item_table_bytes
            + body_table_bytes
            + screen_table_bytes
            + sky_table_bytes
            + gauge_table_bytes
            + recipe_table_bytes
            + mode_table_bytes
            + blocks.iter().map(|b| b.preimage_bytes).sum::<usize>();
        Self {
            format: REPORT_FORMAT,
            packs: Vec::new(),
            ids: registry.len(),
            types: defs.len(),
            preimage_bytes,
            shared_bytes,
            untyped_rows,
            untyped_bytes,
            shape_table_bytes,
            tag_table_bytes,
            items: 0,
            item_table_bytes,
            bodies: Vec::new(),
            body_table_bytes,
            screens: 0,
            screen_table_bytes,
            skies: Vec::new(),
            sky_table_bytes,
            gauges: 0,
            gauge_table_bytes,
            recipes: 0,
            recipe_table_bytes,
            modes: 0,
            mode_table_bytes,
            item_table_digest: String::new(),
            shapes: tables.shapes().len(),
            footprints: tables.footprints().len(),
            shape_sets: tables.sets().len(),
            longest_key,
            // Layer 0 is the missing texture, then the textures, then the overlaid layers.
            texture_layers: appearances
                .map(|a| 1 + a.textures.len() + a.overlaid.len() + a.replays.len()),
            blocks,
            tags: Vec::new(),
            making: Making::default(),
        }
    }

    /// Counts the item types the preimage ends with.
    fn add_items(&mut self, items: &ItemRegistry) {
        let mut encoded = Vec::new();
        encode_items(items, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.item_table_bytes + encoded.len();
        self.item_table_bytes = encoded.len();
        self.items = items.len();
        self.item_table_digest = table_digest(&encoded);
    }

    /// Counts the bodies that follow them.
    fn add_bodies(&mut self, bodies: &PackBodies) {
        let mut encoded = Vec::new();
        encode_bodies(bodies, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.body_table_bytes + encoded.len();
        self.body_table_bytes = encoded.len();
        self.bodies = (0_u16..)
            .zip(bodies.iter())
            .map(|(index, (name, body))| BodyReport {
                name: name.to_owned(),
                players: bodies.players() == Some(index),
                values: body.said(),
            })
            .collect();
    }

    /// Counts the screen definitions that follow them.
    fn add_screens(&mut self, screens: &ScreenDefs) {
        let mut encoded = Vec::new();
        encode_screens(screens, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.screen_table_bytes + encoded.len();
        self.screen_table_bytes = encoded.len();
        self.screens = screens.len();
    }

    /// Counts the skies that follow them.
    fn add_skies(&mut self, skies: &PackSkies) {
        let mut encoded = Vec::new();
        encode_skies(skies, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.sky_table_bytes + encoded.len();
        self.sky_table_bytes = encoded.len();
        self.skies = (0_u16..)
            .zip(skies.iter())
            .map(|(index, (name, rules))| SkyReport {
                name: name.to_owned(),
                world: skies.world_index() == Some(index),
                values: rules.said(),
            })
            .collect();
    }

    /// Counts the recipes that follow the gauges, read apart from the packs' other files (they name tags).
    pub fn add_recipes(&mut self, recipes: &RecipeTable) {
        let mut encoded = Vec::new();
        encode_recipes(recipes, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.recipe_table_bytes + encoded.len();
        self.recipe_table_bytes = encoded.len();
        self.recipes = recipes.recipes().len();
    }

    /// Counts the gauges that follow them.
    fn add_gauges(&mut self, gauges: &GaugeTable) {
        let mut encoded = Vec::new();
        encode_gauges(gauges, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.gauge_table_bytes + encoded.len();
        self.gauge_table_bytes = encoded.len();
        self.gauges = gauges.iter().len();
    }

    /// Counts the modes, last of all.
    fn add_modes(&mut self, modes: &ModeTable) {
        let mut encoded = Vec::new();
        encode_modes(modes, &mut encoded);
        self.preimage_bytes = self.preimage_bytes - self.mode_table_bytes + encoded.len();
        self.mode_table_bytes = encoded.len();
        self.modes = modes.iter().len();
    }

    /// The report of a set of packs loaded together ([`new`](Self::new)) with its provenance:
    /// the packs and their versions in load order, each type's file.
    pub fn of_packs(packs: &LoadedPacks, appearances: Option<&ResolvedAppearances>) -> Self {
        let mut report = Self::new(&packs.registry, appearances);
        report.add_items(&packs.items);
        report.add_bodies(&packs.bodies);
        report.add_screens(&packs.screens);
        report.add_skies(&packs.skies);
        report.add_gauges(&packs.gauges.table());
        report.add_modes(&packs.modes);
        report.packs = packs
            .manifests
            .iter()
            .map(|manifest| PackReport {
                id: manifest.id.clone(),
                version: manifest.version.to_string(),
            })
            .collect();
        for block in &mut report.blocks {
            block.defined_in = packs.sources.get(&block.name).cloned();
            block.components = packs
                .components
                .get(&block.name)
                .cloned()
                .unwrap_or_default();
            block.reservoir = (packs.rules.reservoirs.get(&block.name)).map(|rule| rule.holds);
            block.slots = (packs.rules.containers.get(&block.name))
                .and_then(|screen| packs.screens.get(packs.screens.number_of(screen)?))
                .map(|(_, screen)| u32::from(screen.slots_of(SlotHolder::Block)));
        }
        report.tags = packs
            .tags
            .iter()
            .map(|(id, tag)| TagReport {
                id: id.clone(),
                declared_in: tag.declared_in.clone(),
                description: tag.description.clone(),
                members: tag.members.iter().cloned().collect(),
            })
            .collect();
        report
    }

    /// The report of a loaded pack ([`new`](Self::new)) with its provenance: the pack and
    /// its version, each type's file.
    pub fn of_pack(pack: &LoadedPack, appearances: Option<&ResolvedAppearances>) -> Self {
        let mut report = Self::new(&pack.registry, appearances);
        report.packs = vec![PackReport {
            id: pack.manifest.id.clone(),
            version: pack.manifest.version.to_string(),
        }];
        for block in &mut report.blocks {
            block.defined_in = pack.sources.get(&block.name).cloned();
        }
        report
    }

    /// The RON form, for a later [`compare_reports`] (`--out` of the `content_report` example).
    pub fn to_ron(&self) -> Result<String, ReportError> {
        // Explicit `\n`: `ron` writes `\r\n` on Windows by default, and the file is compared
        // and diffed across machines.
        let config = ron::ser::PrettyConfig::new().new_line("\n");
        ron::ser::to_string_pretty(self, config).map_err(|e| ReportError::Write(e.to_string()))
    }

    /// A report read back from [`to_ron`](Self::to_ron)'s text; another format is refused,
    /// read before the rest so an older report's missing fields are never the error shown.
    pub fn from_ron(src: &str) -> Result<Self, ReportError> {
        /// The format alone, every other field ignored.
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let found = crate::parse_ron::<Format>(src)
            .map_err(ReportError::Parse)?
            .format;
        if found != REPORT_FORMAT {
            return Err(ReportError::Format { found });
        }
        crate::parse_ron(src).map_err(ReportError::Parse)
    }
}
