//! Chunk streaming (ADR 0014, INV-18): the server alone picks the chunks a client gets, from
//! its validated chunk, in a cylinder with hysteresis, nearest first, through a bounded
//! in-flight window freed by the client's cumulative `ChunkAck`.
//!
//! - [`Interest`] (pure): the *sent* cylinder `(R, H)`; [`Interest::drawn`] is what the client
//!   can mesh (26 neighbours loaded), [`Interest::retained`] the `(R + 2, H + 2)` unload bound.
//! - [`ClientChunks`] (pure): per-client `Queued` / `InFlight` / `Sent` state, queue and window.
//!   The queue is a cursor over the cylinder's precomputed send order (`order.rs`: one sorted
//!   offset table per cylinder shape and heading sector, shared), so neither a chunk crossing
//!   nor a turn sorts or rebuilds anything. The order is nearest first, favouring the chunks
//!   ahead of the player ([`StreamingLimits::view_bonus`], [`ChunkStream::follow_heading`]).
//! - [`ChunkStream`] (Bevy, `stream.rs`): the component wrapping it on each link, and the ack
//!   counters. `sending` recentres it on the player's chunk and sends from the `ChunkMessages` cache. Settings: [`StreamingLimits`], from the server configuration
//!   (`streaming_radius`, `streaming_half_height`, `streaming_window`), bounded by the code
//!   ceilings here.
//! - [`ChunkHolders`] (Bevy, `holders.rs`): how many clients hold each chunk, kept by the streams.
//! - View distance (ADR 0014, amendment of 2026-12-10): each link's cylinder radius follows
//!   its client's `SetViewDistance` request, clamped, capped by
//!   [`StreamingLimits::max_view_radius`] and rate limited ([`ChunkStream::request_view`],
//!   [`ChunkStream::apply_view_request`]); the half-height stays the server's.
//!
//! The world is generated on demand (`crate::world`): a queued chunk the cache does
//! not hold yet is waited for ([`Availability::Pending`]), the send queue of each client tells
//! the generator what to generate next, and its retained cylinder what to keep loaded.

mod bytes;
mod client_state;
mod holders;
mod interest;
mod order;
mod stream;

pub(crate) use bytes::ChunkBytes;
#[cfg(test)]
pub(crate) use client_state::ChunkState;
pub use client_state::{Availability, ClientChunks, DEFAULT_WINDOW, GenerationScan, MAX_WINDOW};
pub use holders::ChunkHolders;
pub use interest::{
    HYSTERESIS, Interest, MAX_BELOW, MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS, distance_squared,
};
pub use order::MAX_VIEW_BONUS;
pub use stream::{
    ACK_ABUSE_THRESHOLD_RANGE, ChunkStream, DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES,
    DEFAULT_BYTES_PER_TICK, DEFAULT_GROUND_LAYERS, DEFAULT_VIEW_BONUS, DEFAULT_VIEW_COOLDOWN_TICKS,
    MAX_BURST_BYTES, MAX_BYTES_PER_TICK, MAX_VIEW_COOLDOWN_TICKS, StreamingLimits, message_cost,
};
pub(crate) use stream::{SendOrders, plugin};
