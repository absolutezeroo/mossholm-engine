//! [`RemoteSettings`], the tunables of the local agent debug channel (feature
//! `debug_remote`, ADR 0027). Compiled in every build, so that a `client.ron` written by a
//! `debug_remote` build keeps its `remote` section when a player build reads and rewrites it;
//! only `debug_remote` builds use it.

use std::path::PathBuf;

use bevy::prelude::*;

/// Debug channel tunables (INV-22), loaded from the `remote` section of the client's
/// `client.ron` (`crate::settings`). Insert it before `remote::plugin` runs to override it
/// (the transport reads it at `Startup`). The address is not here on purpose: always
/// `127.0.0.1` (`remote::http::ADDRESS`, INV-20).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct RemoteSettings {
    /// HTTP port. Not Bevy's default 15702, so that another Bevy app with BRP on the same
    /// machine (or a tool expecting the default) does not collide with the game.
    pub port: u16,
    /// The game runs without a window and draws into an image (`remote::offscreen`, ADR 0054).
    pub offscreen: bool,
    /// The image's size, in pixels.
    pub offscreen_width: u32,
    pub offscreen_height: u32,
    /// Frames per second at most without a window: no screen paces the game then.
    pub offscreen_fps: u32,
    /// Where screenshots and telemetry files go; relative paths are against the working
    /// directory (the workspace root with `cargo run`).
    pub capture_dir: PathBuf,
    /// Telemetry sample interval when `game/telemetry` does not give one.
    pub telemetry_interval_ms: u32,
    /// Telemetry lines waiting for the writer thread; beyond, lines are dropped and counted.
    pub telemetry_queue: usize,
    /// Individual frame times kept per telemetry line (`frame_times_ms`); the interval's
    /// mean/min/max still cover every frame. Bounds a line at a long interval.
    pub telemetry_max_frame_times: usize,
    /// Events a capture keeps per thread, and journeys in all (`game/capture`): the last ones. An
    /// event takes 48 bytes, a journey about 100, and only those there are take memory.
    pub capture_events: usize,
    /// Longest `game/key` hold, in frames.
    pub max_key_frames: u32,
    /// Longest `game/key` hold given as `duration_ms`.
    pub max_key_duration_ms: u32,
    /// Keys in one `game/key` request (a chord such as F3+G is two).
    pub max_keys_per_request: usize,
    /// `game/key` requests being played at once.
    pub max_key_batches: usize,
    /// The per-session bearer token is written here at startup (owner-only on Unix). Clients
    /// read it: `-H "Authorization: Bearer $(cat target/debug-remote/token)"`.
    pub token_file: PathBuf,
    /// Largest request body accepted, in bytes.
    pub max_body_bytes: usize,
    /// How long a request waits for the game to answer (normally one frame).
    pub request_timeout_ms: u64,
    /// Socket read/write timeout, so a stalled client cannot hold the listener.
    pub socket_timeout_ms: u64,
}

impl Default for RemoteSettings {
    fn default() -> Self {
        Self {
            port: 15742,
            offscreen: false,
            offscreen_width: 1280,
            offscreen_height: 720,
            offscreen_fps: 60,
            capture_dir: PathBuf::from("target/debug-captures"),
            telemetry_interval_ms: 250,
            telemetry_queue: 64,
            // Every frame of the default 250 ms interval up to 4000 FPS (or of a 4 s interval
            // at 250 FPS); at most about 8 KiB a line.
            telemetry_max_frame_times: 1_000,
            // About two minutes at 140 frames per second, 60 events each on the main thread (its
            // scopes, and the systems long enough to be drawn): 48 MiB there, far less on the others.
            capture_events: 1_048_576,
            // 10 s at 60 FPS.
            max_key_frames: 600,
            // One minute: the default `cargo xtask fly-bench` flight.
            max_key_duration_ms: 60_000,
            max_keys_per_request: 4,
            max_key_batches: 8,
            token_file: PathBuf::from("target/debug-remote/token"),
            // Requests are small JSON objects; the largest today is a few hundred bytes.
            max_body_bytes: 64 * 1024,
            request_timeout_ms: 5_000,
            socket_timeout_ms: 2_000,
        }
    }
}
