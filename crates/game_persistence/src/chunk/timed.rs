//! What a chunk's cells keep of the processes time takes them through (ADR 0053, step K16; migration
//! `20261223120000_timed_cells`): one row a cell ([`TimedRecord`]), and since when a chunk with such
//! cells has been out of the loaded world. Written by a tick ([`TimedWrite`] and [`TimedRelease`] in
//! [`crate::TickBatch`]), read with their chunk ([`crate::StoredChunk::timed`]).

use game_voxel::LocalPos;

use super::ChunkKey;

/// What a cell keeps of its process, as `game_sim` works its stage out: times in the world's clock,
/// progress in 1/1024 of a tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimedRecord {
    /// The world's clock when `progress` was what it is.
    pub anchor: u64,
    pub progress: u64,
    /// The progress it makes a tick.
    pub speed: u16,
    pub seed: u64,
}

/// One change of a tick: the cell's row set (`Some`), or deleted (`None`: its block is gone).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimedWrite {
    pub chunk: ChunkKey,
    pub local: LocalPos,
    pub record: Option<TimedRecord>,
}

/// A chunk with such cells that left the loaded world at `at`, or is back in it (`None`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimedRelease {
    pub chunk: ChunkKey,
    pub at: Option<u64>,
}

/// What a load reads of a chunk's cells: empty for a chunk that has none, which is most of them.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StoredTimed {
    /// In cell order, each cell at most once.
    pub cells: Vec<(LocalPos, TimedRecord)>,
    /// The world's clock when the chunk left the loaded world, or when the world was opened for one
    /// that was loaded as it stopped ([`crate::Request::ReleaseTimed`]). `None`: nothing says, as after
    /// the saves of this run stopped.
    pub released: Option<u64>,
    /// Rows this build cannot read, left out: what they said is lost, never the chunk.
    pub unreadable: usize,
}

/// A row of `timed_cell` without its key: `anchor`, `progress`, `speed`, `seed`.
pub(crate) type TimedRow = (i64, i64, i64, i64);

/// `record` as the table stores it. A number past what SQLite holds, which is billions of years
/// away, is written as the largest it holds.
pub(crate) fn record_to_db(record: TimedRecord) -> TimedRow {
    (
        time_to_db(record.anchor),
        time_to_db(record.progress),
        i64::from(record.speed),
        record.seed.cast_signed(),
    )
}

/// A time or a progress as the tables store it ([`record_to_db`]).
pub(crate) fn time_to_db(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// A stored cell and its record, untrusted: `None` past what the table's `CHECK`s allow.
pub(crate) fn record_from_db(
    local: i64,
    (anchor, progress, speed, seed): TimedRow,
) -> Option<(LocalPos, TimedRecord)> {
    let local = LocalPos::from_index(u16::try_from(local).ok()?)?;
    let record = TimedRecord {
        anchor: u64::try_from(anchor).ok()?,
        progress: u64::try_from(progress).ok()?,
        speed: u16::try_from(speed).ok()?,
        seed: seed.cast_unsigned(),
    };
    Some((local, record))
}

#[cfg(test)]
mod tests;
