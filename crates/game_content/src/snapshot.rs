//! The registry snapshot (ADR 0012, amendment of 2026-12-12): what a server sends a client so
//! it plays with the world's block ids, and how the client checks it.
//!
//! The payload **is** the content hash's preimage ([`encode_preimage`]: the
//! [`CONTENT_HASH_VERSION`] byte, then the canonical postcard of the definitions), compressed
//! with zstd. [`build_snapshot`] makes it once at server start-up and checks its own bytes
//! with [`verify_snapshot`]. The client checks a received snapshot in a fixed order, each step
//! a typed [`SnapshotError`]: the sizes against [`MAX_SNAPSHOT_COMPRESSED_LEN`] and
//! [`MAX_SNAPSHOT_LEN`] before anything is allocated, zstd with exactly the declared length,
//! the version byte, a postcard decode with at most 65,536 entries and nothing left over, the
//! registry's own rules ([`BlockRegistry::new`]: air first, valid names of at most
//! `MAX_BLOCK_NAME_LEN` bytes, known flag bits, no duplicate), the canonical re-encoding (the
//! decoded definitions encode to exactly the received bytes, so the hash is a function of the
//! definitions), then BLAKE3 against the announced hash. Only a [`VerifiedContent`] gives the
//! registry back. [`verify_cached`] checks a cached preimage the same way, hash first.
//!
//! These bytes come from a server that may be hostile: no panic, no indexing (INV-03 extended
//! to decoders of peer data, decision D17).

#![warn(clippy::indexing_slicing)]

use std::fmt;

use game_voxel::{
    BlockDef, BlockFlags, BlockRegistry, MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN,
    RegistryError,
};
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use crate::content_hash::{CONTENT_HASH_VERSION, ContentHash, encode_preimage, hash_preimage};

/// zstd level of the snapshot. Not a tunable: the snapshot is built once per server start and
/// is a few KiB; any level decodes.
pub const SNAPSHOT_ZSTD_LEVEL: i32 = 3;

/// Most entries a preimage may list: every id a `BlockId` can address.
const MAX_BLOCKS: usize = u16::MAX as usize + 1;

/// The definitions after the version byte, as postcard lays them out: exactly what
/// [`encode_preimage`] writes by hand (a test holds them equal). Decoding caps the entry count.
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(crate) struct ContentPreimage {
    #[serde(deserialize_with = "bounded_blocks")]
    pub(crate) blocks: Vec<BlockEntry>,
}

/// One block of a [`ContentPreimage`]: its name, flag bits and map colour, in id order (the id
/// is the position).
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(crate) struct BlockEntry {
    pub(crate) name: String,
    pub(crate) flags: u8,
    pub(crate) color: [u8; 3],
}

/// Decodes the block list, refusing more than [`MAX_BLOCKS`] entries while decoding.
fn bounded_blocks<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<BlockEntry>, D::Error> {
    struct Bounded;

    impl<'de> Visitor<'de> for Bounded {
        type Value = Vec<BlockEntry>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX_BLOCKS} block entries")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            // The declared length is the server's word: never allocate from it past a page.
            let mut blocks = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));
            while let Some(entry) = seq.next_element()? {
                if blocks.len() == MAX_BLOCKS {
                    return Err(serde::de::Error::invalid_length(MAX_BLOCKS + 1, &self));
                }
                blocks.push(entry);
            }
            Ok(blocks)
        }
    }

    deserializer.deserialize_seq(Bounded)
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
    let (decoded, rest) =
        postcard::take_from_bytes::<ContentPreimage>(body).map_err(SnapshotError::Decode)?;
    if !rest.is_empty() {
        return Err(SnapshotError::TrailingBytes(rest.len()));
    }
    let defs = decoded
        .blocks
        .into_iter()
        .map(|entry| BlockDef {
            name: entry.name,
            flags: BlockFlags(entry.flags),
            color: entry.color,
        })
        .collect();
    let registry = BlockRegistry::new(defs)?;
    if encode_preimage(&registry) != preimage {
        return Err(SnapshotError::NonCanonical);
    }
    Ok(registry)
}

fn check_len(what: &'static str, len: usize, max: usize) -> Result<(), SnapshotError> {
    if len > max {
        return Err(SnapshotError::TooLarge { what, len, max });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
