//! Chunks in the world database (`reports/Chunk persistence S4b.md`, step S4b-1): the row key
//! ([`ChunkKey`]) and the stored bytes ([`ChunkBlob`], [`ChunkCodec`]) of the `chunk` and
//! `chunk_edits` tables (migration `20261210180000_chunks`), and the tick's chunk rows
//! ([`JournalEdit`], [`Checkpoint`]) that a [`crate::TickBatch`] commits
//! (`Request::CommitTick`, step S4b-2). Reads are in `writer/load.rs` (step S4b-3).

mod batch;
mod blob;
mod key;
mod sky;

pub use batch::{Checkpoint, JournalEdit, SavedChunk};
pub use blob::{ChunkBlob, ChunkCodec};
pub use key::ChunkKey;
pub(crate) use sky::{MASK_BYTES, column_from, mask_from_db, mask_to_db};
pub use sky::{SkyRow, SkyWrite};

#[cfg(test)]
mod tests;
