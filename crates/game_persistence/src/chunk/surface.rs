//! A chunk column's stored surface (ADR 0046 step L3; migration `20261221120000_column_surface`):
//! the block columns whose top an edit made differ from the generator's, as
//! [`SurfaceEntry`]s, written by a tick ([`SurfaceWrite`] in [`crate::TickBatch::surface`]) and
//! read for a rectangle of chunk columns by [`crate::ChunkLoads::load_surface`].
//!
//! The row's bytes: the entries sorted by block column, 6 bytes each, all little endian:
//! `index` `u16` (`x + 32 z` inside the chunk column, below 1024, strictly increasing),
//! `height` `i16` (the column's top block, inside the world's heights), `block` `u16` (a
//! `BlockId`; air for a column with no block left).

use game_voxel::{BlockId, CHUNK_SIZE, Top, WORLD_MAX_Y, WORLD_MIN_Y};

use super::ColumnKey;
use crate::DbError;

/// The bytes of one entry in the table.
pub(crate) const ENTRY_BYTES: usize = 6;
/// Block columns in a chunk column (32 × 32): an entry's `index` is below it.
pub const SURFACE_COLUMNS: u16 = (CHUNK_SIZE * CHUNK_SIZE) as u16;
/// The longest row: one entry per block column of the chunk column (the table's `CHECK`).
pub(crate) const MAX_SURFACE_BYTES: usize = SURFACE_COLUMNS as usize * ENTRY_BYTES;
const _: () =
    assert!(SURFACE_COLUMNS as i32 == CHUNK_SIZE * CHUNK_SIZE && MAX_SURFACE_BYTES == 6144);

/// One block column of a chunk column whose top differs from the generator's: its top block's
/// height and that block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SurfaceEntry {
    /// The block column inside its chunk column: `x + 32 z`, below [`SURFACE_COLUMNS`].
    pub index: u16,
    pub top: Top,
}

/// One change of a tick: the chunk column's entries, sorted by `index` (strictly increasing),
/// replacing its row; none deletes the row (its surface is the generator's again). Built only
/// through [`SurfaceWrite::new`], which checks the entries: a caller learns of a bad entry
/// when it records the write and can drop it, instead of sending a batch the writer refuses
/// (which would halt the saves for the run; review of L3).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SurfaceWrite {
    pub(crate) column: ColumnKey,
    pub(crate) entries: Vec<SurfaceEntry>,
}

impl SurfaceWrite {
    /// The write of `entries` for `column`, when they are what a row may hold
    /// (`check_entries`): else why not.
    pub fn new(column: ColumnKey, entries: Vec<SurfaceEntry>) -> Result<Self, String> {
        check_entries(&entries)?;
        Ok(Self { column, entries })
    }

    #[must_use]
    pub fn column(&self) -> ColumnKey {
        self.column
    }

    #[must_use]
    pub fn entries(&self) -> &[SurfaceEntry] {
        &self.entries
    }
}

/// What a row may hold, checked on a tick's writes (`InvalidBatch`) and on the bytes read back
/// (`Corrupt`): indices below [`SURFACE_COLUMNS`] and strictly increasing (so at most one entry
/// per block column, and at most [`MAX_SURFACE_BYTES`]), heights inside the world.
pub(crate) fn check_entries(entries: &[SurfaceEntry]) -> Result<(), String> {
    let mut previous: Option<u16> = None;
    for entry in entries {
        if entry.index >= SURFACE_COLUMNS {
            return Err(format!(
                "block column {} past the {SURFACE_COLUMNS} of a chunk column",
                entry.index
            ));
        }
        if let Some(previous) = previous
            && previous >= entry.index
        {
            return Err(format!(
                "block column {} after {previous}: not strictly increasing",
                entry.index
            ));
        }
        let height = i32::from(entry.top.height);
        if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&height) {
            return Err(format!(
                "block column {}: height {height} outside the world",
                entry.index
            ));
        }
        previous = Some(entry.index);
    }
    Ok(())
}

/// `entries` as the table stores them (checked by the caller: [`check_entries`]).
pub(crate) fn entries_to_db(entries: &[SurfaceEntry]) -> Vec<u8> {
    entries
        .iter()
        .flat_map(|entry| {
            let [i0, i1] = entry.index.to_le_bytes();
            let [h0, h1] = entry.top.height.to_le_bytes();
            let [b0, b1] = entry.top.block.0.to_le_bytes();
            [i0, i1, h0, h1, b0, b1]
        })
        .collect()
}

/// A stored row, untrusted: a whole number of entries, at least one and at most
/// [`MAX_SURFACE_BYTES`], each valid ([`check_entries`]), else `Corrupt`.
pub(crate) fn entries_from_db(
    column: ColumnKey,
    bytes: &[u8],
) -> Result<Vec<SurfaceEntry>, DbError> {
    let corrupt = |detail: String| {
        DbError::corrupt(
            "column_surface",
            format!("chunk column ({}, {}): {detail}", column.x(), column.z()),
        )
    };
    if bytes.is_empty()
        || !bytes.len().is_multiple_of(ENTRY_BYTES)
        || bytes.len() > MAX_SURFACE_BYTES
    {
        return Err(corrupt(format!("a row of {} bytes", bytes.len())));
    }
    let entries: Vec<SurfaceEntry> = bytes
        .as_chunks::<ENTRY_BYTES>()
        .0
        .iter()
        .map(|&[i0, i1, h0, h1, b0, b1]| SurfaceEntry {
            index: u16::from_le_bytes([i0, i1]),
            top: Top {
                height: i16::from_le_bytes([h0, h1]),
                block: BlockId(u16::from_le_bytes([b0, b1])),
            },
        })
        .collect();
    check_entries(&entries).map_err(corrupt)?;
    Ok(entries)
}

#[cfg(test)]
mod tests;
