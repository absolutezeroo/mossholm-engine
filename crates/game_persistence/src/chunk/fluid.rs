//! What the blocks that keep a fluid hold (ADR 0098, migration `20261228120000_block_fluid`): one row a
//! cell. Written by a tick ([`FluidWrite`] in [`crate::TickBatch`]) with its blocks, read with their chunk
//! ([`crate::StoredChunk::held`]).

use std::num::NonZeroU32;

use game_voxel::LocalPos;

use crate::ChunkKey;

/// The most bytes the name of a fluid takes in a row: the table's `CHECK`.
pub const MAX_FLUID_NAME_LEN: usize = 256;

/// A fluid a block keeps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluidRecord {
    /// The block it is, by name.
    pub fluid: String,
    /// How much, in thousandths of a source.
    pub amount: NonZeroU32,
}

/// One change of a tick: what the cell's block holds (`Some`), or that it is empty (`None`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluidWrite {
    pub chunk: ChunkKey,
    pub local: LocalPos,
    pub held: Option<FluidRecord>,
}

/// What a load reads of the fluids a chunk's blocks hold: empty for most chunks.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StoredFluids {
    /// In cell order, each cell at most once.
    pub cells: Vec<(LocalPos, FluidRecord)>,
    /// Rows this build cannot read, left out: those blocks are empty, never the chunk refused.
    pub unreadable: usize,
}

/// A stored cell and what its block holds, untrusted: `None` past what the table's `CHECK`s allow.
pub(crate) fn fluid_from_db(
    local: i64,
    fluid: Option<String>,
    amount: i64,
) -> Option<(LocalPos, FluidRecord)> {
    let local = LocalPos::from_index(u16::try_from(local).ok()?)?;
    let record = FluidRecord {
        fluid: fluid.filter(|name| !name.is_empty())?,
        amount: NonZeroU32::new(u32::try_from(amount).ok()?)?,
    };
    Some((local, record))
}
