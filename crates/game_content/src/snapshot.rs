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
//! version 2, step B1-5, the block types and each id's state, every list's length checked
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

use game_voxel::Face;
use game_voxel::{
    BlockDef, BlockFlags, BlockRegistry, BlockTagDef, BlockType, BlockTypeDef, Box16, Branching,
    CONNECTION_VARIANTS, Carry, Climb, CornerShapes, Dampening, Drag, Emission, FaceSupport,
    FluidMotion, Footprint, Lift, MAX_BLOCK_NAME_LEN, MAX_BOXES_PER_SHAPE, MAX_JOINS,
    MAX_PROPERTIES, MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN, MAX_STATES_PER_BLOCK, Motion,
    Need, PropertyDef, RegistryError, RowState, SUPPORT_FULL, SUPPORT_NONE, Shape, ShapeError,
    ShapeSet, StateShapes, Surface,
};
use serde::de::DeserializeOwned;

use crate::content_hash::{CONTENT_HASH_VERSION, ContentHash, encode_preimage, hash_preimage};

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
/// fields in their declared order: its drag, its carry, its lift.
type MotionTuple = (Option<DragTuple>, Option<CarryTuple>, Option<LiftTuple>);
type DragTuple = (u16, u16, u16, u16, bool, bool);
type CarryTuple = (Face, u16, bool, bool);
type LiftTuple = (Face, u16, u16, u8, bool, bool, bool);

fn motion_from((drag, carry, lift): MotionTuple) -> Motion {
    Motion {
        drag: drag.map(|(speed, fall, rise, jump, sprint, sneaking)| Drag {
            speed,
            fall,
            rise,
            jump,
            sprint,
            sneaking,
        }),
        carry: carry.map(|(toward, speed, walking, sneaking)| Carry {
            toward,
            speed,
            walking,
            sneaking,
        }),
        lift: lift.map(
            |(toward, speed, time_ms, reach, fades, floats, sneaking)| Lift {
                toward,
                speed,
                time_ms,
                reach,
                fades,
                floats,
                sneaking,
            },
        ),
    }
}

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
    )
}

/// The definitions after the version byte, as postcard lays them out: exactly what
/// [`encode_preimage`] writes by hand (`content_hash`'s test holds them equal). Decoding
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
        ),
    )>,
    rows: Vec<Option<(u16, u16)>>,
    shapes: Vec<Vec<([u8; 3], [u8; 3])>>,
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
                .map(game_voxel::BlockType)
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
                        ),
                    )
                })
                .collect(),
            rows,
            shapes: registry
                .shape_tables()
                .shapes()
                .iter()
                .map(|shape| shape.boxes().iter().map(|one| (one.min, one.max)).collect())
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

/// A registry checked from a snapshot, with its hash. The only way to a networked client's
/// registry: nothing else builds one from a server's bytes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VerifiedContent {
    registry: BlockRegistry,
    hash: ContentHash,
}

impl VerifiedContent {
    pub fn registry(&self) -> &BlockRegistry {
        &self.registry
    }

    pub fn hash(&self) -> ContentHash {
        self.hash
    }

