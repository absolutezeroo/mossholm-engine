//! Deterministic simulation shared by the server (authority) and the client (prediction).
//!
//! Everything here runs in `FixedUpdate` through `SimPlugin`. Forbidden: wall clock,
//! unseeded RNG, `HashMap` iteration (see `crates/game_sim/clippy.toml`).

// Placeholders: remove once the crate actually uses these dependencies.
use game_protocol as _;
use game_voxel as _;
