//! Client <-> server network protocol: message types and versioning. No codec of its own yet:
//! lightyear, registered in `game_net`, encodes and decodes these types with postcard through
//! their serde impls, and the hand-written ones bound what they read ([`EncodedChunk`]).
//!
//! Rules: see `crates/game_protocol/AGENTS.md` and `docs/adr/0004-serialization.md`.
//! This crate does not depend on Bevy and must never panic on network input.
#![warn(clippy::indexing_slicing)]

mod edit;
mod input;
mod player;
mod pre_game;
mod world;

pub use edit::{ClientIntent, Edit, EditResult, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
pub use input::MoveInput;
pub use player::PlayerId;
pub use pre_game::{
    MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN, PreGameToClient, PreGameToServer, RefusalReason,
    RegistrySnapshot, SnapshotPayload, SnapshotTooLarge, WireContentHash,
};
pub use world::{
    ChunkPayload, EncodedChunk, MAX_CHUNK_PAYLOAD_LEN, PayloadTooLarge, WorldToClient,
};

/// Protocol version exchanged during the handshake. Any wire format change (adding, removing
/// or reordering a variant or field) increments this value and adds an entry to
/// `PROTOCOL_CHANGELOG.md`. Checked by `cargo xtask protocol-check`.
pub const PROTOCOL_VERSION: u32 = 9;
