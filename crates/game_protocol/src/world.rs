//! World streaming (server -> client, reliable ordered `World` channel).
//!
//! The server pushes chunks; the client never names a chunk it wants. See
//! ADR 0014 (server-pushed chunks, `World` channel) and ADR 0003 (amended).

use std::fmt;

use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, MAX_COMPRESSED_CHUNK_LEN};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::EditResult;

/// Largest accepted [`EncodedChunk`]: the largest output of `ChunkStorage::encode_compressed`
/// (65 825 bytes, zstd's worst case for a 65 538-byte `Direct` chunk). A longer payload is
/// rejected before allocating.
pub const MAX_CHUNK_PAYLOAD_LEN: usize = MAX_COMPRESSED_CHUNK_LEN;

/// Server -> client messages of the `World` channel. One reliable ordered channel carries
/// chunk data, unloads, block changes and edit acks, so the client never sees an edit before
/// its chunk, and sees the `BlockChanged` of its own edit before the edit's `EditAck`.
///
/// Wire format: postcard encodes the variant index and the field order. Append new variants
/// at the end only, and bump `PROTOCOL_VERSION`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum WorldToClient {
    /// Full content of a chunk, at `revision`. Replaces any copy the client holds.
    ///
    /// Decoding does not validate `pos` nor block ids: the receiver checks
    /// `ChunkPos::is_in_world` and resolves ids against its registry before storing.
    ChunkData {
        pos: ChunkPos,
        revision: ChunkRevision,
        payload: ChunkPayload,
        /// The chunk's second layer, when one of its cells holds two parts (step M4, ADR 0036
        /// amendment: mixed slabs): the second part of each cell, air elsewhere. Checked like
        /// `payload`.
        parts: Option<ChunkPayload>,
    },
    /// The client may forget this chunk. Idempotent: unloading an unknown chunk is not an
    /// error.
    ChunkUnload { pos: ChunkPos },
    /// Block `pos` is now `block`; its chunk is now at `revision`, which must be the client's
    /// revision of that chunk + 1 (a gap is a bug). Sent to every client holding the chunk,
    /// the editor included. Decoding does not validate `pos` nor `block` (see `ChunkData`).
    BlockChanged {
        pos: BlockPos,
        block: BlockId,
        revision: ChunkRevision,
    },
    /// The server's verdict on the client's `EditRequest` number `seq`. Acks come in request
    /// order.
    EditAck { seq: u32, result: EditResult },
    /// The horizontal radius, in chunks, the server now streams around this client's player:
    /// its last `ClientIntent::SetViewDistance` clamped and capped by the server's streaming
    /// radius (ADR 0014, amendment of 2026-12-10). Sent once per applied request, after the
    /// `ChunkUnload`s that shrinking caused. The client fits its fog to it; it never changes
    /// what the client may ask. Decoding does not validate it (any byte is a radius).
    ViewDistance { chunks: u8 },
    /// The answer to the client's `ClientIntent::Command` number `request_id` (protocol v12,
    /// ADR 0031). Replies come in request order.
    CommandReply {
        request_id: u32,
        outcome: crate::CommandOutcome,
    },
    /// The commands this client's player may run, for completion (protocol v13, step D5-10,
    /// ADR 0031 "completion, first phase": names only; the ADR's `CapabilitiesChanged`). Sent
    /// when the player spawns and whenever its rights change what it may run, as one or more
    /// parts in order on this ordered channel: a part with `first` starts a new list (it
    /// replaces the client's), the following ones append. Only for completion: the server
    /// checks every command whatever the client believes.
    CommandNames {
        first: bool,
        names: crate::CommandNamesPart,
    },
    /// Cell `pos` now holds two parts, `first` and `second` (step M4, ADR 0036 amendment: a
    /// slab of another material in a slab's empty half); its chunk is now at `revision`, as
    /// `BlockChanged`. Sent instead of `BlockChanged` when the cell written is mixed (a
    /// `BlockChanged` writes a single block, clearing a second part). Decoding validates
    /// nothing: the client resolves both ids and normalizes the pair.
    CellChanged {
        pos: BlockPos,
        first: BlockId,
        second: BlockId,
        revision: ChunkRevision,
    },
}

/// Content of a chunk on the wire.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ChunkPayload {
    /// Every block is the same (most chunks: air or stone). A few bytes, no codec.
    Uniform(BlockId),
    /// Output of `ChunkStorage::encode_compressed` (zstd over `encode`, protocol v8, ADR 0005
    /// note of 2026-12-10), to pass to `ChunkStorage::decode_compressed`, which bounds the
    /// decompressed size and validates the chunk. Bounded by [`MAX_CHUNK_PAYLOAD_LEN`]. The
    /// bytes are opaque at this layer: postcard neither compresses nor checks them.
    Encoded(EncodedChunk),
}

/// Bytes of an encoded chunk, at most [`MAX_CHUNK_PAYLOAD_LEN`] long: checked on construction
/// and before any allocation when decoding.
///
/// On the wire: varint length, then the raw bytes (postcard `bytes`, same layout as a
/// `Vec<u8>`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EncodedChunk(Vec<u8>);

impl EncodedChunk {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// An encoded chunk longer than [`MAX_CHUNK_PAYLOAD_LEN`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("encoded chunk of {len} bytes exceeds the {MAX_CHUNK_PAYLOAD_LEN}-byte limit")]
pub struct PayloadTooLarge {
    pub len: usize,
}

impl TryFrom<Vec<u8>> for EncodedChunk {
    type Error = PayloadTooLarge;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        if bytes.len() > MAX_CHUNK_PAYLOAD_LEN {
            return Err(PayloadTooLarge { len: bytes.len() });
        }
        Ok(Self(bytes))
    }
}

impl Serialize for EncodedChunk {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for EncodedChunk {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // postcard reads the length, takes that many input bytes (failing if the input is
        // shorter) and hands them to `visit_bytes` without allocating: the bound is checked
        // before the only copy.
        deserializer.deserialize_byte_buf(EncodedChunkVisitor)
    }
}

struct EncodedChunkVisitor;

impl Visitor<'_> for EncodedChunkVisitor {
    type Value = EncodedChunk;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {MAX_CHUNK_PAYLOAD_LEN} bytes of encoded chunk")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        if v.len() > MAX_CHUNK_PAYLOAD_LEN {
            return Err(E::invalid_length(v.len(), &self));
        }
        Ok(EncodedChunk(v.to_vec()))
    }
}
