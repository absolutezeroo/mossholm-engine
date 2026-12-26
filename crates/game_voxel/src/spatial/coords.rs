//! World, chunk and local block coordinates.
//!
//! Conversions between spaces live only in [`BlockPos::split`] and [`ChunkPos::block`]:
//! never write `/ 32` or `% 32` on a coordinate elsewhere (`-1 / 32 == 0`, `-1 % 32 == -1`).
//! The arithmetic shift `>>` rounds towards negative infinity on signed integers, so
//! `>> 5` and `& 31` are correct for negative coordinates.

use serde::{Deserialize, Serialize};

use crate::spatial::raycast::Face;

/// Edge length of a chunk, in blocks.
pub const CHUNK_SIZE: i32 = 32;
const CHUNK_SHIFT: u32 = 5;
const CHUNK_MASK: i32 = CHUNK_SIZE - 1;
/// Number of blocks in a chunk (32³).
pub const CHUNK_VOLUME: usize = (CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE) as usize;

/// Horizontal world bound: playable X and Z are in `-WORLD_HALF_EXTENT..WORLD_HALF_EXTENT`.
/// Keeps `f32` entity positions precise to ~0.004 block (ADR 0005).
pub const WORLD_HALF_EXTENT: i32 = 32_768;
/// Lowest playable Y (inclusive).
pub const WORLD_MIN_Y: i32 = -512;
/// Highest playable Y (exclusive).
pub const WORLD_MAX_Y: i32 = 512;

/// Position of a block in world space.
///
/// `Ord` is lexicographic on `(x, y, z)`; it only exists to give collections a deterministic order.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize,
)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Position of a chunk: world block position divided by [`CHUNK_SIZE`], rounded down.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize,
)]
pub struct ChunkPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Position of a block inside its chunk, stored as its storage index `x + z*32 + y*1024`.
///
/// Changing this order changes the disk and wire formats (ADR 0005).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct LocalPos(u16);

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// Splits into the containing chunk and the position inside it. Total: valid for every `i32`.
    pub const fn split(self) -> (ChunkPos, LocalPos) {
        let chunk = ChunkPos::new(
            self.x >> CHUNK_SHIFT,
            self.y >> CHUNK_SHIFT,
            self.z >> CHUNK_SHIFT,
        );
        // Masked values are in 0..32, so the casts are lossless.
        let local = LocalPos::from_xyz(
            (self.x & CHUNK_MASK) as u16,
            (self.y & CHUNK_MASK) as u16,
            (self.z & CHUNK_MASK) as u16,
        );
        (chunk, local)
    }

    pub const fn chunk(self) -> ChunkPos {
        self.split().0
    }

    pub const fn is_in_world(self) -> bool {
        -WORLD_HALF_EXTENT <= self.x
            && self.x < WORLD_HALF_EXTENT
            && -WORLD_HALF_EXTENT <= self.z
            && self.z < WORLD_HALF_EXTENT
            && WORLD_MIN_Y <= self.y
            && self.y < WORLD_MAX_Y
    }

    /// Chunks whose mesh depends on this block: its own chunk first, then every neighbour
    /// whose 34³ padded sample (faces, edges and corners, for AO) contains it.
    /// Yields 1 (interior), 2 (face), 4 (edge) or 8 (corner) chunks.
    pub fn chunks_to_remesh(self) -> impl Iterator<Item = ChunkPos> {
        fn side(local: u16) -> &'static [i32] {
            match local {
                0 => &[0, -1],
                31 => &[0, 1],
                _ => &[0],
            }
        }
        let (chunk, local) = self.split();
        let (xs, ys, zs) = (side(local.x()), side(local.y()), side(local.z()));
        // Chunk coordinates are within ±2^26, so the +-1 offsets cannot overflow.
        ys.iter().flat_map(move |&dy| {
            zs.iter()
                .flat_map(move |&dz| xs.iter().map(move |&dx| chunk.offset(dx, dy, dz)))
        })
    }
}

