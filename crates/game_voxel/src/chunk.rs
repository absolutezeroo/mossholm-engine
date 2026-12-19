//! What a chunk holds: paletted block storage, its validated byte encoding, the compressed
//! form of those bytes (zstd), which columns differ between two versions of a chunk, and the
//! removal of missing content from its two layers.

pub(crate) mod codec;
pub(crate) mod columns;
pub(crate) mod compression;
pub(crate) mod removal;
pub(crate) mod storage;
