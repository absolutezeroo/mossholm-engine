//! The far view's messages (ADR 0046): server to client on the far channel, the surface tiles
//! the server chose for the player's position, their removal, and the far view it granted.
//! The client asks only for a radius (`ClientIntent::SetFarView`) and acknowledges tiles it
//! applied (`ClientIntent::TileAck`): it never names a tile.

use std::fmt;

use game_voxel::far::{MAX_COMPRESSED_TILE_LEN, TileKey};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The largest far view radius, in chunks, a client may ask for: 128 chunks, 4 km (the
/// owner's goal, ADR 0046). A larger request is clamped down by the server.
pub const FAR_VIEW_MAX: u8 = 128;

/// The largest tile payload on the wire: a compressed tile at its worst
/// ([`MAX_COMPRESSED_TILE_LEN`]).
pub const MAX_TILE_PAYLOAD_LEN: usize = MAX_COMPRESSED_TILE_LEN;

/// Server to client, on the far channel (reliable ordered, below the world channel's
/// priority).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FarToClient {
    /// The surface tile `key` at `revision` (a newer revision replaces an older one): its
    /// encoded and compressed bytes (`game_voxel::SurfaceTile::encode_compressed`). The client
    /// decodes and checks them (block ids against its registry) before using them.
    Tile {
        key: WireTileKey,
        revision: u32,
        payload: TilePayload,
    },
    /// Tile `key` left the player's far view: the client drops it.
    TileUnload { key: WireTileKey },
    /// The far view radius the server applies, in chunks (0: none), its answer to
    /// `ClientIntent::SetFarView`.
    FarView { chunks: u8 },
    /// What comes from here on is of the realm of that [`crate::EnterRealm`] (protocol v86, ADR 0109): a tile that comes
    /// before it, once the client left the land it is of, is nothing to it. Sent once the client answered.
    EnterRealm { epoch: u32 },
}

/// A tile's key on the wire: a far view level and the tile's position in tiles of that level,
/// checked at decode (`TileKey::new`: a level from 1 to 4, inside the world), so a received key
/// is always a valid tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "RawTileKey", into = "RawTileKey")]
pub struct WireTileKey(TileKey);

impl WireTileKey {
    #[must_use]
    pub fn key(self) -> TileKey {
        self.0
    }
}

impl From<TileKey> for WireTileKey {
    fn from(key: TileKey) -> Self {
        Self(key)
    }
}

/// The layout of [`WireTileKey`]: level, then x and z (zigzag varints). A level 1 tile spans
/// 64 blocks, so the world holds 1,024 of them along an axis: `i16` is enough at every level.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct RawTileKey {
    level: u8,
    x: i16,
    z: i16,
}

/// A tile key outside the far view's levels or the world.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("tile key outside the far view's levels or the world")]
pub struct InvalidTileKey;

impl TryFrom<RawTileKey> for WireTileKey {
    type Error = InvalidTileKey;

    fn try_from(raw: RawTileKey) -> Result<Self, Self::Error> {
        TileKey::new(raw.level, i32::from(raw.x), i32::from(raw.z))
            .map(Self)
            .ok_or(InvalidTileKey)
    }
}

impl From<WireTileKey> for RawTileKey {
    fn from(key: WireTileKey) -> Self {
        // A valid key's coordinates fit `i16` (at most 1,024 tiles across the world).
        Self {
            level: key.0.level(),
            x: i16::try_from(key.0.x()).unwrap_or_default(),
            z: i16::try_from(key.0.z()).unwrap_or_default(),
        }
    }
}

/// A tile's compressed bytes, at most [`MAX_TILE_PAYLOAD_LEN`] long: checked on construction
/// and before any allocation when decoding (postcard `bytes`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TilePayload(Vec<u8>);

impl TilePayload {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// A tile payload longer than [`MAX_TILE_PAYLOAD_LEN`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("tile payload of {len} bytes exceeds the {MAX_TILE_PAYLOAD_LEN}-byte limit")]
pub struct TilePayloadTooLarge {
    pub len: usize,
}

impl TryFrom<Vec<u8>> for TilePayload {
    type Error = TilePayloadTooLarge;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        if bytes.len() > MAX_TILE_PAYLOAD_LEN {
            return Err(TilePayloadTooLarge { len: bytes.len() });
        }
        Ok(Self(bytes))
    }
}

impl Serialize for TilePayload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for TilePayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // As `EncodedChunk`: postcard hands the bytes to `visit_bytes` without allocating, so
        // the bound is checked before the only copy.
        deserializer.deserialize_byte_buf(TilePayloadVisitor)
    }
}

struct TilePayloadVisitor;

impl Visitor<'_> for TilePayloadVisitor {
    type Value = TilePayload;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {MAX_TILE_PAYLOAD_LEN} bytes of tile")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        if v.len() > MAX_TILE_PAYLOAD_LEN {
            return Err(E::invalid_length(v.len(), &self));
        }
        Ok(TilePayload(v.to_vec()))
    }

    fn visit_byte_buf<E: de::Error>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        if v.len() > MAX_TILE_PAYLOAD_LEN {
            return Err(E::invalid_length(v.len(), &self));
        }
        Ok(TilePayload(v))
    }
}
