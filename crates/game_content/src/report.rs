//! The content report (owner's audit V3, D05 and D11): what a loaded pack costs against the
//! format's caps, per block type, in a canonical text that diffs well, and what changed since
//! an earlier report (`compare.rs`). Pure: the `content_report` example reads the pack folder
//! (`cargo xtask content-report`).
//!
//! The id counter alone does not say whether a registry fits: the snapshot's preimage
//! ([`encode_preimage`](crate::encode_preimage)) is capped at
//! [`MAX_SNAPSHOT_LEN`] bytes and grows with the length of every state key, so a long prefix
//! can reach that cap long before the 65,536 ids. The report counts both, and attributes
//! **every** preimage byte: each block type's rows (name, flags, colour, its row state) and
//! definition, the bytes shared by all (version byte, list lengths), the rows of no type
//! (a world's placeholders) and the shape tables. They add up to `encode_preimage(..).len()`
//! exactly (test `every_preimage_byte_is_attributed`): a layout change that forgets this
//! module fails there.
//!
//! Format 2 (owner's audit V3, O01-b) adds the provenance the registry does not keep (the
//! pack and its version, each type's file: [`ContentReport::of_pack`]) and one line per state
//! (canonical key, id, flags, the support each face offers: [`describe_state`]).

mod compare;
#[cfg(test)]
mod tests;

pub use compare::{Change, compare_reports, render_changes};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, BlockType, BlockTypeDef, CHUNK_VOLUME, FaceSupport,
    MAX_BLOCK_NAME_LEN, MAX_SNAPSHOT_LEN, Shape, ShapeTables,
};
use serde::{Deserialize, Serialize};

use crate::describe::state_summary;
use crate::{
    LoadedPack, LoadedPacks, MAX_TEXTURE_LAYERS, ParseError, ResolvedAppearances, describe_state,
};

/// Version of the report's RON form: a file of another version is refused, never misread
/// (2: packs, each type's file and per-state lines, O01-b; 3: what states need to stand as
/// `face area` and the blocks a type stands on, step B3-5a; 4: block tags, ADR 0040; 5: each
/// state's light, ADR 0042; 6: each type's sky cap, ADR 0042's amendment of 2026-12-20; 7: each
/// type's branching, forests stage B2; 8: each fluid type's motion, ADR 0047; 9: whether each
/// type holds fluid, ADR 0047's pair rule; 10: each state's movement surface, ADR 0051;
/// 12: how each state is climbed and moves bodies, ADR 0051; 13: a surface's sneaking bounce,
/// cap and sprint; 14: the most faces a cell of each type draws box by box; 15: what each type leaves
/// in its place, ADR 0033; 16: where the cells of each type's blocks lie, ADR 0056).
pub const REPORT_FORMAT: u32 = 16;

/// Bytes one drawn face takes in the graphics card's memory: four vertices of twelve bytes and six
/// indices of four (`game_client`'s terrain mesh, checked against this figure when it compiles).
pub const MESH_FACE_BYTES: usize = 72;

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
    /// `encode_preimage(..).len()`, against [`MAX_SNAPSHOT_LEN`].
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
    pub shapes: usize,
    pub footprints: usize,
    pub shape_sets: usize,
    /// The longest row name (ties: the first in byte order), against [`MAX_BLOCK_NAME_LEN`].
    pub longest_key: String,
    /// Array layers of the block textures, the missing texture included, against
    /// [`MAX_TEXTURE_LAYERS`]; `None` when no appearances were given.
    pub texture_layers: Option<usize>,
    /// Every block type, by name.
    pub blocks: Vec<TypeReport>,
    /// Every block tag (ADR 0040), by id; empty when the report was made from a registry
    /// alone. Since format 4.
    pub tags: Vec<TagReport>,
}