impl ChunkPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// The chunk `(dx, dy, dz)` chunks away. Plain `+`, like any coordinate arithmetic: it
    /// overflows only beyond ±2^31, far outside the world (check [`ChunkPos::is_in_world`] on
    /// untrusted input first).
    pub const fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.z + dz)
    }

    /// The chunk across `face` of this one.
    pub const fn adjacent(self, face: Face) -> Self {
        let [dx, dy, dz] = face.offset();
        self.offset(dx, dy, dz)
    }

    /// This chunk and its 26 neighbours (faces, edges, corners), x fastest, then z, then y:
    /// entry `(dx + 1) + (dz + 1) * 3 + (dy + 1) * 9` is the chunk `(dx, dy, dz)` away, so
    /// this chunk is entry 13. The order of [`Neighbourhood`](crate::mesher::Neighbourhood).
    pub fn neighbourhood(self) -> [Self; 27] {
        std::array::from_fn(|i| {
            // i < 27: the cast is lossless.
            let i = i as i32;
            self.offset(i % 3 - 1, i / 9 - 1, i / 3 % 3 - 1)
        })
    }

    /// Index of `other` in [`Self::neighbourhood`], `None` unless it is at most one chunk away
    /// on every axis. Read for every block of a padded sample: small enough to inline.
    #[inline]
    pub(crate) fn neighbourhood_index(self, other: Self) -> Option<usize> {
        let d = [other.x - self.x, other.y - self.y, other.z - self.z];
        if d.iter().any(|c| !(-1..=1).contains(c)) {
            return None;
        }
        let [dx, dy, dz] = d;
        // In 0..27: the cast is lossless.
        Some(((dx + 1) + (dz + 1) * 3 + (dy + 1) * 9) as usize)
    }

    /// World position of `local` in this chunk.
    ///
    /// Exact for any chunk obtained from [`BlockPos::split`]; wraps for coordinates beyond
    /// ±2^26, so check [`ChunkPos::is_in_world`] on untrusted input first.
    pub const fn block(self, local: LocalPos) -> BlockPos {
        BlockPos::new(
            (self.x << CHUNK_SHIFT) | local.x() as i32,
            (self.y << CHUNK_SHIFT) | local.y() as i32,
            (self.z << CHUNK_SHIFT) | local.z() as i32,
        )
    }

    pub const fn is_in_world(self) -> bool {
        let h = WORLD_HALF_EXTENT >> CHUNK_SHIFT;
        -h <= self.x
            && self.x < h
            && -h <= self.z
            && self.z < h
            && (WORLD_MIN_Y >> CHUNK_SHIFT) <= self.y
            && self.y < (WORLD_MAX_Y >> CHUNK_SHIFT)
    }
}

impl LocalPos {
    /// `None` if any coordinate is outside `0..32`.
    pub const fn new(x: u16, y: u16, z: u16) -> Option<Self> {
        if x < 32 && y < 32 && z < 32 {
            Some(Self::from_xyz(x, y, z))
        } else {
            None
        }
    }

    /// `None` if `index >= CHUNK_VOLUME`.
    pub const fn from_index(index: u16) -> Option<Self> {
        if (index as usize) < CHUNK_VOLUME {
            Some(Self(index))
        } else {
            None
        }
    }

    /// Every position of a chunk, in storage index order.
    pub fn all() -> impl Iterator<Item = Self> + Clone {
        // CHUNK_VOLUME = 32768 fits in u16.
        (0..CHUNK_VOLUME as u16).map(Self)
    }

