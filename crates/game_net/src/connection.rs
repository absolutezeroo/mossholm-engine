//! Connection settings shared by the server and the dev client, the log filter of the network
//! library, and the one-time calibration of the clock lightyear's links use. Not part of the
//! wire format: kept out of `protocol.rs`, which `cargo xtask protocol-check` watches as a
//! format source.

#[cfg(test)]
mod tests;

/// UDP port the server listens on and the dev client connects to by default.
pub const DEFAULT_SERVER_PORT: u16 = 5000;

/// netcode private key for local development only: the server's default, and the key the
/// client's `dev` feature hands to `Authentication::Manual`. Not a secret (both binaries know
/// it): a server reachable beyond the machine or the LAN (barrier X1, INV-20) must use connect
/// tokens signed with a real key instead.
pub const DEV_PRIVATE_KEY: [u8; 32] = [0; 32];

/// What every binary puts before its own log filter (`EnvFilter` directives): the lines of
/// lightyear a peer can cause at will, or that name someone. A directive for the same target
/// further in the filter wins (`log_filter`, `RUST_LOG`), a plain level does not.
///
/// - `lightyear_udp::endpoint` logs each new source address at `info`: an IP address (personal
///   data), and a line per address a peer forges.
/// - `lightyear_netcode` names each client's netcode id at `info` when it connects and leaves, and
///   in the errors of its `error` module (somebody already connected, a full server): an identity
///   (with the development key, all it takes to pass for that player). Our own lines say who joins,
///   by player number, and why netcode refuses somebody (`game_server::lan`).
/// - `lightyear_debug::input` is an `error` per input that corrects a simulated tick, with the
///   whole input buffer in it: a client late by a few ticks causes it every frame.
/// - `lightyear_sync::ping` is an `error` per pong nobody waits for, and one packet holds
///   hundreds of them.
///
/// The lines about a packet that cannot be read stay, each a few times a minute at most where the
/// log is ours (`game_server::log_writer`).
pub const LIGHTYEAR_LOG_FILTER: &str = concat!(
    "lightyear_udp::endpoint=warn,",
    "lightyear_netcode=warn,",
    "lightyear_netcode::error=off,",
    "lightyear_debug::input=off,",
    "lightyear_sync::ping=off",
);

/// Calibrates, once per process, the clock that lightyear's per-link bandwidth limiter reads:
/// `lightyear_transport`'s `Transport` builds a `governor` rate limiter (even with bandwidth
/// limiting off), whose default clock is `quanta`'s, which calibrates the CPU's time stamp
/// counter on first use in a busy loop of up to `quanta`'s 200 ms (`MAXIMUM_CAL_TIME_NS` in
/// `quanta` 0.12.6). Left to the first connection, that loop ran inside a server tick (a
/// 202 ms tick at the first client, every run; `research_notes/Server load testing with
/// bots/lt8_runs.md`) and inside a client's frame. Call it at start-up, before anything
/// ticks: later calls only build and drop a `Transport`.
pub fn calibrate_transport_clock() {
    drop(lightyear::prelude::Transport::default());
}
