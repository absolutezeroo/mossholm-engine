//! Chunk streaming decisions (ADR 0014, INV-18), pure and Bevy-free: the server alone picks
//! the chunks a client gets, from its validated chunk, in a cylinder with hysteresis, nearest
//! first, through a bounded in-flight window.
//!
//! - [`Interest`]: the *sent* cylinder `(R, H)`; [`Interest::drawn`] is what the client can
//!   mesh (26 neighbours loaded), [`Interest::retained`] the `(R + 2, H + 2)` unload bound.
//! - [`ClientChunks`]: per-client `Queued` / `InFlight` / `Sent` state, queue and window.
//!
//! Not wired yet: steps S2 (`ChunkAck`, `ChunkUnload`) and S3 (async pipeline) do that.

mod client_state;
mod interest;

pub use client_state::{ChunkState, ClientChunks, DEFAULT_WINDOW};
pub use interest::{HYSTERESIS, Interest, MAX_HALF_HEIGHT, MAX_RADIUS, distance_squared};
