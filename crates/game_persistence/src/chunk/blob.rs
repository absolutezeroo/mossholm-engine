//! [`ChunkBlob`]: a chunk's bytes as stored in `chunk.data`, with the codec that reads them.

use std::sync::Arc;

use game_protocol::ChunkPayload;
use game_voxel::{
    ChunkStorage,
    chunk::{CHUNK_FORMAT_VERSION, MAX_COMPRESSED_CHUNK_LEN, MAX_ENCODED_CHUNK_LEN},
};

use crate::DbError;

const TABLE: &str = "chunk";

/// `chunk.codec`: how `chunk.data` was written. The numbers are stored in every world: never
/// renumber a variant. 2 is reserved for zstd with a trained dictionary (`chunk.dict_id`,
/// `reports/Chunk persistence S4b.md`, decision 1: not before a bench shows its gain).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ChunkCodec {
    /// `ChunkStorage::encode` bytes as they are: uniform chunks, whose few bytes a zstd frame
    /// would only make longer (the wire sends them as `ChunkPayload::Uniform`).
    Raw,
    /// `ChunkStorage::encode_compressed` (zstd level 1): the very bytes of the wire's
    /// `ChunkPayload::Encoded` (protocol v8), so a save never compresses again.
    Zstd,
}

impl ChunkCodec {
    /// Its value in `chunk.codec`.
    pub(crate) const fn to_db(self) -> i64 {
        match self {
            Self::Raw => 0,
            Self::Zstd => 1,
        }
    }

    /// Largest `chunk.data` this codec writes.
    pub(crate) const fn max_len(self) -> usize {
        match self {
            Self::Raw => MAX_ENCODED_CHUNK_LEN,
            Self::Zstd => MAX_COMPRESSED_CHUNK_LEN,
        }
    }

    fn from_db(raw: i64) -> Result<Self, DbError> {
        match raw {
            0 => Ok(Self::Raw),
            1 => Ok(Self::Zstd),
            _ => Err(DbError::corrupt(
                TABLE,
                format!("unsupported chunk codec {raw}"),
            )),
        }
    }
}

/// A chunk's bytes at one revision, as `chunk.data` holds them, shared (`Arc`) between the
/// tick that hands them to the writer and the writer that saves them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChunkBlob {
    codec: ChunkCodec,
    bytes: Arc<[u8]>,
}

impl ChunkBlob {
    /// The blob of what the wire sends for that revision: the zstd bytes as they are, or the
    /// raw encoding of a uniform chunk. No chunk is encoded twice. `None` for bytes the
    /// `chunk` table refuses (empty, or longer than the codec writes), which
    /// `encode_compressed` never produces: saving them would fail the tick's whole
    /// transaction, so the caller treats `None` as a bug in the chunk, not as a save.
    #[must_use]
    pub fn from_payload(payload: &ChunkPayload) -> Option<Self> {
        let blob = match payload {
            ChunkPayload::Uniform(block) => Self {
                codec: ChunkCodec::Raw,
                bytes: ChunkStorage::Uniform(*block).encode().into(),
            },
            ChunkPayload::Encoded(encoded) => Self {
                codec: ChunkCodec::Zstd,
                bytes: encoded.as_bytes().into(),
            },
        };
        (!blob.bytes.is_empty() && blob.bytes.len() <= blob.codec.max_len()).then_some(blob)
    }

    /// A row's `format`, `codec`, `dict_id` and `data`, untrusted: a format, codec or
    /// dictionary this build cannot read, or bytes longer than the codec ever writes, is
    /// [`DbError::Corrupt`] (the chunk is quarantined, never regenerated over).
    pub(crate) fn from_db(
        format: i64,
        codec: i64,
        dict_id: Option<i64>,
        bytes: Vec<u8>,
    ) -> Result<Self, DbError> {
        if format != i64::from(CHUNK_FORMAT_VERSION) {
            return Err(DbError::corrupt(
                TABLE,
                format!("chunk format {format}, this build reads {CHUNK_FORMAT_VERSION}"),
            ));
        }
        let codec = ChunkCodec::from_db(codec)?;
        if let Some(dict_id) = dict_id {
            return Err(DbError::corrupt(
                TABLE,
                format!("chunk dictionary {dict_id} without a dictionary codec"),
            ));
        }
        if bytes.is_empty() || bytes.len() > codec.max_len() {
            return Err(DbError::corrupt(
                TABLE,
                format!(
                    "{} bytes of chunk data for {codec:?} (at most {})",
                    bytes.len(),
                    codec.max_len()
                ),
            ));
        }
        Ok(Self {
            codec,
            bytes: bytes.into(),
        })
    }

    pub const fn codec(&self) -> ChunkCodec {
        self.codec
    }

    /// `chunk.format`: the encoding version inside the bytes ([`CHUNK_FORMAT_VERSION`]).
    pub const fn format(&self) -> u8 {
        CHUNK_FORMAT_VERSION
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The chunk, decoded and validated like a chunk from the network: decompression bounded
    /// by `MAX_ENCODED_CHUNK_LEN`, then `ChunkStorage::decode`. Block ids are not checked
    /// against a registry here (the caller does, with the world's).
    pub fn decode(&self) -> Result<ChunkStorage, DbError> {
        match self.codec {
            ChunkCodec::Raw => ChunkStorage::decode(&self.bytes),
            ChunkCodec::Zstd => ChunkStorage::decode_compressed(&self.bytes),
        }
        .map_err(|error| DbError::corrupt(TABLE, format!("undecodable chunk data: {error}")))
    }
}
