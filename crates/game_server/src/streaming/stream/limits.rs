//! The streaming settings, from the server configuration, with their defaults and their ceilings.

use std::ops::RangeInclusive;

use bevy::prelude::*;

use crate::streaming::{DEFAULT_WINDOW, Interest};

/// Default bytes of chunk data a link may be sent per server tick (7.5 MiB/s at 30 Hz).
/// Server setting `streaming_bytes_per_tick`.
pub const DEFAULT_BYTES_PER_TICK: usize = 256 * 1024;
/// Code ceiling of `streaming_bytes_per_tick` (60 MiB/s at 30 Hz).
pub const MAX_BYTES_PER_TICK: usize = 2 * 1024 * 1024;
/// Default unused budget a link may save up, in bytes: the most sent in one tick after a
/// quiet spell. Server setting `streaming_burst_bytes`.
pub const DEFAULT_BURST_BYTES: usize = 2 * 1024 * 1024;
/// Code ceiling of `streaming_burst_bytes`: the 16 MiB a full window of the largest chunks
/// takes.
pub const MAX_BURST_BYTES: usize = 16 * 1024 * 1024;
/// Default excess plus dropped acks after which a link is throttled. An honest client has
/// none. Server setting `streaming_ack_abuse_threshold`.
pub const DEFAULT_ACK_ABUSE_THRESHOLD: u32 = 64;
/// Range of `streaming_ack_abuse_threshold`: an honest client has no excess ack, so any
/// threshold works, and a huge one disables throttling.
pub const ACK_ABUSE_THRESHOLD_RANGE: RangeInclusive<u32> = 1..=65_536;

/// Default server ticks between two view distance changes applied to one link: 0.5 s at
/// 30 Hz, so a player stepping through the setting sees it follow, while a client flooding
/// `SetViewDistance` makes the server rebuild its cylinder at most twice a second. Server
/// setting `view_distance_cooldown_ticks`.
pub const DEFAULT_VIEW_COOLDOWN_TICKS: u32 = 15;
/// Code ceiling of `view_distance_cooldown_ticks` (10 s at 30 Hz).
pub const MAX_VIEW_COOLDOWN_TICKS: u32 = 300;
/// Default view bonus of the send order, in percent (server setting `streaming_view_bonus`):
/// a chunk straight ahead ranks as if half as far, like the client's meshing order
/// (`MeshingSettings::view_bonus`), so the visible part of the cylinder fills about twice as
/// fast as the whole.
pub const DEFAULT_VIEW_BONUS: u8 = 50;
/// Default most layers a player's cylinder reaches down toward the ground below it (the
/// owner's choice of 2026-12-20): flying up to `streaming_half_height - 1 + 8` layers above the
/// terrain still shows it. Server setting `streaming_ground_layers`, 0 to [`MAX_BELOW`](crate::streaming::MAX_BELOW).
pub const DEFAULT_GROUND_LAYERS: i32 = 8;

/// The streaming settings, from the server configuration (`ServerConfig::streaming_limits`).
/// Each connection's [`ChunkStream`](super::ChunkStream) copies them when the client connects.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct StreamingLimits {
    pub interest: Interest,
    /// Chunks in flight per client, clamped to `1..=MAX_WINDOW`.
    pub window: usize,
    /// Byte budget added per server tick, clamped to `1..=MAX_BYTES_PER_TICK`.
    pub bytes_per_tick: usize,
    /// Most budget saved up, clamped to `1..=MAX_BURST_BYTES`.
    pub burst_bytes: usize,
    /// Excess plus dropped acks after which the link is throttled (at least 1).
    pub ack_abuse_threshold: u32,
    /// Largest radius a client's `SetViewDistance` is granted, clamped to
    /// `2..=MAX_STREAMING_RADIUS`; `None`: `interest`'s radius, the dedicated server's rule
    /// (`streaming_radius` is both the default and the cap). `interest` is always the radius
    /// of a client that never asked. The integrated server sets the code ceiling unless
    /// `streaming_radius` was set explicitly (`ServerConfig::integrated_streaming_limits`).
    pub max_view_radius: Option<i32>,
    /// Server ticks between two view distance changes applied to one link, clamped to
    /// `1..=MAX_VIEW_COOLDOWN_TICKS`. Also the ticks between two heading sector changes of
    /// the send order ([`ChunkStream::follow_heading`](super::ChunkStream::follow_heading)).
    pub view_cooldown_ticks: u32,
    /// How strongly the send order (and generation) favours the chunks ahead of the player,
    /// in percent, clamped to `0..=MAX_VIEW_BONUS`: a chunk straight ahead ranks as if
    /// `1 - bonus` times as far. 0: nearest first whatever the heading.
    pub view_bonus: u8,
    /// Most layers a player's cylinder reaches down toward the ground below it, clamped to
    /// `0..=MAX_BELOW` ([`below_for`](super::below_for); 0: never).
    pub ground_layers: i32,
}

impl Default for StreamingLimits {
    fn default() -> Self {
        Self {
            interest: Interest::DEFAULT,
            window: DEFAULT_WINDOW,
            bytes_per_tick: DEFAULT_BYTES_PER_TICK,
            burst_bytes: DEFAULT_BURST_BYTES,
            ack_abuse_threshold: DEFAULT_ACK_ABUSE_THRESHOLD,
            max_view_radius: None,
            view_cooldown_ticks: DEFAULT_VIEW_COOLDOWN_TICKS,
            view_bonus: DEFAULT_VIEW_BONUS,
            ground_layers: DEFAULT_GROUND_LAYERS,
        }
    }
}
