//! A chunk's stored sky columns (ADR 0042, amendment of the open sky; migration
//! `20261220120000_chunk_sky`): [`SkyRow`], written by a tick ([`SkyWrite`] in
//! [`crate::TickBatch::sky`]) and read for a chunk column by [`crate::ChunkLoads::load_sky`].

use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, WORLD_MAX_Y, chunk::ColumnMask};

use super::ChunkKey;
use crate::DbError;

/// The bytes of one mask in the table: 32 rows of a little-endian `u32`.
pub(crate) const MASK_BYTES: usize = 128;

/// A chunk's sky columns now and when it was generated (the row exists while they differ).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkyRow {
    pub columns: ColumnMask,
    pub generated: ColumnMask,
}

/// One change of a tick: the chunk's row set (`Some`) or deleted (`None`: its columns are the
/// generated ones again).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkyWrite {
    pub chunk: ChunkKey,
    pub row: Option<SkyRow>,
}

/// `mask` as the table stores it.
pub(crate) fn mask_to_db(mask: ColumnMask) -> Vec<u8> {
    mask.rows()
        .iter()
        .flat_map(|row| row.to_le_bytes())
        .collect()
}

/// A stored mask, untrusted: exactly [`MASK_BYTES`] bytes, else `Corrupt`.
pub(crate) fn mask_from_db(bytes: &[u8]) -> Result<ColumnMask, DbError> {
    if bytes.len() != MASK_BYTES {
        return Err(DbError::corrupt(
            "chunk_sky",
            format!("a mask of {} bytes", bytes.len()),
        ));
    }
    let mut rows = [0_u32; CHUNK_SIZE as usize];
    for (row, word) in rows.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *row = u32::from_le_bytes(*word);
    }
    Ok(ColumnMask::from_rows(rows))
}

/// The keys of chunk `chunk`'s column from it up to the world's top, as an inclusive range of
/// stored values (a `ChunkKey`'s `y` is its lowest field, so they are consecutive).
pub(crate) fn column_from(chunk: ChunkKey) -> (i64, i64) {
    let pos = chunk.pos();
    let top = ChunkPos::new(pos.x, top_layer(), pos.z);
    let last = ChunkKey::of(chunk.realm(), top).map_or(chunk.get(), ChunkKey::get);
    (chunk.get(), last.max(chunk.get()))
}

/// The highest chunk layer inside the world.
fn top_layer() -> i32 {
    BlockPos::new(0, WORLD_MAX_Y - 1, 0).split().0.y
}

#[cfg(test)]
mod tests;
