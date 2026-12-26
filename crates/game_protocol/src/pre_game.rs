//! The pre-game handshake (ADR 0012, amendments of 2026-12-07 and 2026-12-12; protocol v9): on
//! the bidirectional, reliable ordered `PreGameChannel`, before the server creates the
//! client's player. The server announces its content hash; the client requests the registry
//! snapshot, verifies it, and answers `Ready` with the hash it verified; only then does the
//! server spawn the player and stream chunks.
//!
//! Before it asks for the snapshot, a client whose files differ from the server's asks for the
//! list of those (`Announce` names its hash), then for the ones it lacks (protocol v38).
//!
//! The snapshot's bytes are opaque here: [`SnapshotPayload`] only bounds their length, before
//! any allocation, like `EncodedChunk`. Decompressing and checking them is
//! `game_content::snapshot::verify_snapshot`'s job, against the same caps (re-exported here).

use std::fmt;

mod assets;

pub use assets::{
    ASSET_PART_LEN, AssetManifestBytes, AssetPartBytes, AssetSet, BoundedBytes,
    MAX_ASSET_MANIFEST_LEN, MAX_REQUESTED_ASSETS,
};
pub use game_voxel::registry::{MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{BoundedList, BoundedText};

/// Most packs a world may play with.
pub const MAX_WORLD_PACKS: usize = 256;
/// Most bytes of a pack's id.
pub const MAX_PACK_ID_BYTES: usize = 64;

/// The ids of the packs a world plays with, the engine's among them. The receiver looks them up among
/// its own packs, and leaves those it has not.
pub type WorldPackIds = BoundedList<BoundedText<MAX_PACK_ID_BYTES>, MAX_WORLD_PACKS>;

/// A content hash on the wire: the 32 bytes of BLAKE3 (`game_content::ContentHash`, which
/// this crate cannot see; `From` conversions live with the callers). Encoded as 32 raw bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct WireContentHash(pub [u8; 32]);

/// Server -> client, `PreGameChannel`.
///
/// Wire format: postcard encodes the variant index and the field order. Append new variants
/// at the end only, and bump `PROTOCOL_VERSION`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PreGameToClient {
    /// The hash of the server's registry and the packs its world plays with, sent once when the
    /// connection is established. Neither changes while the server runs. The packs only choose which
    /// looks the client draws players with: one that brings nothing but looks shows nowhere else.
    Announce {
        content_hash: WireContentHash,
        packs: WorldPackIds,
        /// The hash of the list of the files the server sends; `None` when it sends none.
        assets: Option<WireContentHash>,
    },
    /// The registry snapshot, sent once, only in answer to `RequestSnapshot`.
    Snapshot(RegistrySnapshot),
    /// The server will not let this client play; the client disconnects itself (lightyear
    /// 0.31.0 cannot disconnect one client from the server side, #1812).
    Refused(RefusalReason),
    /// The list of the server's files, sent once, only in answer to `RequestManifest`.
    Manifest(AssetManifestBytes),
    /// The next bytes of the file at place `file` of the list, from `offset`: the files asked,
    /// in the list's order, each from its start, one part after the other. A file of no byte
    /// takes one empty part.
    AssetPart {
        file: u16,
        offset: u32,
        bytes: AssetPartBytes,
    },
}

/// Client -> server, `PreGameChannel`. All stay under one packet and are accepted at most once
/// each.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PreGameToServer {
    /// Send me the registry snapshot (the client has no verified copy of the announced hash).
    RequestSnapshot,
    /// The client verified the registry of `content_hash` and installed it: the server may
    /// create its player. A hash other than the announced one is refused.
    Ready { content_hash: WireContentHash },
    /// Send me the list of your files.
    RequestManifest,
    /// Send me these files of the list.
    RequestAssets(AssetSet),
}

/// Why the server refuses a client (`PreGameToClient::Refused`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RefusalReason {
    /// The client did not answer `Ready` within the server's pre-game timeout, or did not confirm
    /// what the server sent it for too long.
    Timeout,
    /// The client sent pre-game messages out of order or too often.
    Violation,
    /// The server is shutting down.
    Stopping,
    /// The client's `Ready` named another content hash than the announced one.
    HashMismatch,
    /// The server has no identity for this link (protocol v10: a LAN guest whose connect token
    /// names no device).
    NoIdentity,
    /// This identity already plays, or is joining, on another connection (protocol v15): also
    /// a player back before the server noticed that its last connection was lost.
    AlreadyPlaying,
    /// The world can no longer be saved, so nobody may enter it (protocol v15).
    NotSaving,
    /// The player's saved data cannot be used, or no new player can be created (protocol v15).
    PlayerUnavailable,
    /// The player's saved data took too long to load (protocol v15).
    PlayerLoadTimeout,
}

/// The registry snapshot: `game_content::snapshot::BuiltSnapshot` on the wire. `payload` is zstd over the
/// content preimage, which decompresses to exactly `decompressed_len` bytes. Decoding bounds
/// the payload's length only; the receiver checks the rest (`game_content::snapshot::verify_snapshot`,
/// which refuses `decompressed_len` past [`MAX_SNAPSHOT_LEN`] before allocating).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RegistrySnapshot {
    pub decompressed_len: u32,
    pub payload: SnapshotPayload,
}

/// The compressed bytes of a [`RegistrySnapshot`], at most [`MAX_SNAPSHOT_COMPRESSED_LEN`]
/// long: checked on construction and before any allocation when decoding.
///
/// On the wire: varint length, then the raw bytes (postcard `bytes`, the layout of a
/// `Vec<u8>`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SnapshotPayload(Vec<u8>);

impl SnapshotPayload {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// A snapshot payload longer than [`MAX_SNAPSHOT_COMPRESSED_LEN`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("snapshot payload of {len} bytes exceeds the {MAX_SNAPSHOT_COMPRESSED_LEN}-byte limit")]
pub struct SnapshotTooLarge {
    pub len: usize,
}

impl TryFrom<Vec<u8>> for SnapshotPayload {
    type Error = SnapshotTooLarge;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        if bytes.len() > MAX_SNAPSHOT_COMPRESSED_LEN {
            return Err(SnapshotTooLarge { len: bytes.len() });
        }
        Ok(Self(bytes))
    }
}

impl Serialize for SnapshotPayload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for SnapshotPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // As `EncodedChunk`: postcard hands the borrowed input bytes to `visit_bytes`, so the
        // bound is checked before the only copy.
        deserializer.deserialize_byte_buf(SnapshotPayloadVisitor)
    }
}

struct SnapshotPayloadVisitor;

impl Visitor<'_> for SnapshotPayloadVisitor {
    type Value = SnapshotPayload;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "at most {MAX_SNAPSHOT_COMPRESSED_LEN} bytes of registry snapshot"
        )
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        if v.len() > MAX_SNAPSHOT_COMPRESSED_LEN {
            return Err(E::invalid_length(v.len(), &self));
        }
        Ok(SnapshotPayload(v.to_vec()))
    }
}