/// One block tag of a [`ContentReport`] (ADR 0040).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagReport {
    pub id: String,
    /// The pack that declares it, then the file inside it (`mymod/block_tags/ground.ron`).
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
    /// Most faces a cell of it draws in a chunk full of it ([`game_voxel::most_box_faces`]);
    /// `None` when every state is a full cube, whose faces the mesher merges or hides.
    pub box_faces: Option<usize>,
    /// BLAKE3 (12 hex digits) of every state's collision, selection, offered support and
    /// occlusion, in state order: any change to a state's geometry changes it.
    pub shapes_digest: String,
    /// What its states need to stand (step B3-5a): `none`, or each distinct need as `face
    /// area` (`down full`, `up footprint`), comma-separated.
    pub support: String,
    /// The block types it may stand on (`requires_support`'s `on`), sorted; empty: any.
    pub support_on: Vec<String>,
    pub connects: Option<String>,
    /// The sky light its states let through at most (`sky_cap`: leaves); `None`: no cap.
    pub sky_cap: Option<u8>,
    /// Its branching's `solid_from`, the thinnest radius that collides (forests stage B2; its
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
    /// Where the other cells of its blocks lie from the first one, its default state's
    /// (`multi_cell`, ADR 0056), in the order of its `part`s; empty: one cell.
    #[serde(default)]
    pub cells: Vec<[i32; 3]>,
    /// How such a block is placed, as printed; empty: one cell.
    #[serde(default)]
    pub placed_by: String,
    /// Block names it replaces, sorted.
    pub aliases: Vec<String>,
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

