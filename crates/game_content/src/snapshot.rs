//! The registry snapshot (ADR 0012, amendment of 2026-12-12): what a server sends a client so
//! it plays with the world's block ids, and how the client checks it.
//!
//! The payload **is** the content hash's preimage ([`encode_preimage`]: the
//! [`CONTENT_HASH_VERSION`] byte, then the canonical postcard of the definitions), compressed
//! with zstd. [`build_snapshot`] makes it once at server start-up and checks its own bytes
//! with [`verify_snapshot`]. The client checks a received snapshot in a fixed order, each step
//! a typed [`SnapshotError`]: the sizes against [`MAX_SNAPSHOT_COMPRESSED_LEN`] and
//! [`MAX_SNAPSHOT_LEN`] before anything is allocated, zstd with exactly the declared length,
//! the version byte, a bounded decode with nothing left over (at most 65,536 blocks; since
//! version 2, the block types and each id's state, every list's length checked
//! before it is allocated, the property values of all types together at most one per block id:
//! a hostile server makes the client allocate in proportion to its ids, never more), the
//! registry's own rules ([`BlockRegistry::new`]: air first, valid names of at most
//! `MAX_BLOCK_NAME_LEN` bytes, known flag bits, no duplicate; [`BlockRegistry::with_states`]
//! for a typed one: valid types, every row a state of its type, every state named), the
//! canonical re-encoding (the
//! decoded definitions encode to exactly the received bytes, so the hash is a function of the
//! definitions), then BLAKE3 against the announced hash. Only a [`VerifiedContent`] gives the
//! registry back. [`verify_cached`] checks a cached preimage the same way, hash first.
//!
//! These bytes come from a server that may be hostile: no panic, no indexing (INV-03 extended
//! to decoders of peer data, decision D17).

#![warn(clippy::indexing_slicing)]

mod decode;
mod shapes;

use game_voxel::Face;
use game_voxel::{
    BlockRegistry,
    registry::{MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN, RegistryError},
    shape::ShapeError,
};
#[cfg(test)]
use game_voxel::{motion::Motion, shape::CONNECTION_VARIANTS};

use crate::bodies::{PackBodies, PackBodiesError};
use crate::content_hash::{CONTENT_HASH_VERSION, ContentHash, encode_preimage, hash_preimage};
use crate::gauges::{GaugeTable, GaugeTableError};
use crate::items::{ItemError, ItemRegistry};
use crate::modes::{ModeTable, ModeTableError};
use crate::recipes::{RecipeTable, RecipeTableError};
use crate::screens::ScreenDefs;
use crate::skies::{PackSkies, PackSkiesError};

use decode::{check_len, decode_preimage};

/// zstd level of the snapshot. Not a tunable: the snapshot is built once per server start and
/// is a few KiB; any level decodes.
pub const SNAPSHOT_ZSTD_LEVEL: i32 = 3;

/// Most entries a preimage may list: every id a `BlockId` can address.
const MAX_BLOCKS: usize = u16::MAX as usize + 1;

/// A surface's values (ADR 0051): slip, speed, jump, bounce, sneaking bounce, the rebound's cap,
/// whether one sprints.
#[cfg(test)]
type SurfaceTuple = (u16, u16, u16, u8, u8, u16, bool);

/// A climb (ADR 0051) as the snapshot lays it out: up, down, sideways and sneaking speeds, then
/// `push` and `jump`.
type ClimbTuple = (u16, u16, u16, u16, bool, bool);

/// What a state does to a body's motion (ADR 0051) as the snapshot lays it out, each part's
/// fields in their declared order: its drag, its carry, its lift, its field (ADR 0093).
type MotionTuple = (
    Option<DragTuple>,
    Option<CarryTuple>,
    Option<LiftTuple>,
    Option<FieldTuple>,
);
type DragTuple = (u16, u16, u16, u16, bool, bool);
type CarryTuple = (Face, u16, bool, bool);
type LiftTuple = (Face, u16, u16, u8, bool, bool, bool);
type FieldTuple = (bool, u8, u16, bool, u16);

#[cfg(test)]
fn motion_tuple(motion: &Motion) -> MotionTuple {
    (
        motion
            .drag
            .map(|d| (d.speed, d.fall, d.rise, d.jump, d.sprint, d.sneaking)),
        motion
            .carry
            .map(|c| (c.toward, c.speed, c.walking, c.sneaking)),
        motion.lift.map(|l| {
            (
                l.toward, l.speed, l.time_ms, l.reach, l.fades, l.floats, l.sneaking,
            )
        }),
        motion
            .field
            .map(|f| (f.repels, f.reach, f.strength, f.fades, f.max_speed)),
    )
}

