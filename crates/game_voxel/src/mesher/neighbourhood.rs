//! A chunk and the 26 around it, as a mesher samples them.

use std::borrow::Borrow;

use crate::BlockId;
use crate::chunk::storage::ChunkStorage;
use crate::spatial::coords::{BlockPos, ChunkPos};

/// A chunk and its 26 neighbours: what [`PaddedChunk::from_neighbourhood`](super::PaddedChunk::from_neighbourhood) reads. `C` is how
/// each chunk is held: shared (`Arc<ChunkStorage>`, a snapshot the world keeps unchanged by
/// copying a chunk on edit), so a mesh task can sample it off the main thread (34³ block
/// reads per chunk are too slow to do there) for the cost of 27 reference counts; owned
/// (`ChunkStorage`, the default); or borrowed (`&ChunkStorage`) by work that ends before the
/// world changes, such as a scoped task. A missing neighbour reads as air.
pub struct Neighbourhood<C = ChunkStorage> {
    pub(super) center: ChunkPos,
    /// In the order of [`ChunkPos::neighbourhood`] of `center`.
    pub(super) chunks: [Option<C>; 27],
}

impl<C: Borrow<ChunkStorage>> Neighbourhood<C> {
    /// Takes `center` and its 26 neighbours from `chunk_at`, called in
    /// [`ChunkPos::neighbourhood`] order.
    pub fn collect(center: ChunkPos, chunk_at: impl FnMut(ChunkPos) -> Option<C>) -> Self {
        Self {
            center,
            chunks: center.neighbourhood().map(chunk_at),
        }
    }

    /// The chunk the neighbourhood is centred on.
    pub fn center(&self) -> ChunkPos {
        self.center
    }

    /// Chunk `pos` of the neighbourhood, if held.
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkStorage> {
        let index = self.center.neighbourhood_index(pos)?;
        self.chunks
            .get(index)
            .and_then(Option::as_ref)
            .map(<C as Borrow<ChunkStorage>>::borrow)
    }

    /// The same chunks, borrowed: what [`PaddedChunk::from_neighbourhood`](super::PaddedChunk::from_neighbourhood) takes.
    pub fn borrowed(&self) -> Neighbourhood<&ChunkStorage> {
        Neighbourhood {
            center: self.center,
            chunks: self
                .chunks
                .each_ref()
                .map(|chunk| chunk.as_ref().map(<C as Borrow<ChunkStorage>>::borrow)),
        }
    }

    /// Block at `pos`; air outside the 27 chunks or in a missing one.
    pub fn block(&self, pos: BlockPos) -> BlockId {
        let (chunk, local) = pos.split();
        let Some(index) = self.center.neighbourhood_index(chunk) else {
            return BlockId::AIR;
        };
        self.chunks
            .get(index)
            .and_then(Option::as_ref)
            .map_or(BlockId::AIR, |c| {
                <C as Borrow<ChunkStorage>>::borrow(c).get(local)
            })
    }
}
