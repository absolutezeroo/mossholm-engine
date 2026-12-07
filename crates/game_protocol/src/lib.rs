//! Client <-> server network protocol: message types, versioning, codec.
//!
//! Rules: see `crates/game_protocol/AGENTS.md` and `docs/adr/0004-serialization.md`.
//! This crate does not depend on Bevy and must never panic on network input.
#![warn(clippy::indexing_slicing)]

mod input;

pub use input::MoveInput;

// Placeholder: remove once the crate actually uses this dependency.
use game_voxel as _;

/// Protocol version exchanged during the handshake. Any wire format change (adding, removing
/// or reordering a variant or field) increments this value and adds an entry to
/// `PROTOCOL_CHANGELOG.md`. Checked by `cargo xtask protocol-check`.
pub const PROTOCOL_VERSION: u32 = 1;
