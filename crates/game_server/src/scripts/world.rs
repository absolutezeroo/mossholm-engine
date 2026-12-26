//! The world as a script reads it: lent to the runtime for the length of a tick's calls, as it
//! asks to own what it is given.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_script::ScriptWorld;
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, BlockRegistry};

/// A player as scripts see it.
pub(super) struct Seen {
    /// The cell its feet are in.
    pub feet: (i32, i32, i32),
    /// The type of the item in its selected slot.
    pub held: Option<String>,
}

pub(super) struct Looked {
    /// The server's world itself, moved here and moved back.
    pub world: VoxelWorld,
    pub blocks: Arc<BlockRegistry>,
    /// The players in the world, by id.
    pub players: BTreeMap<u32, Seen>,
}

impl ScriptWorld for Looked {
    fn block(&self, (x, y, z): (i32, i32, i32)) -> Option<String> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        self.blocks.name(cell.first).map(str::to_owned)
    }

    fn position(&self, player: u32) -> Option<(i32, i32, i32)> {
        self.players.get(&player).map(|seen| seen.feet)
    }

    fn held(&self, player: u32) -> Option<String> {
        self.players.get(&player)?.held.clone()
    }
}
