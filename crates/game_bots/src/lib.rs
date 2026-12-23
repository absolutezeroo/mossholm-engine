//! Load-test bots (ADR 0030): headless lightyear clients that connect to the dedicated
//! server, answer its pre-game handshake, acknowledge the chunks it streams and send movement
//! inputs, so that the server does a real player's work: replication, streaming, generation,
//! saves.
//!
//! **One bot = one minimal `App`.** lightyear 0.31.0 marks two connected clients in one app
//! as an invalid topology (time sync, input sending and prediction stop), so each bot is its
//! own app ([`bot_app`]), stepped by a runner (step LT-6). A bot holds no content and no
//! world: it never decodes a chunk (it acknowledges them by count, as the server's window
//! asks), and without `Blocks` the client simulation never moves its player; the server
//! simulates every input for real. What a bot sends is decided by its [`BotInput`] (its
//! behaviour, step LT-5); what it saw is in [`BotStats`].
//!
//! Bots only connect on loopback or a private network (INV-20), with the development netcode
//! key or a key the runner is given.

pub mod behaviour;
pub mod bot;
pub mod config;
pub mod requires;
pub mod runner;
pub mod scenario;
pub mod session;

pub use bot::{
    BotInput, BotPlugin, BotStats, acks, add_bot_plugins, bot_app, connect, dev_authentication,
    is_local_address, udp_transport,
};
