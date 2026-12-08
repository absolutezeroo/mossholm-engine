//! Chunk streaming (ADR 0014, INV-18): the server alone picks the chunks a client gets, from
//! its validated chunk, in a cylinder with hysteresis, nearest first, through a bounded
//! in-flight window freed by the client's cumulative `ChunkAck`.
//!
//! - [`Interest`] (pure): the *sent* cylinder `(R, H)`; [`Interest::drawn`] is what the client
//!   can mesh (26 neighbours loaded), [`Interest::retained`] the `(R + 2, H + 2)` unload bound.
//! - [`ClientChunks`] (pure): per-client `Queued` / `InFlight` / `Sent` state, queue and window.
//! - [`ChunkStream`] (Bevy, `stream.rs`): the component wrapping it on each link, the system
//!   that recentres it on the player's chunk and sends from the `ChunkMessages` cache, and the
//!   ack counters. Settings: [`StreamingLimits`], from the server configuration
//!   (`streaming_radius`, `streaming_half_height`, `streaming_window`), bounded by the code
//!   ceilings here.
//!
//! The world is still finite (step S3 generates on demand): a wanted chunk the cache does not
//! hold is skipped.

mod client_state;
mod interest;
mod stream;

pub use client_state::{ChunkState, ClientChunks, DEFAULT_WINDOW, MAX_WINDOW};
pub use interest::{HYSTERESIS, Interest, MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS, distance_squared};
pub(crate) use stream::plugin;
pub use stream::{
    ChunkStream, DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES, DEFAULT_BYTES_PER_TICK,
    MAX_BURST_BYTES, MAX_BYTES_PER_TICK, StreamingLimits, THROTTLE_DIVISOR, message_cost,
};
