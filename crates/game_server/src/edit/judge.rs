//! Who else is asked before a player's edit is made: the mods' scripts (ADR 0050), which may
//! refuse it. The edit rules name no script: whoever judges is given to them.

use bevy::prelude::*;
use game_protocol::PlayerId;
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos};

/// What a player is about to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Doing {
    Breaking,
    Placing,
    Using,
}

/// An edit the server's rules would take, about to be made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ask {
    pub player: PlayerId,
    pub doing: Doing,
    /// The cell aimed at, or the one a placement goes to.
    pub at: BlockPos,
    /// What would go, what would be placed, or what is used.
    pub block: BlockId,
}

pub(crate) trait Judge: Send + Sync {
    /// Whether what `ask` describes may be made. `world` is as it stands, to be read: it is
    /// given back as it was.
    fn allows(&mut self, world: &mut VoxelWorld, ask: &Ask) -> bool;
}

/// The judge of the server's edits, if it has one.
#[derive(Resource, Default)]
pub(crate) struct EditJudge(pub Option<Box<dyn Judge>>);