    const fn from_xyz(x: u16, y: u16, z: u16) -> Self {
        Self(x | (z << 5) | (y << 10))
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    pub const fn x(self) -> u16 {
        self.0 & 31
    }

    pub const fn y(self) -> u16 {
        self.0 >> 10
    }

    pub const fn z(self) -> u16 {
        (self.0 >> 5) & 31
    }
}

impl core::fmt::Debug for LocalPos {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "LocalPos({}, {}, {})", self.x(), self.y(), self.z())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    #[test]
    fn split_handles_negative_and_border_values() {
        // (world, chunk, local) on one axis.
        let cases = [
            (-33, -2, 31),
            (-32, -1, 0),
            (-1, -1, 31),
            (0, 0, 0),
            (31, 0, 31),
            (32, 1, 0),
        ];
        for (world, chunk, local) in cases {
            let (c, l) = BlockPos::new(world, world, world).split();
            assert_eq!(c, ChunkPos::new(chunk, chunk, chunk), "world {world}");
            assert_eq!(
                (l.x(), l.y(), l.z()),
                (local, local, local),
                "world {world}"
            );
        }
    }

    #[test]
    fn index_order_is_x_then_z_then_y() {
        let index = |x, y, z| LocalPos::new(x, y, z).unwrap().index();
        assert_eq!(index(0, 0, 0), 0);
        assert_eq!(index(1, 0, 0), 1);
        assert_eq!(index(0, 0, 1), 32);
        assert_eq!(index(0, 1, 0), 1024);
        assert_eq!(index(31, 31, 31), CHUNK_VOLUME - 1);
    }

    #[test]
    fn local_pos_rejects_out_of_range() {
        assert_eq!(LocalPos::new(32, 0, 0), None);
        assert_eq!(LocalPos::new(0, 32, 0), None);
        assert_eq!(LocalPos::new(0, 0, 32), None);
        assert_eq!(LocalPos::from_index(CHUNK_VOLUME as u16), None);
    }

    #[test]
    fn all_visits_every_index_once_in_order() {
        assert!(LocalPos::all().map(LocalPos::index).eq(0..CHUNK_VOLUME));
    }

    #[test]
    fn remesh_count_is_1_face_2_edge_4_corner_8() {
        let count = |x, y, z| BlockPos::new(x, y, z).chunks_to_remesh().count();
        assert_eq!(count(5, 5, 5), 1);
        assert_eq!(count(0, 5, 5), 2);
        assert_eq!(count(-1, 5, 5), 2);
        assert_eq!(count(0, 31, 5), 4);
        assert_eq!(count(0, 0, 0), 8);
        assert_eq!(count(-1, -1, -1), 8);
    }

    #[test]
    fn world_bounds() {
        let h = WORLD_HALF_EXTENT;
        assert!(BlockPos::new(-h, WORLD_MIN_Y, h - 1).is_in_world());
        assert!(!BlockPos::new(h, 0, 0).is_in_world());
        assert!(!BlockPos::new(0, WORLD_MAX_Y, 0).is_in_world());
        assert!(!BlockPos::new(0, WORLD_MIN_Y - 1, 0).is_in_world());

        let hc = h / CHUNK_SIZE;
        assert!(ChunkPos::new(-hc, WORLD_MIN_Y / CHUNK_SIZE, hc - 1).is_in_world());
        assert!(!ChunkPos::new(hc, 0, 0).is_in_world());
        assert!(!ChunkPos::new(0, 0, -hc - 1).is_in_world());
        assert!(!ChunkPos::new(0, WORLD_MAX_Y / CHUNK_SIZE, 0).is_in_world());
        assert!(!ChunkPos::new(0, WORLD_MIN_Y / CHUNK_SIZE - 1, 0).is_in_world());
    }

