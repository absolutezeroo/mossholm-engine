//! What the blocks that work alone are at (ADR 0092, migration `20261227230000_block_work`): one row a
//! cell. Written by a tick ([`WorkWrite`] in [`crate::TickBatch`]) with the item operations of the same
//! work, read with their chunk ([`crate::StoredChunk::work`]).

use game_voxel::LocalPos;

use super::timed::time_to_db;
use crate::ChunkKey;

/// The most bytes the name of a recipe takes in a row: the table's `CHECK`.
pub const MAX_WORK_NAME_LEN: usize = 256;

/// What a block was at when the course of its work last changed.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WorkRecord {
    /// The recipe it makes, by name; empty for none.
    pub recipe: String,
    /// How far it is, in hundredths of the ticks the recipe takes.
    pub done: u64,
    /// The ticks left of what burns in it, 0 for nothing.
    pub burning: u32,
    /// The ticks what burns lasts in all.
    pub burns: u32,
    /// The world's clock when that was so.
    pub at: u64,
}

/// One change of a tick: what the cell's block is at (`Some`), or that it is at nothing (`None`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WorkWrite {
    pub chunk: ChunkKey,
    pub local: LocalPos,
    pub work: Option<WorkRecord>,
}

/// What a load reads of the work of a chunk's blocks: empty for most chunks.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StoredWork {
    /// In cell order, each cell at most once.
    pub cells: Vec<(LocalPos, WorkRecord)>,
    /// Rows this build cannot read, left out: those blocks begin again, never the chunk.
    pub unreadable: usize,
}

/// A row of the table after its cell: the recipe, how far it is, what burns, for how long, and when.
pub(crate) type WorkRow = (Option<String>, i64, i64, i64, i64);

/// The numbers of `record` as the table stores them, in the order of [`WorkRow`].
pub(crate) fn work_to_db(record: &WorkRecord) -> (i64, i64, i64, i64) {
    (
        time_to_db(record.done),
        i64::from(record.burning),
        i64::from(record.burns),
        time_to_db(record.at),
    )
}

/// A stored cell and what its block was at, untrusted: `None` past what the table's `CHECK`s allow.
pub(crate) fn work_from_db(
    local: i64,
    (recipe, done, burning, burns, at): WorkRow,
) -> Option<(LocalPos, WorkRecord)> {
    let local = LocalPos::from_index(u16::try_from(local).ok()?)?;
    let record = WorkRecord {
        recipe: recipe?,
        done: u64::try_from(done).ok()?,
        burning: u32::try_from(burning).ok()?,
        burns: u32::try_from(burns).ok()?,
        at: u64::try_from(at).ok()?,
    };
    Some((local, record))
}
