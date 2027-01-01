//! Chunks in the world database (`reports/Chunk persistence S4b.md`, step S4b-1): the row key
//! ([`ChunkKey`]) and the stored bytes ([`ChunkBlob`], [`ChunkCodec`]) of the `chunk` and
//! `chunk_edits` tables (migration `20261210180000_chunks`), and the tick's chunk rows
//! ([`JournalEdit`], [`Checkpoint`]) that a [`crate::TickBatch`] commits
//! (`Request::CommitTick`). Reads are in `writer/load.rs`. Beside
//! them, two summaries stored only where an edit made them differ from the generator: a
//! chunk's sky columns (`sky.rs`) and a chunk column's surface (`surface.rs`, [`ColumnKey`]); and
//! what its cells keep of the processes time takes them through (`timed.rs`).

mod batch;
mod blob;
mod data;
mod fluid;
mod key;
mod sky;
mod surface;
mod timed;
mod work;

pub use batch::{Checkpoint, JournalEdit, SavedChunk};
pub use blob::{ChunkBlob, ChunkCodec};
pub use data::{CellWrite, MAX_CELL_DATA_LEN, StoredCellData};
pub(crate) use fluid::fluid_from_db;
pub use fluid::{FluidRecord, FluidWrite, MAX_FLUID_NAME_LEN, StoredFluids};
pub use key::{ChunkKey, ColumnKey};
pub(crate) use key::{PACKED_BITS, packed, unpacked};
pub(crate) use sky::{MASK_BYTES, column_from, mask_from_db, mask_to_db};
pub use sky::{SkyRow, SkyWrite};
pub(crate) use surface::{MAX_SURFACE_BYTES, check_entries, entries_from_db, entries_to_db};
pub use surface::{SURFACE_COLUMNS, SurfaceEntry, SurfaceWrite};
pub use timed::{StoredTimed, TimedRecord, TimedRelease, TimedWrite};
pub(crate) use timed::{TimedRow, record_from_db, record_to_db, time_to_db};
pub use work::{MAX_WORK_NAME_LEN, StoredWork, WorkRecord, WorkWrite};
pub(crate) use work::{WorkRow, work_from_db, work_to_db};

#[cfg(test)]
mod tests;
