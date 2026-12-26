//! Runs mods' Luau scripts on the server (ADR 0050): the Luau VM built to Wasm
//! (`guest/mossholm.wasm`), run by wasmtime behind the contract of `wit/mossholm.wit`, one
//! instance a script, within [`Limits`]. A script hears [`Event`]s and asks [`Command`]s; this
//! crate judges none of them and touches no world: the server does.
//!
//! A [`Guest`] is compiled once; a [`ScriptHost`] on it loads scripts, queues what happened and
//! runs what a tick's budget holds.

mod bindings;
mod event;
mod host;
mod limits;
mod script;

pub use bindings::{
    BlocksBrokenEvent, BlocksPlacedEvent, BlocksUsedEvent, Command, EmotesAskedEvent, Hook,
    PlayersJoinedEvent, PlayersLeftEvent, Pos,
};
pub use event::Event;
pub use host::{Failure, Guest, LoadError, ScriptHost, Tick};
pub use limits::Limits;
pub use script::ScriptWorld;

#[cfg(test)]
mod tests;