    #[test]
    fn chunk_offsets_and_adjacent_chunks() {
        let c = ChunkPos::new(-1, 0, 5);
        assert_eq!(c.offset(2, -3, -6), ChunkPos::new(1, -3, -1));
        assert_eq!(c.offset(0, 0, 0), c);
        for face in [
            Face::NegX,
            Face::PosX,
            Face::NegY,
            Face::PosY,
            Face::NegZ,
            Face::PosZ,
        ] {
            // The chunk across a face holds the blocks across that face of the border blocks.
            let border = c.block(LocalPos::new(0, 0, 0).unwrap());
            let inner = c.block(LocalPos::new(31, 31, 31).unwrap());
            let block = match face {
                Face::NegX | Face::NegY | Face::NegZ => border,
                Face::PosX | Face::PosY | Face::PosZ => inner,
            };
            assert_eq!(c.adjacent(face), face.neighbor(block).chunk(), "{face:?}");
        }
    }

    #[test]
    fn neighbourhood_order_and_index_agree() {
        let c = ChunkPos::new(-1, 2, -3);
        let hood = c.neighbourhood();
        assert_eq!(hood[13], c);
        // x fastest, then z, then y.
        assert_eq!(hood[0], c.offset(-1, -1, -1));
        assert_eq!(hood[1], c.offset(0, -1, -1));
        assert_eq!(hood[3], c.offset(-1, -1, 0));
        assert_eq!(hood[9], c.offset(-1, 0, -1));
        assert_eq!(hood[26], c.offset(1, 1, 1));
        let unique: BTreeSet<ChunkPos> = hood.iter().copied().collect();
        assert_eq!(unique.len(), 27);
        for (i, &n) in hood.iter().enumerate() {
            assert_eq!(c.neighbourhood_index(n), Some(i), "{n:?}");
        }
        for far in [c.offset(2, 0, 0), c.offset(0, -2, 0), c.offset(0, 0, 2)] {
            assert_eq!(c.neighbourhood_index(far), None, "{far:?}");
        }
    }

    fn any_block() -> impl Strategy<Value = BlockPos> {
        (any::<i32>(), any::<i32>(), any::<i32>()).prop_map(|(x, y, z)| BlockPos::new(x, y, z))
    }

    fn near_origin() -> impl Strategy<Value = BlockPos> {
        let r = -100..100;
        (r.clone(), r.clone(), r).prop_map(|(x, y, z)| BlockPos::new(x, y, z))
    }

    proptest! {
        #[test]
        fn split_then_block_is_identity(pos in any_block()) {
            let (chunk, local) = pos.split();
            prop_assert_eq!(chunk.block(local), pos);
        }

        #[test]
        fn split_matches_euclidean_division(pos in any_block()) {
            let (chunk, local) = pos.split();
            prop_assert_eq!(chunk.x, pos.x.div_euclid(32));
            prop_assert_eq!(chunk.z, pos.z.div_euclid(32));
            prop_assert_eq!(i32::from(local.y()), pos.y.rem_euclid(32));
        }

        #[test]
        fn local_index_round_trips(index in 0..CHUNK_VOLUME as u16) {
            let local = LocalPos::from_index(index).unwrap();
            prop_assert_eq!(LocalPos::new(local.x(), local.y(), local.z()), Some(local));
        }

        #[test]
        fn chunk_in_world_iff_its_blocks_are(pos in near_origin().prop_map(|p| BlockPos::new(p.x * 400, p.y * 6, p.z * 400))) {
            prop_assert_eq!(pos.chunk().is_in_world(), pos.is_in_world());
        }

        /// The remesh set is exactly the chunks of the block's 3×3×3 neighbourhood:
        /// those are the blocks that read it through the padded sample.
        #[test]
        fn remesh_set_is_neighbourhood_chunks(pos in near_origin()) {
            let actual: Vec<ChunkPos> = pos.chunks_to_remesh().collect();
            let unique: BTreeSet<ChunkPos> = actual.iter().copied().collect();
            prop_assert_eq!(unique.len(), actual.len(), "duplicates in {:?}", actual);
            prop_assert_eq!(actual.first().copied(), Some(pos.chunk()));

            let mut expected = BTreeSet::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        expected.insert(BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz).chunk());
                    }
                }
            }
            prop_assert_eq!(unique, expected);
        }
    }
}