/// The block definitions after the version byte, as postcard lays them out: exactly what
/// [`encode_preimage`] writes by hand before the item types (`content_hash`'s tests hold them
/// equal). Decoding
/// never goes through it: [`decode_preimage`] reads the same layout with a bound on every
/// list.
#[cfg(test)]
#[derive(serde::Serialize)]
pub(crate) struct ContentPreimage {
    blocks: Vec<(String, u8, [u8; 3])>,
    types: Vec<(
        String,
        Vec<(String, Vec<String>)>,
        Vec<u16>,
        Option<String>,
        Vec<String>,
        Vec<u16>,
        Vec<[[u16; 2]; 4]>,
        Vec<[[u16; 2]; CONNECTION_VARIANTS]>,
        // Its connection flags: bit 0 full faces, bit 1 vertical (a speleothem's stack).
        u8,
        Option<u8>,
        Vec<String>,
        Vec<[u8; 3]>,
        Option<u8>,
        // Its branching: `solid_from`, then each state's radius.
        Option<(u8, Vec<u8>)>,
        // Its fluid motion (ADR 0047): seven values, `fluid_values`' order.
        Option<(u16, u16, u16, u16, u16, u16, u16)>,
        // Whether it holds fluid (ADR 0047's pair rule), then each state's movement surface
        // (ADR 0051): `SurfaceTuple`, how each is climbed and what each does to a
        // body's motion. One nested tuple, since serde stops at 16 fields; postcard lays a nested tuple out as its fields, so the bytes are the same.
        (
            bool,
            Vec<SurfaceTuple>,
            Vec<Option<ClimbTuple>>,
            Vec<MotionTuple>,
            // What a press does (ADR 0041).
            Option<(u8, Vec<Option<u8>>, Vec<u8>, u8)>,
            // What each state takes from block light (ADR 0042).
            Vec<[u8; 3]>,
            // What it leaves in its place (ADR 0033), by loss.
            Option<([Option<String>; 3], bool)>,
            // Where the cells of its blocks lie (ADR 0056), the parts placed first, whether the
            // others replace.
            Option<(Vec<[i8; 3]>, Vec<u8>, bool)>,
            // What mining it takes (ADR 0021): ticks, tool, tier, required, wrong-tool percent.
            Option<(u16, Option<String>, u8, bool, u16)>,
            // What it shows of signals (ADR 0075): each state's sides, whether it conducts them, points
            // and climbs, then the side each state lies on, or none.
            Option<(Vec<u8>, bool, bool, bool, Vec<u8>)>,
        ),
    )>,
    rows: Vec<Option<(u16, u16)>>,
    // Each shape's boxes, then its ramp's byte.
    shapes: Vec<(Vec<([u8; 3], [u8; 3])>, u8)>,
    footprints: Vec<[u16; 16]>,
    sets: Vec<(u16, u16, [u16; 6], u8, u8, u16)>,
    tags: Vec<(String, Vec<u16>)>,
}

