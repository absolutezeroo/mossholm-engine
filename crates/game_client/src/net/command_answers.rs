//! What the server answers to the commands a player types, as the console and the controls read it.

use bevy::prelude::*;
use game_protocol::CommandOutcome;

/// A server's answer to a command, read off the server's messages by `world_sync`,
/// for the console.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct CommandReplied {
    pub request_id: u32,
    pub outcome: CommandOutcome,
}

/// A part of the server's list of the commands the player may run, read by
/// `world_sync`: `first` starts a new list.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct CommandNamesArrived {
    pub first: bool,
    pub names: Vec<String>,
}
