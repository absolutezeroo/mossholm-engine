//! One changed cell, as the journal keeps it.

use game_voxel::{BlockId, BlockPos, ChunkRevision};

/// One change of a cell, an accepted edit or what a block did on its own, as it is journaled and sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditRecord {
    pub pos: BlockPos,
    /// The chunk's revision once the edit is applied.
    pub revision: ChunkRevision,
    pub block: BlockId,
    /// The cell's second part (ADR 0036 amendment: a mixed cell), air for a
    /// single block; journaled with the block.
    pub second: BlockId,
    /// The cell's fluid once the edit is applied (ADR 0047), air for none; journaled with the
    /// block.
    pub fluid: BlockId,
}