#[cfg(test)]
impl ContentPreimage {
    pub(crate) fn of(registry: &BlockRegistry) -> Self {
        let types = registry.type_defs();
        let rows = if types.is_empty() {
            Vec::new()
        } else {
            registry
                .ids()
                .map(|id| Some((registry.block_type(id)?.0, registry.state_index(id)?)))
                .collect()
        };
        Self {
            blocks: registry
                .iter()
                .map(|(_, name, flags, color)| (name.to_owned(), flags.0, color))
                .collect(),
            types: (0..=u16::MAX)
                .map(game_voxel::registry::BlockType)
                .zip(types)
                .map(|(number, def)| {
                    let properties = def
                        .properties
                        .into_iter()
                        .map(|property| (property.name, property.values))
                        .collect();
                    (
                        def.name,
                        properties,
                        def.default,
                        def.connects,
                        def.support_on,
                        registry.type_shape_sets(number).to_vec(),
                        registry.type_corner_shapes(number).to_vec(),
                        registry.type_connection_shapes(number).to_vec(),
                        crate::content_hash::connection_flags(registry, number),
                        registry.type_swing(number),
                        registry.type_joins(number).to_vec(),
                        registry
                            .type_light(number)
                            .iter()
                            .map(|emission| emission.channels())
                            .collect(),
                        registry.type_sky_cap(number),
                        registry
                            .type_branching(number)
                            .map(|branching| (branching.solid_from, branching.radii.clone())),
                        registry.type_fluid(number).map(|motion| {
                            let [a, b, c, d, e, f, g] = crate::content_hash::fluid_values(motion);
                            (a, b, c, d, e, f, g)
                        }),
                        (
                            registry.type_holds_fluid(number),
                            registry
                                .type_surface(number)
                                .iter()
                                .map(|surface| {
                                    (
                                        surface.slip,
                                        surface.speed,
                                        surface.jump,
                                        surface.bounce,
                                        surface.sneak_bounce,
                                        surface.bounce_max,
                                        surface.sprint,
                                    )
                                })
                                .collect(),
                            registry
                                .type_climb(number)
                                .iter()
                                .map(|climb| {
                                    climb.map(|c| {
                                        (c.up, c.down, c.sideways, c.sneak_down, c.push, c.jump)
                                    })
                                })
                                .collect(),
                            registry
                                .type_motion(number)
                                .iter()
                                .map(motion_tuple)
                                .collect(),
                            registry.type_interact(number).map(|interact| {
                                (
                                    interact.property,
                                    interact.next.clone(),
                                    interact.faces.clone(),
                                    interact.sneaking as u8,
                                )
                            }),
                            registry
                                .type_dampening(number)
                                .iter()
                                .map(|taken| taken.channels())
                                .collect(),
                            registry
                                .type_remains(number)
                                .map(|remains| (remains.left.clone(), remains.keeps)),
                            registry.type_multi_cell(number).map(|multi_cell| {
                                (
                                    multi_cell.cells.clone(),
                                    multi_cell.anchors.clone(),
                                    multi_cell.replaces,
                                )
                            }),
                            registry.type_mining(number).map(|mining| {
                                (
                                    mining.ticks,
                                    mining.tool.clone(),
                                    mining.tier,
                                    mining.requires_tool,
                                    mining.wrong_tool,
                                )
                            }),
                            registry.type_signal(number).map(|signal| {
                                (
                                    signal.joins.clone(),
                                    signal.conducts,
                                    signal.points,
                                    signal.climbs,
                                    signal
                                        .lies
                                        .iter()
                                        .map(|&side| side as u8)
                                        .collect::<Vec<u8>>(),
                                )
                            }),
                        ),
                    )
                })
                .collect(),
            rows,
            shapes: registry
                .shape_tables()
                .shapes()
                .iter()
                .map(|shape| {
                    let boxes = shape.boxes().iter().map(|one| (one.min, one.max));
                    (boxes.collect(), shape.ramp_code())
                })
                .collect(),
            footprints: registry
                .shape_tables()
                .footprints()
                .iter()
                .map(|footprint| footprint.0)
                .collect(),
            sets: registry
                .shape_tables()
                .sets()
                .iter()
                .map(|set| {
                    (
                        set.collision,
                        set.selection,
                        set.support,
                        set.occludes,
                        set.needs,
                        set.needs_area,
                    )
                })
                .collect(),
            tags: registry
                .tag_defs()
                .iter()
                .map(|tag| {
                    let members = tag
                        .members
                        .iter()
                        .map(|member| registry.type_of(member).map_or(0, |block| block.0))
                        .collect();
                    (tag.name.clone(), members)
                })
                .collect(),
        }
    }
}

/// A snapshot built by the server: its hash, the preimage's length and the compressed bytes,
/// what `RegistrySnapshot` carries.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BuiltSnapshot {
    pub hash: ContentHash,
    pub preimage_len: u32,
    pub compressed: Vec<u8>,
}

/// The registries checked from a snapshot, with their hash. The only way to a networked
/// client's content: nothing else builds one from a server's bytes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VerifiedContent {
    registry: BlockRegistry,
    items: ItemRegistry,
    bodies: PackBodies,
    screens: ScreenDefs,
    skies: PackSkies,
    gauges: GaugeTable,
    recipes: RecipeTable,
    modes: ModeTable,
    hash: ContentHash,
}

/// What a snapshot holds, taken apart: the block registry, the item registry, the bodies, the
/// screen definitions, the skies, the gauges, the recipes and the modes.
pub type Definitions = (
    BlockRegistry,
    ItemRegistry,
    PackBodies,
    ScreenDefs,
    PackSkies,
    GaugeTable,
    RecipeTable,
    ModeTable,
);

