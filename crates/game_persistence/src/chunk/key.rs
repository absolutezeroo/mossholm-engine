//! [`ChunkKey`]: a chunk's row key, its position packed into one non-negative integer.

use game_voxel::ChunkPos;

use crate::DbError;

/// Bits per axis. 21 bits hold ±2^20 chunks, far past the world bound (±1,024 chunks
/// horizontally, ±16 vertically), so a larger world never needs new keys; and
/// `3 × 21 = 63` bits keep every key non-negative.
const AXIS_BITS: u32 = 21;
const AXIS_MASK: i64 = (1 << AXIS_BITS) - 1;
/// Offset-binary: `coordinate + OFFSET` is never negative. SQLite stores a negative integer
/// in 8 bytes whatever its size, and keeps rows in key order.
const OFFSET: i64 = 1 << (AXIS_BITS - 1);
const X_SHIFT: u32 = 2 * AXIS_BITS;
const Z_SHIFT: u32 = AXIS_BITS;
const Y_SHIFT: u32 = 0;

/// The `chunk.key` and `chunk_edits.chunk` of a chunk (`INTEGER PRIMARY KEY`, the table's
/// rowid): `x`, then `z`, then `y`, each offset by 2^20 and 21 bits wide, so the rows of a
/// column of chunks and of neighbouring columns sit close together in the file. Only chunks
/// inside the world ([`ChunkPos::is_in_world`]) have a key: nothing outside it is ever saved.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ChunkKey(i64);

impl ChunkKey {
    /// `None` outside the world.
    pub const fn of(pos: ChunkPos) -> Option<Self> {
        if !pos.is_in_world() {
            return None;
        }
        // In the world, every coordinate is within ±2^20: each field fits its 21 bits.
        Some(Self(
            (field(pos.x) << X_SHIFT) | (field(pos.z) << Z_SHIFT) | (field(pos.y) << Y_SHIFT),
        ))
    }

    /// A key read from the database, which is untrusted: it must be exactly the key of a
    /// chunk inside the world, else [`DbError::Corrupt`].
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the key walk uses `from_raw` (a damaged row is skipped, not an error): \
                      kept and tested for the first read that must refuse"
        )
    )]
    pub(crate) fn from_db(table: &'static str, raw: i64) -> Result<Self, DbError> {
        Self::from_raw(raw).ok_or_else(|| {
            DbError::corrupt(
                table,
                format!("chunk key {raw} is not a chunk of the world"),
            )
        })
    }

    /// The key whose stored value ([`ChunkKey::get`]) is `raw`, if it is exactly the key of a
    /// chunk inside the world (a value the caller kept, such as a removal's cursor).
    pub fn from_raw(raw: i64) -> Option<Self> {
        Self::of(unpack(raw)).filter(|key| key.0 == raw)
    }

    /// The value stored in the database.
    pub const fn get(self) -> i64 {
        self.0
    }

    /// The chunk's position.
    pub const fn pos(self) -> ChunkPos {
        unpack(self.0)
    }
}

const fn field(coordinate: i32) -> i64 {
    (coordinate as i64 + OFFSET) & AXIS_MASK
}

/// The position whose fields `raw` holds (any `raw`: [`ChunkKey::from_db`] checks it).
const fn unpack(raw: i64) -> ChunkPos {
    ChunkPos::new(axis(raw, X_SHIFT), axis(raw, Y_SHIFT), axis(raw, Z_SHIFT))
}

const fn axis(raw: i64, shift: u32) -> i32 {
    // Each field is 21 bits, so `field - OFFSET` is within ±2^20 and fits an `i32`.
    (((raw >> shift) & AXIS_MASK) - OFFSET) as i32
}
