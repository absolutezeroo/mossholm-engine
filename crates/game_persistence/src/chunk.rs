//! Chunks in the world database (`reports/Chunk persistence S4b.md`, step S4b-1): the row key
//! ([`ChunkKey`]) and the stored bytes ([`ChunkBlob`], [`ChunkCodec`]) of the `chunk` and
//! `chunk_edits` tables (migration `20261210180000_chunks`). The requests that write and read
//! them come with steps S4b-2 and S4b-3.

mod blob;
mod key;
#[cfg(test)]
mod tests;

pub use blob::{ChunkBlob, ChunkCodec};
pub use key::ChunkKey;
