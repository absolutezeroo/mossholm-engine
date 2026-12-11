//! [`TickBatch`]: what one server tick saves of its chunks, committed in one transaction
//! (ADR 0024's ordered stream, ADR 0006 amendment of 2026-12-10 "chunk persistence design").

use game_voxel::{BlockId, ChunkRevision, LocalPos};

use super::{ChunkBlob, ChunkKey};

/// One block edit of the tick, journaled in `chunk_edits`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct JournalEdit {
    pub chunk: ChunkKey,
    /// The chunk's revision once this edit is applied.
    pub revision: ChunkRevision,
    pub local: LocalPos,
    pub block: BlockId,
}

/// A chunk's bytes at the end of the tick: the checkpoint replaces the chunk's row and deletes
/// all of its journal rows, which those bytes already contain.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Checkpoint {
    pub chunk: ChunkKey,
    pub revision: ChunkRevision,
    pub blob: ChunkBlob,
}

/// What a tick saves: its block edits, in the order the server applied them, then the
/// checkpoints chosen for it, each holding the chunk's bytes at the end of the tick (every
/// edit of the tick included). One `BEGIN IMMEDIATE` transaction, so after a crash the
/// database holds every tick up to some tick, whole, and none after it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TickBatch {
    pub edits: Vec<JournalEdit>,
    pub checkpoints: Vec<Checkpoint>,
}

impl TickBatch {
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.checkpoints.is_empty()
    }
}

/// A checkpoint the writer committed: the chunk and the exact revision now on disk (for
/// information: the tick confirms its saves by request id, `TickCommitted`'s; revisions wrap,
/// never compare them by order).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SavedChunk {
    pub chunk: ChunkKey,
    pub revision: ChunkRevision,
}
