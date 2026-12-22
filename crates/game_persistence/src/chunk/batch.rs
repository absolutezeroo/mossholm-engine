//! What one server tick saves of its chunks (the chunk part of `crate::TickBatch`, ADR 0006
//! amendment of 2026-12-10 "chunk persistence design"), and what the writer reports back.

use game_voxel::{BlockId, ChunkRevision, LocalPos};

use super::{ChunkBlob, ChunkKey};

/// One block edit of the tick, journaled in `chunk_edits`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct JournalEdit {
    pub chunk: ChunkKey,
    /// The chunk's revision once this edit is applied.
    pub revision: ChunkRevision,
    pub local: LocalPos,
    pub block: BlockId,
    /// The cell's second part once the edit is applied (step M5, ADR 0036 amendment: a cell
    /// holding the halves of two blocks), air for a single block.
    pub second: BlockId,
    /// The cell's fluid once the edit is applied (ADR 0047), air for none.
    pub fluid: BlockId,
}

/// A chunk's bytes at the end of the tick: the checkpoint replaces the chunk's row and deletes
/// all of its journal rows, which those bytes already contain.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Checkpoint {
    pub chunk: ChunkKey,
    pub revision: ChunkRevision,
    pub blob: ChunkBlob,
    /// The chunk's second layer (step M5), when it holds a mixed cell.
    pub parts: Option<ChunkBlob>,
    /// The chunk's fluid layer (ADR 0047), when a cell of it holds a fluid.
    pub fluids: Option<ChunkBlob>,
}

/// A checkpoint the writer committed: the chunk and the exact revision now on disk (for
/// information: the tick confirms its saves by request id, `TickCommitted`'s; revisions wrap,
/// never compare them by order).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SavedChunk {
    pub chunk: ChunkKey,
    pub revision: ChunkRevision,
}