/// One state of a [`TypeReport`] ([`describe_state`]).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateReport {
    pub id: u16,
    /// Its canonical key.
    pub key: String,
    /// Its flags' names, in bit order ([`flag_names`](crate::flag_names)).
    pub flags: Vec<String>,
    /// What each face offers (`none`, `full`, `footprint`), in `Face::ALL` order (west, east,
    /// down, up, north, south: [`FACE_NAMES`](crate::FACE_NAMES)).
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
        let preimage_bytes = shared_bytes
            + untyped_bytes
            + shape_table_bytes
            + tag_table_bytes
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
            shapes: tables.shapes().len(),
            footprints: tables.footprints().len(),
            shape_sets: tables.sets().len(),
            longest_key,
            // Layer 0 is the missing texture, then the textures, then the overlaid layers.
            texture_layers: appearances
                .map(|a| 1 + a.textures.len() + a.overlaid.len() + a.replays.len()),
            blocks,
            tags: Vec::new(),
        }
    }

    /// The report of a set of packs loaded together ([`new`](Self::new)) with its provenance:
    /// the packs and their versions in load order, each type's file.
    pub fn of_packs(packs: &LoadedPacks, appearances: Option<&ResolvedAppearances>) -> Self {
        let mut report = Self::new(&packs.registry, appearances);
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

    /// The canonical text: the packs, totals against their caps, then each block type by
    /// name. Same registry, same text, on every machine (`\n` line ends).
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        // `write!` into a `String` cannot fail: its `Result` is dropped with `let _`.
        let _ = writeln!(out, "content report, format {}", self.format);
        if self.packs.is_empty() {
            out.push_str("packs: not recorded\n");
        } else {
            let packs: Vec<String> = self
                .packs
                .iter()
                .map(|pack| format!("{} {}", pack.id, pack.version))
                .collect();
            // In load order (ADR 0011): a later pack's definitions come after.
            let _ = writeln!(out, "packs: {}", packs.join(", "));
        }
        let _ = writeln!(out, "ids: {} / {MAX_IDS}", self.ids);
        let _ = writeln!(out, "block types: {}", self.types);
        let _ = writeln!(
            out,
            "preimage: {} / {MAX_SNAPSHOT_LEN} bytes (shared {}, shape tables {}, tag table {})",
            self.preimage_bytes, self.shared_bytes, self.shape_table_bytes, self.tag_table_bytes
        );
        if self.untyped_rows > 0 {
            let _ = writeln!(
                out,
                "untyped rows: {} ({} bytes)",
                self.untyped_rows, self.untyped_bytes
            );
        }
        let _ = writeln!(
            out,
            "longest key: {} / {MAX_BLOCK_NAME_LEN} bytes, {}",
            self.longest_key.len(),
            self.longest_key
        );
        let _ = writeln!(
            out,
            "shape tables: {} shapes, {} footprints, {} sets",
            self.shapes, self.footprints, self.shape_sets
        );
        // Ties: the first by name, as the types are sorted.
        let heaviest = self
            .blocks
            .iter()
            .rev()
            .filter_map(|block| Some((block.box_faces?, &block.name)))
            .max_by_key(|(faces, _)| *faces);
        if let Some((faces, name)) = heaviest {
            let _ = writeln!(out, "heaviest mesh: {name}, {}", describe_mesh(faces));
        }
        match self.texture_layers {
            Some(layers) => {
                let _ = writeln!(out, "texture layers: {layers} / {MAX_TEXTURE_LAYERS}");
            }
            None => out.push_str("texture layers: not checked\n"),
        }
        for block in &self.blocks {
            block.write_text(&mut out);
        }
        for tag in &self.tags {
            let _ = writeln!(out, "\ntag {}\n  declared in {}", tag.id, tag.declared_in);
            if !tag.description.is_empty() {
                let _ = writeln!(out, "  {}", tag.description);
            }
            if tag.members.is_empty() {
                out.push_str("  members: none (no block joins it: a reader sees an empty set)\n");
            } else {
                let _ = writeln!(out, "  members: {}", tag.members.join(", "));
            }
        }
        out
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

impl TypeReport {
    fn write_text(&self, out: &mut String) {
        let _ = writeln!(out, "\nblock {}", self.name);
        if let Some(file) = &self.defined_in {
            let _ = writeln!(out, "  defined in {file}");
        }
        let product: Vec<String> = self
            .properties
            .iter()
            .map(|p| format!("{} {}", p.name, p.values.len()))
            .collect();
        if product.is_empty() {
            let _ = writeln!(out, "  states: {}", self.states);
        } else {
            let _ = writeln!(out, "  states: {} = {}", self.states, product.join(" x "));
        }
        for property in &self.properties {
            let _ = writeln!(
                out,
                "  property {}: {} (default {})",
                property.name,
                property.values.join(" "),
                property.default
            );
        }
        let _ = writeln!(out, "  ids: {}", self.ids);
        let _ = writeln!(
            out,
            "  longest key: {} bytes, {}",
            self.longest_key.len(),
            self.longest_key
        );
        let _ = writeln!(out, "  preimage: {} bytes", self.preimage_bytes);
        let origin = if self.declared_shapes {
            "declared"
        } else {
            "from flags"
        };
        let _ = writeln!(
            out,
            "  shape sets: {}, {origin}, digest {}",
            self.shape_sets, self.shapes_digest
        );
        if let Some(faces) = self.box_faces {
            let _ = writeln!(out, "  mesh: {}", describe_mesh(faces));
        }
        let _ = writeln!(out, "  support: {}", self.support);
        if !self.support_on.is_empty() {
            let _ = writeln!(out, "  on: {}", self.support_on.join(", "));
        }
        if let Some(group) = &self.connects {
            let _ = writeln!(out, "  connects: {group}");
        }
        if let Some(cap) = self.sky_cap {
            let _ = writeln!(out, "  sky cap: {cap}");
        }
        if let Some(solid_from) = self.branching {
            let _ = writeln!(out, "  branching: collides from radius {solid_from}");
        }
        if let Some(fluid) = &self.fluid {
            let _ = writeln!(out, "  fluid: {}", describe_fluid(fluid));
        }
        if self.holds_fluid {
            let _ = writeln!(out, "  holds fluid");
        }
        if let Some(leaves) = &self.leaves {
            let _ = writeln!(out, "  leaves: {leaves}");
        }
        if !self.cells.is_empty() {
            let _ = writeln!(
                out,
                "  other cells: {}; placed by {}",
                describe_cells(&self.cells),
                self.placed_by
            );
        }
        for alias in &self.aliases {
            let _ = writeln!(out, "  alias: {alias}");
        }
        for alias in &self.value_aliases {
            let _ = writeln!(
                out,
                "  value alias: {} {} -> {}",
                alias.property, alias.from, alias.to
            );
        }
        for state in &self.state_details {
            let _ = writeln!(
                out,
                "  state {} {}: {}",
                state.id,
                state.key,
                state_summary(
                    &state.flags,
                    &state.support,
                    [state.emits, state.dampens],
                    state.surface,
                    state.climb,
                    &state.motion
                )
            );
        }
    }
}

/// The report of one block type, from its definition and what its rows added up.
fn type_report(
    registry: &BlockRegistry,
    block: BlockType,
    def: &BlockTypeDef,
    tally: TypeTally,
) -> TypeReport {
    let declared = registry.type_shape_sets(block);
    let properties = def
        .properties
        .iter()
        .enumerate()
        .map(|(slot, property)| PropertyReport {
            name: property.name.clone(),
            values: property.values.clone(),
            default: def
                .default
                .get(slot)
                .and_then(|value| property.values.get(usize::from(*value)))
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    let mut digest_input = Vec::new();
    let mut sets = BTreeSet::new();
    for &id in tally.states.values() {
        sets.extend(registry.shape_set_index(id));
        if let Some(shapes) = registry.state_shapes(id) {
            write_shape(&shapes.collision, &mut digest_input);
            write_shape(&shapes.selection, &mut digest_input);
            for support in shapes.support {
                write_support(support, &mut digest_input);
            }
            digest_input.push(shapes.occludes);
            if let Some(need) = shapes.needs {
                digest_input.push(need.face as u8 + 1);
                write_support(need.area, &mut digest_input);
            }
        }
    }
    // Step B3-6a: its corner variants, after every state's shapes; its connected variants
    // and full-faces flag after them (ADR 0034 amendment of 2026-12-19).
    for state in &def.corners {
        for corner in state {
            write_shape(&corner.collision, &mut digest_input);
            write_shape(&corner.selection, &mut digest_input);
        }
    }
    for state in &def.connections {
        for variant in state {
            write_shape(&variant.collision, &mut digest_input);
            write_shape(&variant.selection, &mut digest_input);
        }
    }
    if !def.connections.is_empty() {
        digest_input
            .push(u8::from(def.connects_full_faces) | u8::from(def.connects_vertically) << 1);
    }
    if let Some(index) = def.swing {
        digest_input.extend_from_slice(&[1, index]);
    }
    if def.interact.is_some() {
        crate::content_hash::write_interact(def.interact.as_ref(), &mut digest_input);
    }
    for group in &def.joins {
        digest_input.extend_from_slice(group.as_bytes());
        digest_input.push(0);
    }
    // What its states need to stand (step B3-5a), each distinct need once.
    let needs: BTreeSet<String> = tally
        .states
        .values()
        .filter_map(|&id| registry.required_support(id))
        .map(|need| {
            let area = match need.area {
                FaceSupport::None => "nothing",
                FaceSupport::Full => "full",
                FaceSupport::Footprint(_) => "footprint",
            };
            format!("{} {area}", crate::describe::FACE_NAMES[need.face as usize])
        })
        .collect();
    let digest: String = blake3::hash(&digest_input)
        .as_bytes()
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut aliases = def.aliases.clone();
    aliases.sort();
    let mut value_aliases: Vec<ValueAliasReport> = def
        .value_aliases
        .iter()
        .map(|alias| ValueAliasReport {
            property: alias.property.clone(),
            from: alias.from.clone(),
            to: alias.to.clone(),
        })
        .collect();
    value_aliases.sort();
    let box_faces = tally
        .states
        .values()
        .filter_map(|&id| game_voxel::most_box_faces(registry, id))
        .max();
    let state_details = tally
        .states
        .values()
        .filter_map(|&id| describe_state(registry, id))
        .map(|state| StateReport {
            id: state.id.0,
            flags: state.flag_names().into_iter().map(str::to_owned).collect(),
            support: state
                .support_names()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            emits: state.emission.channels(),
            dampens: state.dampens.channels(),
            surface: crate::describe::surface_values(state.surface),
            climb: state.climb.map(crate::describe::climb_values),
            motion: crate::describe::motion_words(&state.motion),
            key: state.key,
        })
        .collect();
    TypeReport {
        name: def.name.clone(),
        defined_in: None,
        states: def
            .properties
            .iter()
            .fold(1_usize, |states, p| states.saturating_mul(p.values.len())),
        properties,
        ids: tally.ids,
        longest_key: tally.longest_key,
        preimage_bytes: tally.row_bytes
            + type_def_len(
                def,
                declared,
                registry.type_corner_shapes(block),
                registry.type_connection_shapes(block),
            ),
        declared_shapes: !declared.is_empty(),
        shape_sets: sets.len(),
        box_faces,
        shapes_digest: digest,
        support: if needs.is_empty() {
            "none".to_owned()
        } else {
            needs.into_iter().collect::<Vec<_>>().join(", ")
        },
        support_on: def.support_on.clone(),
        connects: def.connects.clone(),
        sky_cap: def.sky_cap,
        branching: def.branching.as_ref().map(|branching| branching.solid_from),
        fluid: def.fluid.as_ref().map(crate::content_hash::fluid_values),
        holds_fluid: def.holds_fluid,
        leaves: def.remains.as_ref().map(describe_remains),
        cells: registry
            .default_state(block)
            .into_iter()
            .flat_map(|first| registry.other_parts(first, BlockPos::new(0, 0, 0)))
            .map(|(at, _)| [at.x, at.y, at.z])
            .collect(),
        placed_by: def
            .multi_cell
            .as_ref()
            .map(describe_placing)
            .unwrap_or_default(),
        aliases,
        value_aliases,
        state_details,
    }
}

/// What `faces` a cell cost a chunk full of them, in words.
fn describe_mesh(faces: usize) -> String {
    let bytes = CHUNK_VOLUME * faces * MESH_FACE_BYTES;
    format!(
        "{faces} faces a cell at most, {} MB for a chunk full of it",
        bytes.div_ceil(1_000_000)
    )
}

/// Keeps in `best` the longer of the two names, the first in byte order on a tie.
fn keep_longest(best: &mut String, name: &str) {
    if name.len() > best.len() || (name.len() == best.len() && name < best.as_str()) {
        name.clone_into(best);
    }
}

/// A shape for the digest: its box count, then each box's corners.
fn write_shape(shape: &Shape, out: &mut Vec<u8>) {
    // At most `MAX_BOXES_PER_SHAPE` (8) boxes: one byte, the same on every platform.
    out.push(u8::try_from(shape.boxes().len()).unwrap_or(u8::MAX));
    for one in shape.boxes() {
        out.extend_from_slice(&one.min);
        out.extend_from_slice(&one.max);
    }
}

/// A face's offered support for the digest: a tag, then a footprint's rows.
fn write_support(support: FaceSupport, out: &mut Vec<u8>) {
    match support {
        FaceSupport::None => out.push(0),
        FaceSupport::Full => out.push(1),
        FaceSupport::Footprint(footprint) => {
            out.push(2);
            for row in footprint.0 {
                out.extend_from_slice(&row.to_le_bytes());
            }
        }
    }
}

/// The preimage bytes of one type's definition (`content_hash::encode`, in its order).
fn type_def_len(
    def: &BlockTypeDef,
    declared_sets: &[u16],
    corners: &[[[u16; 2]; 4]],
    connections: &[[[u16; 2]; game_voxel::CONNECTION_VARIANTS]],
) -> usize {
    let properties: usize = def
        .properties
        .iter()
        .map(|p| {
            string_len(&p.name)
                + varint_len(p.values.len())
                + p.values.iter().map(|v| string_len(v)).sum::<usize>()
        })
        .sum();
    let default: usize = def
        .default
        .iter()
        .map(|v| varint_len(usize::from(*v)))
        .sum();
    // The connection group as an option (tag byte, then the string); what a state needs to
    // stand is in its shape set since step B3-5a.
    let connects = 1 + def.connects.as_deref().map_or(0, string_len);
    // The blocks it stands on (step B3-5a): a count, then each name.
    let support_on = varint_len(def.support_on.len())
        + def.support_on.iter().map(|n| string_len(n)).sum::<usize>();
    let sets: usize = declared_sets
        .iter()
        .map(|s| varint_len(usize::from(*s)))
        .sum();
    string_len(&def.name)
        + varint_len(def.properties.len())
        + properties
        + varint_len(def.default.len())
        + default
        + connects
        + support_on
        + varint_len(declared_sets.len())
        + sets
        // Step B3-6a: the corner variants, a count then eight shape indexes per state.
        + varint_len(corners.len())
        + corners
            .iter()
            .flatten()
            .flatten()
            .map(|index| varint_len(usize::from(*index)))
            .sum::<usize>()
        // The connected variants, a count then 32 shape indexes per state, then the
        // full-faces byte (ADR 0034 amendment of 2026-12-19).
        + varint_len(connections.len())
        + connections
            .iter()
            .flatten()
            .flatten()
            .map(|index| varint_len(usize::from(*index)))
            .sum::<usize>()
        + 1
        // The swung property (ADR 0041): an option of one byte.
        + if def.swing.is_some() { 2 } else { 1 }
        // The groups its sides join (ADR 0041).
        + varint_len(def.joins.len())
        + def.joins.iter().map(|group| string_len(group)).sum::<usize>()
        // Each state's light (ADR 0042): three bytes a state, or none.
        + varint_len(def.light.len())
        + 3 * def.light.len()
        // Its sky cap (ADR 0042 amendment of 2026-12-20): an option of one byte.
        + if def.sky_cap.is_some() { 2 } else { 1 }
        // Its branching (forests stage B2): an option of `solid_from` and a radius per state.
        + def
            .branching
            .as_ref()
            .map_or(1, |branching| 2 + varint_len(branching.radii.len()) + branching.radii.len())
        // Its fluid motion (ADR 0047): an option of seven `u16` varints.
        + def.fluid.as_ref().map_or(1, |motion| {
            1 + crate::content_hash::fluid_values(motion)
                .iter()
                .map(|value| varint_len(usize::from(*value)))
                .sum::<usize>()
        })
        // Whether it holds fluid (ADR 0047): one byte.
        + 1
        // Each state's movement surface (ADR 0051): four `u16` varints and three bytes a state,
        // or none.
        + varint_len(def.surface.len())
        + def
            .surface
            .iter()
            .map(|surface| {
                varint_len(usize::from(surface.slip))
                    + varint_len(usize::from(surface.speed))
                    + varint_len(usize::from(surface.jump))
                    + varint_len(usize::from(surface.bounce_max))
                    + 3
            })
            .sum::<usize>()
        // How each state is climbed (ADR 0051): an option of four `u16` varints and two bytes a
        // state, or none.
        + varint_len(def.climb.len())
        + def
            .climb
            .iter()
            .map(|climb| {
                climb.map_or(1, |c| {
                    3 + [c.up, c.down, c.sideways, c.sneak_down]
                        .iter()
                        .map(|speed| varint_len(usize::from(*speed)))
                        .sum::<usize>()
                })
            })
            .sum::<usize>()
        // What each state does to a body's motion (ADR 0051), or none.
        + varint_len(def.motion.len())
        + {
            let mut bytes = Vec::new();
            for motion in &def.motion {
                crate::content_hash::write_motion(motion, &mut bytes);
            }
            // What a press does (ADR 0041).
            crate::content_hash::write_interact(def.interact.as_ref(), &mut bytes);
            // What it leaves in its place (ADR 0033).
            crate::content_hash::write_remains(def.remains.as_ref(), &mut bytes);
            // Where the cells of its blocks lie (ADR 0056).
            crate::content_hash::write_multi_cell(def.multi_cell.as_ref(), &mut bytes);
            bytes.len()
        }
        // What each state takes from block light (ADR 0042): three bytes a state, or none.
        + varint_len(def.dampens.len())
        + 3 * def.dampens.len()
}

/// What a type leaves in its place as the report prints it (ADR 0033): by what takes it.
fn describe_remains(remains: &game_voxel::Remains) -> String {
    let mut text = ["broken", "washed away", "unsupported"]
        .into_iter()
        .zip(&remains.left)
        .filter_map(|(loss, left)| Some(format!("{loss} {}", left.as_ref()?)))
        .collect::<Vec<_>>()
        .join(", ");
    if !remains.keeps {
        text.push_str(" (its default state)");
    }
    text
}

/// Cells as the report prints them (ADR 0056).
pub(crate) fn describe_cells(cells: &[[i32; 3]]) -> String {
    if cells.is_empty() {
        return "none".to_owned();
    }
    let cells: Vec<String> = cells
        .iter()
        .map(|[x, y, z]| format!("({x}, {y}, {z})"))
        .collect();
    cells.join(", ")
}

/// How a block of several cells is placed (ADR 0056): the parts that may take the cell aimed at,
/// in the order they are tried, and what the others take the place of.
fn describe_placing(multi_cell: &game_voxel::MultiCell) -> String {
    let anchors: Vec<String> = multi_cell.anchors.iter().map(u8::to_string).collect();
    let over = if multi_cell.replaces {
        "air and replaceable blocks"
    } else {
        "air alone"
    };
    format!("part {}, the others over {over}", anchors.join(" then "))
}

/// A fluid motion as the report prints it (ADR 0047).
pub(crate) fn describe_fluid(fluid: &[u16; 7]) -> String {
    let [
        half_life,
        sprint_half_life,
        swim,
        sprint,
        rise,
        sink,
        current,
    ] = *fluid;
    let speed = |thousandths: u16| format!("{}.{:03}", thousandths / 1000, thousandths % 1000);
    format!(
        "half-life {half_life} ms (sprinting {sprint_half_life} ms), blocks per second: swim {}, \
         sprint {}, rise {}, sink {}, current {}",
        speed(swim),
        speed(sprint),
        speed(rise),
        speed(sink),
        speed(current)
    )
}

/// The preimage bytes of the shape tables (`content_hash::encode_shape_tables`).
/// The bytes of the block tag table (`content_hash::encode`'s last part, ADR 0040).
fn tag_table_len(registry: &BlockRegistry) -> usize {
    let tags = registry.tag_defs();
    varint_len(tags.len())
        + tags
            .iter()
            .map(|tag| {
                string_len(&tag.name)
                    + varint_len(tag.members.len())
                    + tag
                        .members
                        .iter()
                        .map(|member| {
                            varint_len(usize::from(registry.type_of(member).map_or(0, |b| b.0)))
                        })
                        .sum::<usize>()
            })
            .sum::<usize>()
}

fn shape_table_len(tables: &ShapeTables) -> usize {
    let shapes: usize = tables
        .shapes()
        .iter()
        .map(|shape| varint_len(shape.boxes().len()) + 6 * shape.boxes().len())
        .sum();
    let footprints: usize = tables
        .footprints()
        .iter()
        .map(|footprint| {
            footprint
                .0
                .iter()
                .map(|r| varint_len(usize::from(*r)))
                .sum::<usize>()
        })
        .sum();
    let sets: usize = tables
        .sets()
        .iter()
        .map(|set| {
            varint_len(usize::from(set.collision))
                + varint_len(usize::from(set.selection))
                + set
                    .support
                    .iter()
                    .map(|s| varint_len(usize::from(*s)))
                    .sum::<usize>()
                // The occlusion byte, the needed face byte, the needed area (step B3-5a).
                + 2
                + varint_len(usize::from(set.needs_area))
        })
        .sum();
    varint_len(tables.shapes().len())
        + shapes
        + varint_len(tables.footprints().len())
        + footprints
        + varint_len(tables.sets().len())
        + sets
}

/// A postcard string's length: its varint length, then its bytes.
fn string_len(text: &str) -> usize {
    varint_len(text.len()) + text.len()
}

/// The length of `value` as an unsigned LEB128 varint (postcard's).
fn varint_len(value: usize) -> usize {
    let mut len = 1;
    let mut rest = value >> 7;
    while rest != 0 {
        len += 1;
        rest >>= 7;
    }
    len
}
