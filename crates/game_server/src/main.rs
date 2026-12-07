//! Headless, authoritative game server (Bevy without rendering, fixed-step loop).
//!
//! It validates every client intent against its own state; see `crates/game_server/AGENTS.md`.

// Placeholders: remove once the crate actually uses these dependencies.
use game_net as _;
use game_persistence as _;
use game_protocol as _;
use game_sim as _;
use game_voxel as _;

fn main() {}