    pub fn into_registry(self) -> BlockRegistry {
        self.registry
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
    #[error("the snapshot's bytes are not the canonical encoding of its definitions")]
    NonCanonical,
    #[error("the snapshot's hash is {actual}, not the announced {announced}")]
    HashMismatch {
        announced: ContentHash,
        actual: ContentHash,
    },
}

/// Server: the snapshot of `registry`, compressed, then checked as a client would check it
/// (an encoder and decoder that disagree, or a registry past the caps, stop the start).
pub fn build_snapshot(registry: &BlockRegistry) -> Result<BuiltSnapshot, SnapshotError> {
    let preimage = encode_preimage(registry);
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
    let registry = decode_preimage(&preimage)?;
    let actual = hash_preimage(&preimage);
    if actual != announced {
        return Err(SnapshotError::HashMismatch { announced, actual });
    }
    Ok(VerifiedContent {
        registry,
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
    Ok(VerifiedContent {
        registry: decode_preimage(preimage)?,
        hash: actual,
    })
}

/// The registry a preimage describes: the version byte, a bounded decode with nothing left,
/// the registry's rules, then the canonical re-encoding.
fn decode_preimage(preimage: &[u8]) -> Result<BlockRegistry, SnapshotError> {
    let (&version, body) = preimage.split_first().ok_or(SnapshotError::Empty)?;
    if version != CONTENT_HASH_VERSION {
        return Err(SnapshotError::UnsupportedContentVersion(version));
    }
    let mut reader = Reader(body);
    let count = reader.len("blocks", MAX_BLOCKS)?;
    let mut defs = Vec::with_capacity(count);
    for _ in 0..count {
        defs.push(BlockDef {
            name: reader.take()?,
            flags: BlockFlags(reader.take()?),
            color: reader.take()?,
        });
    }
    // A type has a state at least, a state an id: at most one type per id. The values of a
    // type never outnumber its states (two values or more per property), its states are ids
    // of their own: the values of all types together are at most the ids.
    let type_count = reader.len("block types", count)?;
    let mut types = Vec::with_capacity(type_count);
    let mut type_sets: Vec<Vec<u16>> = Vec::with_capacity(type_count);
    let mut type_corners: Vec<Vec<[[u16; 2]; 4]>> = Vec::with_capacity(type_count);
    let mut corners_left = count;
    let mut type_connections: Vec<Vec<[[u16; 2]; CONNECTION_VARIANTS]>> =
        Vec::with_capacity(type_count);
    let mut connections_left = count;
    // The shapes the tables may hold (review of the connected blocks: a fixed multiple of the
    // ids would refuse a pack of many connected geometries): every set's two, every variant's
    // two, plus the empty and full ones, counted from what the types declared.
    let mut shape_refs: usize = 2;
    let mut values_left = count;
    // Declared shape sets are one per state, a state an id: all of them together are at most
    // the ids (review of B3-1a: a bound per type alone let 64 sets per type through, about
    // 1.3 GB from a 4 MiB preimage).
    let mut sets_left = count;
    let mut on_left = count;
    for _ in 0..type_count {
        let name = reader.text()?;
        let property_count = reader.len("properties of a block type", MAX_PROPERTIES)?;
        let mut states: usize = 1;
        let mut properties = Vec::with_capacity(property_count);
        for _ in 0..property_count {
            let name = reader.text()?;
            let value_count = reader.len("values of a property", MAX_STATES_PER_BLOCK)?;
            // The bound below holds only with two values or more (the registry's rule).
            if value_count < 2 {
                return Err(SnapshotError::TooFewValues(value_count));
            }
            values_left = values_left
                .checked_sub(value_count)
                .ok_or(SnapshotError::TooMany {
                    what: "property values",
                    max: count,
                })?;
            states = states
                .checked_mul(value_count)
                .filter(|states| *states <= MAX_STATES_PER_BLOCK)
                .ok_or(SnapshotError::TooMany {
                    what: "states of a block type",
                    max: MAX_STATES_PER_BLOCK,
                })?;
            let mut values = Vec::with_capacity(value_count);
            for _ in 0..value_count {
                values.push(reader.text()?);
            }
            properties.push(PropertyDef { name, values });
        }
        let default_count = reader.len("default values of a block type", MAX_PROPERTIES)?;
        let mut default = Vec::with_capacity(default_count);
        for _ in 0..default_count {
            default.push(reader.take()?);
        }
        let connects = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.text()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // Step B3-5a: the types it may stand on, at most one per type and, all types
        // together, one per id (each names a type: at most the types, which are at most the
        // ids); the registry checks the names.
        let on_count = reader.len("blocks a type stands on", type_count)?;
        on_left = on_left
            .checked_sub(on_count)
            .ok_or(SnapshotError::TooMany {
                what: "blocks types stand on",
                max: count,
            })?;
        let mut support_on = Vec::with_capacity(on_count);
        for _ in 0..on_count {
            support_on.push(reader.text()?);
        }
        let set_count = reader.len("shape sets of a block type", states)?;
        if set_count != 0 && set_count != states {
            return Err(SnapshotError::ShapeSetCount {
                sets: set_count,
                states,
            });
        }
        sets_left = sets_left
            .checked_sub(set_count)
            .ok_or(SnapshotError::TooMany {
                what: "shape sets of block types",
                max: count,
            })?;
        let mut sets = Vec::with_capacity(set_count);
        for _ in 0..set_count {
            sets.push(reader.take::<u16>()?);
        }
        type_sets.push(sets);
        // Step B3-6a: its corner variants, none or one per state, all types together at most
        // one per id.
        let corner_count = reader.len("corner variants of a block type", states)?;
        if corner_count != 0 && corner_count != states {
            return Err(SnapshotError::CornerCount {
                corners: corner_count,
                states,
            });
        }
        corners_left = corners_left
            .checked_sub(corner_count)
            .ok_or(SnapshotError::TooMany {
                what: "corner variants of block types",
                max: count,
            })?;
        let mut corners = Vec::with_capacity(corner_count);
        for _ in 0..corner_count {
            corners.push(reader.take::<[[u16; 2]; 4]>()?);
        }
        type_corners.push(corners);
        // ADR 0034 amendment of 2026-12-19: its connected variants, none or one set per
        // state, all types together at most one per id, then its full-faces flag.
        let connection_count = reader.len("connected variants of a block type", states)?;
        if connection_count != 0 && connection_count != states {
            return Err(SnapshotError::ConnectionCount {
                connections: connection_count,
                states,
            });
        }
        // A connected type has a group and no corners (`TypeError::BadConnections`), refused
        // here before its variants are allocated (review of C1-C4).
        if connection_count != 0 && (connects.is_none() || corner_count != 0) {
            return Err(RegistryError::Type(game_voxel::TypeError::BadConnections(name)).into());
        }
        connections_left =
            connections_left
                .checked_sub(connection_count)
                .ok_or(SnapshotError::TooMany {
                    what: "connected variants of block types",
                    max: count,
                })?;
        let mut connections = Vec::with_capacity(connection_count);
        for _ in 0..connection_count {
            connections.push(reader.take::<[[u16; 2]; CONNECTION_VARIANTS]>()?);
        }
        type_connections.push(connections);
        // Bit 0 full faces, bit 1 vertical (caves step C7); nothing else.
        let flags = reader.take::<u8>()?;
        if flags > 0b11 {
            return Err(SnapshotError::BadOption(flags));
        }
        let (connects_full_faces, connects_vertically) = (flags & 1 != 0, flags & 2 != 0);
        // ADR 0041: the property an interact swings (the registry checks it).
        let swing = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.take::<u8>()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0041: the groups its sides join, at most `MAX_JOINS` (the registry checks them).
        let join_count = reader.len("groups a block type joins", MAX_JOINS)?;
        let mut joins = Vec::with_capacity(join_count);
        for _ in 0..join_count {
            joins.push(reader.text()?);
        }
        // ADR 0042: each state's light, none or one per state, each level at most 15.
        let light_count = reader.len("light of a block type's states", states)?;
        if light_count != 0 && light_count != states {
            return Err(SnapshotError::LightCount {
                lights: light_count,
                states,
            });
        }
        let mut light = Vec::with_capacity(light_count);
        for _ in 0..light_count {
            let [red, green, blue] = reader.take::<[u8; 3]>()?;
            light.push(
                Emission::new(red, green, blue)
                    .ok_or(SnapshotError::BadLight([red, green, blue]))?,
            );
        }
        // ADR 0042 amendment of 2026-12-20: its sky cap (the registry checks its level).
        let sky_cap = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.take::<u8>()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // Forests stage B2: its branching, one radius per state (the registry checks their
        // values, `solid_from` and the count).
        let branching = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let solid_from = reader.take::<u8>()?;
                let radius_count = reader.len("radii of a branching type's states", states)?;
                let mut radii = Vec::with_capacity(radius_count);
                for _ in 0..radius_count {
                    radii.push(reader.take::<u8>()?);
                }
                Some(Branching { radii, solid_from })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0047: its fluid motion (the registry checks its ranges and properties).
        let fluid = match reader.take::<u8>()? {
            0 => None,
            1 => Some(FluidMotion {
                half_life_ms: reader.take::<u16>()?,
                sprint_half_life_ms: reader.take::<u16>()?,
                swim: reader.take::<u16>()?,
                sprint: reader.take::<u16>()?,
                rise: reader.take::<u16>()?,
                sink: reader.take::<u16>()?,
                current: reader.take::<u16>()?,
            }),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0047's pair rule (the registry refuses it on a fluid).
        let holds_fluid = match reader.take::<u8>()? {
            0 => false,
            1 => true,
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0051: each state's movement surface, none or one per state (the registry
        // checks the count and the ranges).
        let surface_count = reader.len("surfaces of a block type's states", states)?;
        let mut surface = Vec::with_capacity(surface_count);
        for _ in 0..surface_count {
            surface.push(Surface {
                slip: reader.take::<u16>()?,
                speed: reader.take::<u16>()?,
                jump: reader.take::<u16>()?,
                bounce: reader.take::<u8>()?,
                sneak_bounce: reader.take::<u8>()?,
                bounce_max: reader.take::<u16>()?,
                sprint: reader.take::<bool>()?,
            });
        }
        // ADR 0051: how each state is climbed, none or one entry per state (the registry checks
        // the count and the ranges).
        let climb_count = reader.len("climbs of a block type's states", states)?;
        let mut climb = Vec::with_capacity(climb_count);
        for _ in 0..climb_count {
            let written: Option<ClimbTuple> = reader.take()?;
            climb.push(
                written.map(|(up, down, sideways, sneak_down, push, jump)| Climb {
                    up,
                    down,
                    sideways,
                    sneak_down,
                    push,
                    jump,
                }),
            );
        }
        // ADR 0051: what each state does to a body's motion, none or one entry per state (the
        // registry checks the count and the ranges).
        let motion_count = reader.len("motions of a block type's states", states)?;
        let mut motion = Vec::with_capacity(motion_count);
        for _ in 0..motion_count {
            motion.push(motion_from(reader.take()?));
        }
        // ADR 0041: what a press does (the registry checks its property, values and faces).
        let interact = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let property = reader.take::<u8>()?;
                let next_count =
                    reader.len("values a press goes from", game_voxel::MAX_STATES_PER_BLOCK)?;
                let mut next = Vec::with_capacity(next_count);
                for _ in 0..next_count {
                    next.push(reader.take::<Option<u8>>()?);
                }
                let face_count = reader.len("pressed faces of a block type's states", states)?;
                let mut faces = Vec::with_capacity(face_count);
                for _ in 0..face_count {
                    faces.push(reader.take::<u8>()?);
                }
                let sneaking = reader.take::<u8>()?;
                Some(game_voxel::Interact {
                    property,
                    next,
                    faces,
                    sneaking: game_voxel::SneakPress::from_byte(sneaking)
                        .ok_or(SnapshotError::BadOption(sneaking))?,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0042: what each state takes from block light, none or one entry per state (the
        // registry checks the count), each level at most 15.
        let dampens_count = reader.len("dampening of a block type's states", states)?;
        let mut dampens = Vec::with_capacity(dampens_count);
        for _ in 0..dampens_count {
            let [red, green, blue] = reader.take::<[u8; 3]>()?;
            dampens.push(
                Dampening::new(red, green, blue)
                    .ok_or(SnapshotError::BadLight([red, green, blue]))?,
            );
        }
        // ADR 0033: what it leaves in its place (the registry checks the names, once every type
        // is known).
        let remains = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let mut left = [None, None, None];
                for name in &mut left {
                    *name = match reader.take::<u8>()? {
                        0 => None,
                        1 => Some(reader.text()?),
                        tag => return Err(SnapshotError::BadOption(tag)),
                    };
                }
                Some(game_voxel::Remains {
                    left,
                    keeps: reader.take()?,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0056: where the cells of its blocks lie, one per state (the registry checks the
        // count, and that they make one block).
        let multi_cell = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let cell_count = reader.len("cells of a block type's states", states)?;
                let mut cells = Vec::with_capacity(cell_count);
                for _ in 0..cell_count {
                    cells.push(reader.take::<[i8; 3]>()?);
                }
                let anchor_count =
                    reader.len("parts a block type is placed by", game_voxel::MAX_PARTS)?;
                let mut anchors = Vec::with_capacity(anchor_count);
                for _ in 0..anchor_count {
                    anchors.push(reader.take::<u8>()?);
                }
                Some(game_voxel::MultiCell {
                    cells,
                    anchors,
                    replaces: reader.take()?,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        shape_refs = shape_refs
            .saturating_add(set_count.saturating_mul(2))
            .saturating_add(corner_count.saturating_mul(8))
            .saturating_add(connection_count.saturating_mul(2 * CONNECTION_VARIANTS));
        types.push(BlockTypeDef {
            name,
            properties,
            default,
            connects,
            support_on,
            connects_full_faces,
            connects_vertically,
            swing,
            joins,
            light,
            sky_cap,
            branching,
            fluid,
            holds_fluid,
            surface,
            climb,
            motion,
            interact,
            dampens,
            remains,
            multi_cell,
            ..BlockTypeDef::default()
        });
    }
    let row_count = reader.len("rows", count)?;
    let mut rows = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        let row: Option<(u16, u16)> = reader.take()?;
        rows.push(row.map(|(block, index)| RowState {
            block: BlockType(block),
            index,
        }));
    }
    // The flags' sets of ids without a type add two shapes each at most.
    let shape_refs = shape_refs.saturating_add(count.saturating_mul(2));
    let tables = read_shape_tables(&mut reader, count, shape_refs)?;
    for (((def, sets), corners), connections) in types
        .iter_mut()
        .zip(type_sets)
        .zip(type_corners)
        .zip(type_connections)
    {
        def.shapes = sets
            .into_iter()
            .map(|set| tables.state_shapes(set))
            .collect::<Result<_, _>>()?;
        def.corners = corners
            .into_iter()
            .map(|state| tables.corner_shapes(state))
            .collect::<Result<_, _>>()?;
        def.connections = connections
            .into_iter()
            .map(|state| tables.variant_shapes(state))
            .collect::<Result<_, _>>()?;
    }
    // ADR 0040: the block tags shared code reads, at most one per id, their members all
    // together at most one per id (the loader keeps the same bound), each a type of the
    // snapshot; the registry checks names and order.
    let tag_count = reader.len("block tags", count)?;
    let mut members_left = count;
    let mut tags = Vec::with_capacity(tag_count);
    for _ in 0..tag_count {
        let name = reader.text()?;
        let member_count = reader.len("members of a block tag", types.len())?;
        members_left = members_left
            .checked_sub(member_count)
            .ok_or(SnapshotError::TooMany {
                what: "block tag members",
                max: count,
            })?;
        let mut members = Vec::with_capacity(member_count);
        for _ in 0..member_count {
            let number: u16 = reader.take()?;
            let member = types
                .get(usize::from(number))
                .ok_or(SnapshotError::BadTagMember(number))?;
            members.push(member.name.clone());
        }
        tags.push(BlockTagDef { name, members });
    }
    if !reader.0.is_empty() {
        return Err(SnapshotError::TrailingBytes(reader.0.len()));
    }
    let registry = if types.is_empty() && rows.is_empty() && tags.is_empty() {
        BlockRegistry::new(defs)?
    } else {
        BlockRegistry::with_states_and_tags(defs, types, tags, rows)?
    };
    if encode_preimage(&registry) != preimage {
        return Err(SnapshotError::NonCanonical);
    }
    Ok(registry)
}

/// The shape tables as read, before the registry rebuilds its own (its re-encoding must then
/// give back these exact bytes).
struct ReadTables {
    shapes: Vec<Vec<Box16>>,
    footprints: Vec<Footprint>,
    sets: Vec<ShapeSet>,
}

impl ReadTables {
    /// The shapes set `index` names, each checked for its role (a collision box may rise
    /// higher than a selection box).
    fn state_shapes(&self, index: u16) -> Result<StateShapes, SnapshotError> {
        let set = *self
            .sets
            .get(usize::from(index))
            .ok_or(SnapshotError::BadShapeRef(index))?;
        let boxes = |shape: u16| {
            self.shapes
                .get(usize::from(shape))
                .cloned()
                .ok_or(SnapshotError::BadShapeRef(shape))
        };
        let mut support = [FaceSupport::None; 6];
        for (slot, reference) in support.iter_mut().zip(set.support) {
            *slot = self.support(reference)?;
        }
        // Step B3-5a: the needed face (0: none) and area; an area naming nothing is not
        // canonical (the registry drops it), which the re-encoding check refuses.
        let needs = match set.needs.checked_sub(1) {
            None => None,
            Some(face) => Some(Need {
                face: *Face::ALL
                    .get(usize::from(face))
                    .ok_or(SnapshotError::BadNeed(set.needs))?,
                area: self.support(set.needs_area)?,
            }),
        };
        Ok(StateShapes {
            collision: Shape::collision(boxes(set.collision)?).map_err(SnapshotError::BadShape)?,
            selection: Shape::selection(boxes(set.selection)?).map_err(SnapshotError::BadShape)?,
            support,
            occludes: set.occludes,
            needs,
        })
    }

    /// A state's corner variants from their shapes' indexes (step B3-6a), each checked for
    /// its role.
    fn corner_shapes(&self, state: [[u16; 2]; 4]) -> Result<[CornerShapes; 4], SnapshotError> {
        self.variant_shapes(state)
    }

    /// A state's variants (corners, or connected masks) from their shapes' indexes, each
    /// checked for its role.
    fn variant_shapes<const N: usize>(
        &self,
        state: [[u16; 2]; N],
    ) -> Result<[CornerShapes; N], SnapshotError> {
        let boxes = |shape: u16| {
            self.shapes
                .get(usize::from(shape))
                .cloned()
                .ok_or(SnapshotError::BadShapeRef(shape))
        };
        let mut variants: [CornerShapes; N] = std::array::from_fn(|_| CornerShapes::default());
        for (slot, [collision, selection]) in variants.iter_mut().zip(state) {
            *slot = CornerShapes {
                collision: Shape::collision(boxes(collision)?).map_err(SnapshotError::BadShape)?,
                selection: Shape::selection(boxes(selection)?).map_err(SnapshotError::BadShape)?,
            };
        }
        Ok(variants)
    }

    /// The support a set's reference names, if the tables hold it.
    fn support(&self, reference: u16) -> Result<FaceSupport, SnapshotError> {
        Ok(match reference {
            SUPPORT_NONE => FaceSupport::None,
            SUPPORT_FULL => FaceSupport::Full,
            other => FaceSupport::Footprint(
                *self
                    .footprints
                    .get(usize::from(other - 2))
                    .ok_or(SnapshotError::BadShapeRef(other))?,
            ),
        })
    }
}

/// The shape tables at the end of a preimage, every list bounded before it is allocated: at
/// most `shape_refs` shapes (what the types and ids declared reference: every set's two,
/// every corner and connected variant's two, the empty and full ones),
/// [`MAX_BOXES_PER_SHAPE`] boxes a shape, seven footprints per id (six offered faces and a
/// need), one set per id.
fn read_shape_tables(
    reader: &mut Reader<'_>,
    ids: usize,
    shape_refs: usize,
) -> Result<ReadTables, SnapshotError> {
    // Never more entries than a `u16` index reaches (two of the support references are not
    // footprints).
    let addressable = usize::from(u16::MAX) + 1;
    let shape_count = reader.len("shapes", shape_refs.min(addressable))?;
    let mut shapes = Vec::with_capacity(shape_count);
    for _ in 0..shape_count {
        let box_count = reader.len("boxes of a shape", MAX_BOXES_PER_SHAPE)?;
        let mut boxes = Vec::with_capacity(box_count);
        for _ in 0..box_count {
            boxes.push(Box16 {
                min: reader.take()?,
                max: reader.take()?,
            });
        }
        shapes.push(boxes);
    }
    // Six faces and a needed area per set, a set per id.
    let footprint_count = reader.len("footprints", ids.saturating_mul(7).min(addressable - 2))?;
    let mut footprints = Vec::with_capacity(footprint_count);
    for _ in 0..footprint_count {
        footprints.push(Footprint(reader.take()?));
    }
    let set_count = reader.len("shape sets", ids)?;
    let mut sets = Vec::with_capacity(set_count);
    for _ in 0..set_count {
        sets.push(ShapeSet {
            collision: reader.take()?,
            selection: reader.take()?,
            support: reader.take()?,
            occludes: reader.take()?,
            needs: reader.take()?,
            needs_area: reader.take()?,
        });
    }
    Ok(ReadTables {
        shapes,
        footprints,
        sets,
    })
}

/// Reads postcard values one at a time from the bytes left.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// The next value (a string allocates at most the bytes left).
    fn take<T: DeserializeOwned>(&mut self) -> Result<T, SnapshotError> {
        let (value, rest) = postcard::take_from_bytes(self.0).map_err(SnapshotError::Decode)?;
        self.0 = rest;
        Ok(value)
    }

    /// A type's, property's or value's text: borrowed, refused past `MAX_BLOCK_NAME_LEN`
    /// before it is copied (each is a part of a state key, within that bound), so a long one
    /// never reaches an error message, a log or the registry.
    fn text(&mut self) -> Result<String, SnapshotError> {
        let text: &str = self.take_borrowed()?;
        if text.len() > MAX_BLOCK_NAME_LEN {
            return Err(SnapshotError::TooLarge {
                what: "block type text",
                len: text.len(),
                max: MAX_BLOCK_NAME_LEN,
            });
        }
        Ok(text.to_owned())
    }

    fn take_borrowed<T: serde::Deserialize<'a>>(&mut self) -> Result<T, SnapshotError> {
        let (value, rest) = postcard::take_from_bytes(self.0).map_err(SnapshotError::Decode)?;
        self.0 = rest;
        Ok(value)
    }

    /// A list's length (postcard's varint), refused past `max` before anything is allocated.
    fn len(&mut self, what: &'static str, max: usize) -> Result<usize, SnapshotError> {
        let len: u64 = self.take()?;
        usize::try_from(len)
            .ok()
            .filter(|len| *len <= max)
            .ok_or(SnapshotError::TooMany { what, max })
    }
}

fn check_len(what: &'static str, len: usize, max: usize) -> Result<(), SnapshotError> {
    if len > max {
        return Err(SnapshotError::TooLarge { what, len, max });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
