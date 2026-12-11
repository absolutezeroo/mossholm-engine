//! What a chunk holds: paletted block storage, its validated byte encoding, the compressed
//! form of those bytes (zstd), and which columns differ between two versions of a chunk.

pub(crate) mod codec;
pub(crate) mod columns;
pub(crate) mod compression;
pub(crate) mod storage;