impl VerifiedContent {
    pub fn registry(&self) -> &BlockRegistry {
        &self.registry
    }

    pub fn items(&self) -> &ItemRegistry {
        &self.items
    }

    pub fn bodies(&self) -> &PackBodies {
        &self.bodies
    }

    pub fn screens(&self) -> &ScreenDefs {
        &self.screens
    }

    pub fn skies(&self) -> &PackSkies {
        &self.skies
    }

    pub fn gauges(&self) -> &GaugeTable {
        &self.gauges
    }

    pub fn recipes(&self) -> &RecipeTable {
        &self.recipes
    }

    pub fn modes(&self) -> &ModeTable {
        &self.modes
    }

    pub fn hash(&self) -> ContentHash {
        self.hash
    }

    pub fn into_registry(self) -> BlockRegistry {
        self.registry
    }

    /// The content, taken apart.
    pub fn into_parts(self) -> Definitions {
        (
            self.registry,
            self.items,
            self.bodies,
            self.screens,
            self.skies,
            self.gauges,
            self.recipes,
            self.modes,
        )
    }
}

/// Why a snapshot was refused. Every variant is a disconnection with this reason, and nothing
/// of the snapshot is used or cached.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("the snapshot's {what} is {len} bytes, past its cap of {max}")]
    TooLarge {
        what: &'static str,
        len: usize,
        max: usize,
    },
    #[error("zstd could not compress the snapshot: {0}")]
    Compress(String),
    #[error("the snapshot does not decompress: {0}")]
    Decompress(String),
    #[error("the snapshot decompresses to {actual} bytes, not the {declared} it declares")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("the snapshot is empty")]
    Empty,
    #[error("the snapshot's content version {0} is not this build's {CONTENT_HASH_VERSION}")]
    UnsupportedContentVersion(u8),
    #[error("the snapshot's definitions do not decode: {0}")]
    Decode(postcard::Error),
    #[error("the snapshot lists more {what} than its cap of {max}")]
    TooMany { what: &'static str, max: usize },
    #[error("the snapshot lists a property of {0} values, not two or more")]
    TooFewValues(usize),
    #[error("the snapshot names needed face {0}, which is no face")]
    BadNeed(u8),
    #[error("the snapshot names side {0} a wire lies on, which is no face")]
    BadSide(u8),
    #[error("the snapshot holds an option tagged {0}, not 0 or 1")]
    BadOption(u8),
    #[error("the snapshot names shape table entry {0}, which it does not hold")]
    BadShapeRef(u16),
    #[error("the snapshot names block type {0} in a block tag, which it does not hold")]
    BadTagMember(u16),
    #[error("the snapshot declares {sets} shape sets for a block type of {states} states")]
    ShapeSetCount { sets: usize, states: usize },
    #[error("the snapshot declares {corners} corner variants for a block type of {states} states")]
    CornerCount { corners: usize, states: usize },
    #[error(
        "the snapshot declares {connections} connected variant sets for a block type of {states} \
         states"
    )]
    ConnectionCount { connections: usize, states: usize },
    #[error("the snapshot declares {lights} lights for a block type of {states} states")]
    LightCount { lights: usize, states: usize },
    /// Emitted, or taken from what enters.
    #[error("the snapshot gives a light of levels {0:?}, past 15")]
    BadLight([u8; 3]),
    #[error("the snapshot holds an invalid shape: {0}")]
    BadShape(ShapeError),
    #[error("{0} bytes follow the snapshot's definitions")]
    TrailingBytes(usize),
    #[error("the snapshot's registry is invalid: {0}")]
    InvalidRegistry(#[from] RegistryError),
    #[error("the snapshot's item types are invalid: {0}")]
    InvalidItems(#[from] ItemError),
    #[error("the snapshot's bodies cannot be: {0}")]
    InvalidBodies(#[from] PackBodiesError),
    #[error("the snapshot's screen definitions are invalid: {0}")]
    InvalidScreen(String),
    #[error("the snapshot's skies cannot be: {0}")]
    InvalidSkies(#[from] PackSkiesError),
    #[error("the snapshot's gauges cannot be: {0}")]
    InvalidGauges(#[from] GaugeTableError),
    #[error("the snapshot's recipes cannot be: {0}")]
    InvalidRecipes(#[from] RecipeTableError),
    #[error("the snapshot's modes cannot be: {0}")]
    InvalidModes(#[from] ModeTableError),
    #[error("the snapshot's bytes are not the canonical encoding of its definitions")]
    NonCanonical,
    #[error("the snapshot's hash is {actual}, not the announced {announced}")]
    HashMismatch {
        announced: ContentHash,
        actual: ContentHash,
    },
}

/// Server: the snapshot of `registry`, `items`, `bodies`, `screens`, `skies`, `gauges`, `recipes` and `modes`,
/// compressed, then checked as a client would check it (an encoder and decoder that disagree, or content past the caps, stop the start).
#[expect(
    clippy::too_many_arguments,
    reason = "each part of the content, in the order of the hash"
)]
pub fn build_snapshot(
    registry: &BlockRegistry,
    items: &ItemRegistry,
    bodies: &PackBodies,
    screens: &ScreenDefs,
    skies: &PackSkies,
    gauges: &GaugeTable,
    recipes: &RecipeTable,
    modes: &ModeTable,
) -> Result<BuiltSnapshot, SnapshotError> {
    let preimage = encode_preimage(
        registry, items, bodies, screens, skies, gauges, recipes, modes,
    );
    check_len("preimage", preimage.len(), MAX_SNAPSHOT_LEN)?;
    let compressed = zstd::bulk::compress(&preimage, SNAPSHOT_ZSTD_LEVEL)
        .map_err(|error| SnapshotError::Compress(error.to_string()))?;
    check_len("payload", compressed.len(), MAX_SNAPSHOT_COMPRESSED_LEN)?;
    let preimage_len = u32::try_from(preimage.len()).map_err(|_| SnapshotError::TooLarge {
        what: "preimage",
        len: preimage.len(),
        max: MAX_SNAPSHOT_LEN,
    })?;
    let built = BuiltSnapshot {
        hash: hash_preimage(&preimage),
        preimage_len,
        compressed,
    };
    verify_snapshot(built.hash, built.preimage_len, &built.compressed)?;
    Ok(built)
}

/// Client: checks a received snapshot (`decompressed_len` and `payload` as received) against
/// the `announced` hash, in the order of the module documentation.
pub fn verify_snapshot(
    announced: ContentHash,
    decompressed_len: u32,
    payload: &[u8],
) -> Result<VerifiedContent, SnapshotError> {
    check_len("payload", payload.len(), MAX_SNAPSHOT_COMPRESSED_LEN)?;
    let declared = usize::try_from(decompressed_len).unwrap_or(usize::MAX);
    check_len("declared preimage", declared, MAX_SNAPSHOT_LEN)?;
    // `bulk::decompress` allocates `declared` bytes at most and refuses a frame that declares
    // more, before decompressing it.
    let preimage = zstd::bulk::decompress(payload, declared)
        .map_err(|error| SnapshotError::Decompress(error.to_string()))?;
    if preimage.len() != declared {
        return Err(SnapshotError::LengthMismatch {
            declared,
            actual: preimage.len(),
        });
    }
    let (registry, items, bodies, screens, skies, gauges, recipes, modes) =
        decode_preimage(&preimage)?;
    let actual = hash_preimage(&preimage);
    if actual != announced {
        return Err(SnapshotError::HashMismatch { announced, actual });
    }
    Ok(VerifiedContent {
        registry,
        items,
        bodies,
        screens,
        skies,
        gauges,
        recipes,
        modes,
        hash: actual,
    })
}

/// Client: checks a cached preimage (the file named by `announced`): its size, its hash
/// first (a file is only trusted for the content it hashes to), then the same checks as a
/// received snapshot.
pub fn verify_cached(
    announced: ContentHash,
    preimage: &[u8],
) -> Result<VerifiedContent, SnapshotError> {
    check_len("cached preimage", preimage.len(), MAX_SNAPSHOT_LEN)?;
    let actual = hash_preimage(preimage);
    if actual != announced {
        return Err(SnapshotError::HashMismatch { announced, actual });
    }
    let (registry, items, bodies, screens, skies, gauges, recipes, modes) =
        decode_preimage(preimage)?;
    Ok(VerifiedContent {
        registry,
        items,
        bodies,
        screens,
        skies,
        gauges,
        recipes,
        modes,
        hash: actual,
    })
}

#[cfg(test)]
mod tests;
