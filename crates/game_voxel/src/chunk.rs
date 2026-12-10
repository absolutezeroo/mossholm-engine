//! What a chunk holds: paletted block storage, its validated byte encoding and the
//! compressed form of those bytes (zstd).

pub(crate) mod codec;
pub(crate) mod compression;
pub(crate) mod storage;
