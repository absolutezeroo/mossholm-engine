//! Who else is asked what a block gives, once it is drawn and before it is made: the mods' scripts, which may add to
//! it and take away from it.

use std::sync::Arc;

use bevy::prelude::*;
use game_content::blocks::Way;
use game_protocol::PlayerId;
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, ItemTypeId};

use super::super::super::Inventory;
use crate::loot::Drawn;

/// A block that went and gives.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Giving<'a> {
    pub at: BlockPos,
    /// As it last stood.
    pub block: BlockId,
    pub way: Way,
    /// Who broke it, with what it holds: nobody for a block that went by itself, or once they left.
    pub breaker: Option<(PlayerId, &'a Inventory)>,
    /// What did the work.
    pub tool: Option<ItemTypeId>,
    /// What mods kept on the block.
    pub data: Option<&'a Arc<[u8]>>,
}

/// New items that a mod adds to what something gives, with what it keeps on them or shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Carrying {
    pub item: ItemTypeId,
    pub count: u32,
    /// As a stack carries it.
    pub data: Arc<[u8]>,
}

pub(crate) trait ChangesGives: Send + Sync {
    /// Changes `drawn`, all that the block of `giving` gives, and says what it gives beside, with data. `world` is as
    /// it stands, to be read: it is given back as it was.
    fn change_gives(
        &mut self,
        world: &mut VoxelWorld,
        giving: &Giving<'_>,
        drawn: &mut Drawn,
    ) -> Vec<Carrying>;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct GivesJudge(pub Option<Box<dyn ChangesGives>>);
