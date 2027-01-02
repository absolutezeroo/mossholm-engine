//! [`ChunkKey`] and [`ColumnKey`]: a chunk's and a chunk column's row keys, the realm and the position packed
//! into one non-negative integer.
//!
//! Each has two layouts, which never meet (ADR 0109). The main realm's is the one of the worlds made before
//! realms, and never changes. The other realms' begins with the realm's number, so that the rows of one are a
//! single range of keys.

use game_voxel::{CHUNK_SIZE, ChunkPos, WORLD_HALF_EXTENT, WORLD_MIN_Y};

use crate::{DbError, RealmId};

/// Bits per axis in the main realm. 21 bits hold ±2^20 chunks, far past the world bound (±1,024
/// chunks horizontally, ±16 vertically); and `3 × 21 = 63` bits keep every key non-negative.
const AXIS_BITS: u32 = 21;
const AXIS_MASK: i64 = (1 << AXIS_BITS) - 1;
/// Offset-binary: `coordinate + OFFSET` is never negative. SQLite stores a negative integer
/// in 8 bytes whatever its size, and keeps rows in key order.
const OFFSET: i64 = 1 << (AXIS_BITS - 1);
const X_SHIFT: u32 = 2 * AXIS_BITS;
const Z_SHIFT: u32 = AXIS_BITS;
const Y_SHIFT: u32 = 0;

/// The bits of `x` and of `z`, and those of `y`, of a chunk counted from the world's edge ([`packed`]).
const SIDE_BITS: u32 = 11;
const HEIGHT_BITS: u32 = 5;
/// The bits of a chunk of the world in [`packed`].
pub(crate) const PACKED_BITS: u32 = 2 * SIDE_BITS + HEIGHT_BITS;
const HALF: i64 = (WORLD_HALF_EXTENT / CHUNK_SIZE) as i64;
const LOWEST: i64 = (WORLD_MIN_Y / CHUNK_SIZE) as i64;

/// What a chunk key of the main realm is never under, and one of another realm never reaches: the first are from
/// 2^62 - 2^52 on, the second under 2^48.
const MAIN_FROM: i64 = 1 << 48;
/// Set in the column keys of the realms that are not the main one, whose keys are under 2^42.
const OTHER_COLUMN: i64 = 1 << 62;

/// The `chunk.key` and `chunk_edits.chunk` of a chunk (`INTEGER PRIMARY KEY`, the table's
/// rowid). In the main realm: `x`, then `z`, then `y`, each offset by 2^20 and 21 bits wide. In another: its
/// number, then 27 bits: 11 of `x`, 11 of `z`, 5 of `y`, each counted from the world's edge. Either way the rows
/// of a column of chunks and of neighbouring columns sit close together in the file, `y` lowest. Only chunks
/// inside the world ([`ChunkPos::is_in_world`]) have a key: nothing outside it is ever saved.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ChunkKey(i64);

impl ChunkKey {
    /// The key of the chunk `pos` of `realm`; `None` outside the world.
    pub const fn of(realm: RealmId, pos: ChunkPos) -> Option<Self> {
        if !pos.is_in_world() {
            return None;
        }
        // In the world, every coordinate is within ±2^20: each field fits its 21 bits.
        Some(Self(if realm.is_main() {
            (field(pos.x) << X_SHIFT) | (field(pos.z) << Z_SHIFT) | (field(pos.y) << Y_SHIFT)
        } else {
            ((realm.get() as i64) << PACKED_BITS) | packed(pos)
        }))
    }

    /// [`Self::of`] in the main realm: for whoever knows of no other.
    pub const fn main(pos: ChunkPos) -> Option<Self> {
        Self::of(RealmId::MAIN, pos)
    }

    /// A key read from the database, which is untrusted: [`Self::from_raw`], else [`DbError::Corrupt`].
    pub(crate) fn from_db(table: &'static str, raw: i64) -> Result<Self, DbError> {
        Self::from_raw(raw).ok_or_else(|| {
            DbError::corrupt(
                table,
                format!("chunk key {raw} is not a chunk of the world"),
            )
        })
    }

