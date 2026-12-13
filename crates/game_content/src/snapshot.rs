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

use game_voxel::{
    BlockDef, BlockFlags, BlockRegistry, BlockType, BlockTypeDef, MAX_BLOCK_NAME_LEN,
    MAX_PROPERTIES, MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN, MAX_STATES_PER_BLOCK,
    PropertyDef, RegistryError, RowState, Support,
};
use serde::de::DeserializeOwned;

use crate::content_hash::{CONTENT_HASH_VERSION, ContentHash, encode_preimage, hash_preimage};

/// zstd level of the snapshot. Not a tunable: the snapshot is built once per server start and
/// is a few KiB; any level decodes.
pub const SNAPSHOT_ZSTD_LEVEL: i32 = 3;

/// Most entries a preimage may list: every id a `BlockId` can address.
const MAX_BLOCKS: usize = u16::MAX as usize + 1;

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
        u8,
        Option<String>,
    )>,
    rows: Vec<Option<(u16, u16)>>,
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
            types: types
                .into_iter()
                .map(|def| {
                    let properties = def
                        .properties
                        .into_iter()
                        .map(|property| (property.name, property.values))
                        .collect();
                    (
                        def.name,
                        properties,
                        def.default,
                        def.support as u8,
                        def.connects,
                    )
                })
                .collect(),
            rows,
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
    #[error("the snapshot names support {0}, which this build does not know")]
    UnknownSupport(u8),
    #[error("the snapshot holds an option tagged {0}, not 0 or 1")]
    BadOption(u8),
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
    let mut values_left = count;
    for _ in 0..type_count {
        let name = reader.text()?;
        let property_count = reader.len("properties of a block type", MAX_PROPERTIES)?;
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
        let support = reader.take::<u8>()?;
        let support = Support::from_byte(support).ok_or(SnapshotError::UnknownSupport(support))?;
        let connects = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.text()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        types.push(BlockTypeDef {
            name,
            properties,
            default,
            support,
            connects,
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
    if !reader.0.is_empty() {
        return Err(SnapshotError::TrailingBytes(reader.0.len()));
    }
    let registry = if types.is_empty() && rows.is_empty() {
        BlockRegistry::new(defs)?
    } else {
        BlockRegistry::with_states(defs, types, rows)?
    };
    if encode_preimage(&registry) != preimage {
        return Err(SnapshotError::NonCanonical);
    }
    Ok(registry)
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
