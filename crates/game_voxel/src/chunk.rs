//! What a chunk holds: paletted block storage, its validated byte encoding, the compressed
//! form of those bytes (zstd), which columns differ between two versions of a chunk, the rules
//! its layers keep about fluids, the removal of missing content from its two layers, the
//! support checks it owes, and which of its faces see each other (cave culling).

pub(crate) mod codec;
pub(crate) mod columns;
pub(crate) mod compression;
pub(crate) mod connectivity;
mod fluids;
pub(crate) mod removal;
pub(crate) mod storage;
pub(crate) mod supports;

pub use codec::{CHUNK_FORMAT_VERSION, DecodeError, MAX_ENCODED_CHUNK_LEN};
pub use columns::ColumnMask;
pub use compression::{CHUNK_ZSTD_LEVEL, CompressError, MAX_COMPRESSED_CHUNK_LEN};
pub use connectivity::{FaceConnectivity, face_connectivity};
pub use fluids::{FluidLayerError, check_fluid_layers};
pub use removal::{RemovedBlocks, RemovedFluids, remove_blocks, remove_fluids};
pub use storage::Paletted;
pub use supports::{SupportNeeds, SupportScan, scan_supports};
