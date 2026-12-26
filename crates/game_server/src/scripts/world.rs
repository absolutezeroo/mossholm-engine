//! The world as a script reads it: lent to the runtime for the length of a tick's calls, as it
//! asks to own what it is given.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::Entity;
use game_content::blocks::ScriptParam;
use game_script::ScriptWorld;
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, BlockRegistry};

use crate::inventory::Inventory;
use crate::mechanisms::BlockScripts;

/// A player as scripts see it.
pub(super) struct Seen {
    pub entity: Entity,
    /// The cell its feet are in.
    pub feet: (i32, i32, i32),
    /// Its selected slot.
    pub slot: Option<u16>,
    /// The screen it has open, `pack:name`.
    pub screen: Option<String>,
    /// What it holds, lent for the length of the calls: `None` for a player without one.
    pub inventory: Option<Inventory>,
}

pub(super) struct Looked {
    /// The server's world itself, moved here and moved back.
    pub world: VoxelWorld,
    pub blocks: Arc<BlockRegistry>,
    /// The players in the world, by id.
    pub players: BTreeMap<u32, Seen>,
    /// Ticks the world has run for.
    pub now: u64,
    /// What blocks give scripts to read.
    pub scripted: BlockScripts,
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
        let seen = self.players.get(&player)?;
        let stack = seen.inventory.as_ref()?.get(seen.slot?)?;
        Some(stack.name.clone())
    }

    fn count(&self, player: u32, item: &str) -> u32 {
        let Some(inventory) = (self.players.get(&player)).and_then(|seen| seen.inventory.as_ref())
        else {
            return 0;
        };
        (inventory.iter())
            .filter(|(_, stack)| stack.name == item)
            .fold(0, |sum, (_, stack)| {
                sum.saturating_add(u32::from(stack.quantity.get()))
            })
    }

    fn players(&self) -> Vec<u32> {
        self.players.keys().copied().collect()
    }

    fn screen(&self, player: u32) -> Option<String> {
        self.players.get(&player)?.screen.clone()
    }

    fn params(&self, script: &str, block: &str) -> Option<ScriptParam> {
        // Events name a state, `ns:block[lit=true]`: the params are the type's.
        let block = block.split_once('[').map_or(block, |(name, _)| name);
        let scripted = self.scripted.0.get(block)?;
        (scripted.script == script).then(|| scripted.params.clone())
    }

    fn ticks(&self) -> u64 {
        self.now
    }

    fn tick_rate(&self) -> u32 {
        game_sim::TICK_HZ
    }
}
