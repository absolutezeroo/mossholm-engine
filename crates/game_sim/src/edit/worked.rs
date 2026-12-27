//! What a player holds makes of the block it presses (ADR 0041, amendment of 2026-12-27): the packs' `worked`
//! rules, read the same by the client that predicts the press and by the server that decides it.

use game_content::recipes::{InHand, Work, WorkedTable};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry, Face};

use crate::VoxelWorld;

/// Who makes an edit, as its rules read it.
#[derive(Clone, Copy, Debug)]
pub struct Actor<'a> {
    /// Its box: a swing opens away from it.
    pub body: &'a Aabb,
    /// What it uses, and what that works. `None`: an empty hand, or nothing it may use now.
    pub hand: Option<(&'a WorkedTable, InHand)>,
}

/// The rule that a press of `hand` on the `face` of the block in `pos` follows, and the state it makes of the
/// block. `None` where the block answers a press by itself, which goes first; in a mixed cell; and where no rule
/// fits. Whether a player is in the way is the edit's to say.
#[must_use]
pub fn worked_by<'a>(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    face: Face,
    (table, hand): (&'a WorkedTable, InHand),
) -> Option<(&'a Work, BlockId)> {
    let cell = world.cell(pos)?;
    let block = cell.first;
    if cell.is_mixed()
        || registry.swung(block, false).is_some()
        || registry.pressed(block, face).is_some()
    {
        return None;
    }
    let above = Face::PosY.neighbor(pos);
    // Not known is not clear: the server, which knows it, decides.
    let is_clear = !above.is_in_world()
        || (world.block(above) == Some(BlockId::AIR) && world.fluid(above) == Some(BlockId::AIR));
    table.worked(registry, block, face, hand, is_clear)
}

#[cfg(test)]
mod tests;