    /// The first and the last value that the key of a chunk of `realm` may have: what is asked of the database
    /// to read the rows of one realm and of no other. Not every value between them is a key ([`Self::from_raw`]).
    pub(crate) const fn range(realm: RealmId) -> (i64, i64) {
        if realm.is_main() {
            (MAIN_FROM, i64::MAX)
        } else {
            let first = (realm.get() as i64) << PACKED_BITS;
            (first, first | ((1 << PACKED_BITS) - 1))
        }
    }

    /// The key whose stored value ([`ChunkKey::get`]) is `raw`, if it is exactly the key of a
    /// chunk inside the world (a value the caller kept, such as a removal's cursor).
    pub fn from_raw(raw: i64) -> Option<Self> {
        let realm = RealmId::new(u32::try_from(realm_number(raw)).ok()?)?;
        Self::of(realm, unpack(raw)).filter(|key| key.0 == raw)
    }

    /// The value stored in the database.
    pub const fn get(self) -> i64 {
        self.0
    }

    /// The realm the chunk is in.
    pub const fn realm(self) -> RealmId {
        // A key is made of a realm's number, or of none for the main one.
        match RealmId::new(realm_number(self.0) as u32) {
            Some(realm) => realm,
            None => RealmId::MAIN,
        }
    }

    /// The chunk's position in its realm.
    pub const fn pos(self) -> ChunkPos {
        unpack(self.0)
    }
}

const fn field(coordinate: i32) -> i64 {
    (coordinate as i64 + OFFSET) & AXIS_MASK
}

/// The number of the realm that the chunk key `raw` names, 0 for the main one (any `raw`:
/// [`ChunkKey::from_raw`] checks it).
const fn realm_number(raw: i64) -> i64 {
    if raw >= MAIN_FROM {
        0
    } else {
        raw >> PACKED_BITS
    }
}

/// The position that the chunk key `raw` names (any `raw`: [`ChunkKey::from_raw`] checks it).
const fn unpack(raw: i64) -> ChunkPos {
    if raw >= MAIN_FROM {
        ChunkPos::new(axis(raw, X_SHIFT), axis(raw, Y_SHIFT), axis(raw, Z_SHIFT))
    } else {
        unpacked(raw)
    }
}

const fn axis(raw: i64, shift: u32) -> i32 {
    // Each field is 21 bits, so `field - OFFSET` is within ±2^20 and fits an `i32`.
    (((raw >> shift) & AXIS_MASK) - OFFSET) as i32
}

/// A chunk of the world in [`PACKED_BITS`] bits: 11 of `x`, 11 of `z`, 5 of `y`, each counted from the world's
/// edge. Of one outside the world it says nothing of use.
pub(crate) const fn packed(chunk: ChunkPos) -> i64 {
    (from_edge(chunk.x) << (SIDE_BITS + HEIGHT_BITS))
        | (from_edge(chunk.z) << HEIGHT_BITS)
        | (chunk.y as i64 - LOWEST)
}

const fn from_edge(side: i32) -> i64 {
    side as i64 + HALF
}

/// [`packed`] read back, from the lowest [`PACKED_BITS`] of `raw`: always a chunk of the world.
pub(crate) const fn unpacked(raw: i64) -> ChunkPos {
    // 11 and 5 bits, less an offset of as many: each fits an `i32`.
    ChunkPos::new(
        side(raw >> (SIDE_BITS + HEIGHT_BITS)),
        ((raw & ((1 << HEIGHT_BITS) - 1)) + LOWEST) as i32,
        side(raw >> HEIGHT_BITS),
    )
}

/// The lowest bits of `raw` as an `x` or a `z` counted from the world's edge.
const fn side(raw: i64) -> i32 {
    ((raw & ((1 << SIDE_BITS) - 1)) - HALF) as i32
}

