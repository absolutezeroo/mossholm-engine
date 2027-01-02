//! The real server plugin and a lightyear client in one process, over the in-memory crossbeam
//! transport with manual time: one `step()` = one `TICK_DURATION` on every app, clients first
//! (same harness as `crates/game_net/tests/client_server.rs`). The world is generated on
//! demand on the server's generation threads, in real time: waits are bounded by a wall-clock
//! deadline, not a step count. A test picks the server's settings with
//! [`support::NetOptions`].
//!
//! One test binary (linking the server and lightyear once), one module per topic; the harness
//! and the helpers two topics share are in `support`.

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

mod support;

mod asked;
mod breaking;
mod chest;
mod commands;
mod craft;
mod creatures;
mod edits;
mod endings;
mod far;
mod gauges;
mod hour;
mod intents;
mod items;
mod lan;
mod lifecycle;
mod lying;
mod modes;
mod movement;
mod particles;
mod passage;
mod players;
mod pre_game;
mod realms;
mod scripts;
mod slots;
mod stall;
mod streaming;
mod weather;
