//! What mods keep on blocks (`docs/specs/mod-data.md`, migration `20261227210000_cell_data`): one
//! row a cell. Written by a tick ([`CellWrite`] in [`crate::TickBatch`]), read with their chunk
//! ([`crate::StoredChunk::data`]).

use game_voxel::LocalPos;

use crate::ChunkKey;

/// The most bytes one cell keeps: the table's `CHECK`.
pub const MAX_CELL_DATA_LEN: usize = 1 << 16;

/// One change of a tick: the cell's data set (`Some`), or deleted (`None`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CellWrite {
    pub chunk: ChunkKey,
    pub local: LocalPos,
    pub data: Option<Vec<u8>>,
}

/// What a load reads of the data of a chunk's blocks: empty for most chunks.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StoredCellData {
    /// In cell order, each cell at most once.
    pub cells: Vec<(LocalPos, Vec<u8>)>,
    /// Rows this build cannot read, left out: what they held is not used, never the chunk.
    pub unreadable: usize,
}