/// The `column_surface.key` of a chunk column (ADR 0046): [`ChunkKey`] without its `y`. In the main realm, `x`
/// then `z`, each offset by 2^20 and 21 bits wide; in another, bit 62, its number, then 11 bits of `x` and 11
/// of `z`. `z` is the lowest field: the chunk columns of a realm with one `x` and `z` in `c..=d` are the
/// consecutive keys from `(x, c)` to `(x, d)`, so a rectangle of columns is one key range per `x`. Only columns
/// inside the world have a key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ColumnKey(i64);

impl ColumnKey {
    /// The chunk column `(x, z)` (in chunks) of `realm`; `None` outside the world.
    pub const fn of(realm: RealmId, x: i32, z: i32) -> Option<Self> {
        match ChunkKey::of(realm, ChunkPos::new(x, 0, z)) {
            Some(chunk) => Some(Self::of_chunk(chunk)),
            None => None,
        }
    }

    /// [`Self::of`] in the main realm: for whoever knows of no other.
    pub const fn main(x: i32, z: i32) -> Option<Self> {
        Self::of(RealmId::MAIN, x, z)
    }

    /// The column holding `chunk` (always inside the world, as the chunk is).
    pub const fn of_chunk(chunk: ChunkKey) -> Self {
        Self(if chunk.0 >= MAIN_FROM {
            chunk.0 >> Z_SHIFT
        } else {
            OTHER_COLUMN | (chunk.0 >> HEIGHT_BITS)
        })
    }

    /// A key read from the database, which is untrusted: [`Self::from_raw`], else [`DbError::Corrupt`].
    pub(crate) fn from_db(table: &'static str, raw: i64) -> Result<Self, DbError> {
        Self::from_raw(raw).ok_or_else(|| {
            DbError::corrupt(
                table,
                format!("column key {raw} is not a chunk column of the world"),
            )
        })
    }

    /// What [`ChunkKey::range`] is to chunks. Those of the main realm begin under any value one holds, so that a
    /// damaged one is found with them.
    pub(crate) const fn range(realm: RealmId) -> (i64, i64) {
        if realm.is_main() {
            (i64::MIN, OTHER_COLUMN - 1)
        } else {
            let (first, last) = ChunkKey::range(realm);
            (
                OTHER_COLUMN | (first >> HEIGHT_BITS),
                OTHER_COLUMN | (last >> HEIGHT_BITS),
            )
        }
    }

    /// The key whose stored value ([`ColumnKey::get`]) is `raw`, if it is exactly the key of a
    /// chunk column inside the world.
    pub fn from_raw(raw: i64) -> Option<Self> {
        let chunk = ChunkKey::from_raw(a_chunk_of(raw)?)?;
        Some(Self::of_chunk(chunk)).filter(|key| key.0 == raw)
    }

    /// The value stored in the database.
    pub const fn get(self) -> i64 {
        self.0
    }

    /// The realm the column is in.
    pub const fn realm(self) -> RealmId {
        self.chunk().realm()
    }

    /// The column's `x`, in chunks.
    pub const fn x(self) -> i32 {
        self.chunk().pos().x
    }

    /// The column's `z`, in chunks.
    pub const fn z(self) -> i32 {
        self.chunk().pos().z
    }

    /// One of its chunks.
    const fn chunk(self) -> ChunkKey {
        match a_chunk_of(self.0) {
            Some(raw) => ChunkKey(raw),
            // No column has such a key.
            None => ChunkKey(0),
        }
    }
}

/// The value of the key of a chunk of the column `raw`, the one at `y` 0 in the main realm and the lowest in
/// another; `None` for a value that is no column's.
const fn a_chunk_of(raw: i64) -> Option<i64> {
    if raw < 0 {
        None
    } else if raw >= OTHER_COLUMN {
        Some((raw ^ OTHER_COLUMN) << HEIGHT_BITS)
    } else {
        // Past 42 bits, the shift would lose the highest: it is not one of ours.
        match raw >> (2 * AXIS_BITS) {
            0 => Some((raw << Z_SHIFT) | field(0)),
            _ => None,
        }
    }
}
