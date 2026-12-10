//! Paletted chunk storage (ADR 0005).
//!
//! `set` only grows the representation (Uniform -> Paletted 1/2/4/8 bits -> Direct).
//! [`ChunkStorage::compact`] shrinks it back; callers run it before saving or sending,
//! never on every edit.

use serde::{Deserialize, Serialize};

use crate::spatial::coords::{CHUNK_VOLUME, LocalPos};

/// Block type in the global registry. `0` is air.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize,
)]
pub struct BlockId(pub u16);

impl BlockId {
    pub const AIR: Self = Self(0);
}

/// Version of a chunk's content, incremented on every block change (ADR 0005). The server
/// caches encoded bytes per `(ChunkPos, ChunkRevision)`; the client checks that the revisions
/// it receives for a chunk follow each other.
///
/// Wraps after 2^32 edits of one chunk: compare with `wrapping_sub`, not `<`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct ChunkRevision(pub u32);

/// Above this many distinct blocks, a chunk is stored [`ChunkStorage::Direct`].
pub(crate) const MAX_PALETTE: usize = 256;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ChunkStorage {
    /// Every block of the chunk is the same.
    Uniform(BlockId),
    /// Up to 256 distinct blocks, each voxel stores a 1/2/4/8-bit palette index.
    Paletted(Paletted),
    /// More than 256 distinct blocks.
    Direct(Box<[BlockId; CHUNK_VOLUME]>),
}

/// Palette plus bit-packed indices. Fields are private so `bits` always matches the palette
/// size and `data` always holds exactly [`CHUNK_VOLUME`] indices.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Paletted {
    pub(crate) palette: Vec<BlockId>,
    /// 1, 2, 4 or 8: a power of two, so an index never straddles two `u64` words.
    pub(crate) bits: u8,
    pub(crate) data: Vec<u64>,
}

impl Default for ChunkStorage {
    fn default() -> Self {
        Self::Uniform(BlockId::AIR)
    }
}

impl ChunkStorage {
    /// Every block the chunk can hold, when that is cheaper than reading its voxels: the one
    /// block of a uniform chunk, the palette of a paletted one (unused entries included, so
    /// checking it is at least as strict as checking every voxel); `None` for a direct chunk,
    /// whose 32,768 voxels must be read. Lets a receiver check block ids against its registry
    /// in at most 256 reads.
    pub fn palette(&self) -> Option<&[BlockId]> {
        match self {
            Self::Uniform(block) => Some(core::slice::from_ref(block)),
            Self::Paletted(p) => Some(&p.palette),
            Self::Direct(_) => None,
        }
    }

    pub fn get(&self, pos: LocalPos) -> BlockId {
        let i = pos.index();
        match self {
            Self::Uniform(block) => *block,
            Self::Paletted(p) => p.palette[p.read(i)],
            Self::Direct(blocks) => blocks[i],
        }
    }

    /// Writes `block` at `pos` and returns the block that was there.
    pub fn set(&mut self, pos: LocalPos, block: BlockId) -> BlockId {
        let i = pos.index();
        match self {
            Self::Uniform(old) => {
                let old = *old;
                if old != block {
                    let mut p = Paletted::new(vec![old, block], |_| 0);
                    p.write(i, 1);
                    *self = Self::Paletted(p);
                }
                old
            }
            Self::Paletted(p) => {
                let old = p.palette[p.read(i)];
                if old == block {
                    return old;
                }
                // ponytail: linear search over <= 256 entries; add a reverse map if profiling asks.
                let index = match p.palette.iter().position(|&b| b == block) {
                    Some(index) => index,
                    None if p.palette.len() == MAX_PALETTE => {
                        let mut blocks = direct_from(|j| p.palette[p.read(j)]);
                        blocks[i] = block;
                        *self = Self::Direct(blocks);
                        return old;
                    }
                    None => {
                        p.palette.push(block);
                        if p.palette.len() > 1 << p.bits {
                            *p = Paletted::new(p.palette.clone(), |j| p.read(j));
                        }
                        p.palette.len() - 1
                    }
                };
                p.write(i, index);
                old
            }
            Self::Direct(blocks) => core::mem::replace(&mut blocks[i], block),
        }
    }

    /// Rebuilds the smallest representation: Uniform for one block, Paletted (sorted palette,
    /// smallest width) up to 256, Direct above. The result depends only on the chunk's
    /// blocks, not on its edit history, so equal chunks encode to equal bytes.
    pub fn compact(&mut self) {
        if let Self::Uniform(_) = self {
            return;
        }
        // ponytail: sort-based, about a millisecond per chunk; fine at save/send cadence,
        // count per palette slot instead if it shows up in profiles.
        let blocks: Vec<BlockId> = LocalPos::all().map(|p| self.get(p)).collect();
        let mut palette = blocks.clone();
        palette.sort_unstable();
        palette.dedup();
        *self = match palette[..] {
            [only] => Self::Uniform(only),
            _ if palette.len() <= MAX_PALETTE => Self::Paletted(Paletted::new(
                palette.clone(),
                // Every block of the chunk is in the palette, so the search always succeeds.
                |i| palette.binary_search(&blocks[i]).unwrap_or(0),
            )),
            // Already Direct: a Paletted chunk never holds more than 256 distinct blocks.
            _ => return,
        };
    }
}

impl Paletted {
    /// Packs `index_of(i)` for every voxel `i`, at the smallest width that fits `palette`.
    fn new(palette: Vec<BlockId>, mut index_of: impl FnMut(usize) -> usize) -> Self {
        let bits = bits_for(palette.len());
        let mut p = Self {
            palette,
            bits,
            data: vec![0; CHUNK_VOLUME * usize::from(bits) / 64],
        };
        for i in 0..CHUNK_VOLUME {
            let index = index_of(i);
            if index != 0 {
                p.write(i, index);
            }
        }
        p
    }

    pub(crate) fn read(&self, i: usize) -> usize {
        let bit = i * usize::from(self.bits);
        let mask = (1u64 << self.bits) - 1;
        // The mask keeps at most 8 bits, so the cast is lossless.
        ((self.data[bit / 64] >> (bit % 64)) & mask) as usize
    }

    pub(crate) fn write(&mut self, i: usize, index: usize) {
        let bit = i * usize::from(self.bits);
        let shift = bit % 64;
        let mask = (1u64 << self.bits) - 1;
        let word = &mut self.data[bit / 64];
        *word = (*word & !(mask << shift)) | ((index as u64 & mask) << shift);
    }
}

/// Smallest index width (1, 2, 4 or 8 bits) for a palette of `len` entries.
pub(crate) fn bits_for(len: usize) -> u8 {
    match len {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    }
}

/// Builds the array on the heap: `Box::new([..; CHUNK_VOLUME])` would first put 64 KiB on the stack.
#[expect(
    clippy::expect_used,
    reason = "the Vec has exactly CHUNK_VOLUME elements, the conversion cannot fail"
)]
pub(crate) fn direct_from(block_at: impl Fn(usize) -> BlockId) -> Box<[BlockId; CHUNK_VOLUME]> {
    let blocks: Vec<BlockId> = (0..CHUNK_VOLUME).map(block_at).collect();
    blocks
        .into_boxed_slice()
        .try_into()
        .expect("length is CHUNK_VOLUME")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(index: usize) -> LocalPos {
        LocalPos::from_index(index as u16).unwrap()
    }

    /// Fills the first `n` voxels with `n` distinct blocks `1..=n`.
    fn with_distinct(n: u16) -> ChunkStorage {
        let mut s = ChunkStorage::default();
        for b in 1..=n {
            s.set(at(usize::from(b)), BlockId(b));
        }
        s
    }

    fn layout(s: &ChunkStorage) -> &'static str {
        match s {
            ChunkStorage::Uniform(_) => "uniform",
            ChunkStorage::Paletted(p) => match p.bits {
                1 => "1 bit",
                2 => "2 bits",
                4 => "4 bits",
                8 => "8 bits",
                _ => "bad width",
            },
            ChunkStorage::Direct(_) => "direct",
        }
    }

    #[test]
    fn width_grows_with_palette() {
        // Palette size is n + 1 (air included).
        assert_eq!(layout(&with_distinct(0)), "uniform");
        assert_eq!(layout(&with_distinct(1)), "1 bit");
        assert_eq!(layout(&with_distinct(2)), "2 bits");
        assert_eq!(layout(&with_distinct(3)), "2 bits");
        assert_eq!(layout(&with_distinct(4)), "4 bits");
        assert_eq!(layout(&with_distinct(16)), "8 bits");
        assert_eq!(layout(&with_distinct(255)), "8 bits");
        assert_eq!(layout(&with_distinct(256)), "direct");
    }

    #[test]
    fn writing_the_same_block_keeps_uniform() {
        let mut s = ChunkStorage::Uniform(BlockId(3));
        assert_eq!(s.set(at(7), BlockId(3)), BlockId(3));
        assert_eq!(s, ChunkStorage::Uniform(BlockId(3)));
    }

    #[test]
    fn compact_shrinks_back_to_uniform() {
        for n in [1, 20, 300] {
            let mut s = with_distinct(n);
            for b in 1..=n {
                s.set(at(usize::from(b)), BlockId::AIR);
            }
            s.compact();
            assert_eq!(s, ChunkStorage::Uniform(BlockId::AIR), "n = {n}");
        }
    }

    #[test]
    fn compact_narrows_direct_to_paletted() {
        let mut s = with_distinct(300);
        for b in 3..=300u16 {
            s.set(at(usize::from(b)), BlockId::AIR);
        }
        s.compact();
        assert_eq!(layout(&s), "2 bits");
        assert_eq!(s.get(at(2)), BlockId(2));
    }

    /// Edits as (voxel index, block). The alphabet size picks which layouts get exercised:
    /// 2 stays at 1 bit, 16 reaches 4-8 bits, 400 usually reaches Direct.
    pub(crate) fn edits() -> impl Strategy<Value = Vec<(usize, BlockId)>> {
        prop_oneof![Just(2u16), Just(16), Just(400)].prop_flat_map(|alphabet| {
            prop::collection::vec((0..CHUNK_VOLUME, (0..alphabet).prop_map(BlockId)), 0..800)
        })
    }

    pub(crate) fn apply(edits: &[(usize, BlockId)]) -> (ChunkStorage, Vec<BlockId>) {
        let mut storage = ChunkStorage::default();
        let mut model = vec![BlockId::AIR; CHUNK_VOLUME];
        for &(i, block) in edits {
            let old = storage.set(at(i), block);
            assert_eq!(old, model[i], "set must return the previous block");
            model[i] = block;
        }
        (storage, model)
    }

    fn assert_matches(storage: &ChunkStorage, model: &[BlockId]) {
        for (i, expected) in model.iter().enumerate() {
            assert_eq!(storage.get(at(i)), *expected, "voxel {i}");
        }
    }

    proptest! {
        /// Model test: the storage reads exactly like a plain array, before and after compaction.
        #[test]
        fn behaves_like_an_array(edits in edits()) {
            let (mut storage, model) = apply(&edits);
            assert_matches(&storage, &model);
            storage.compact();
            assert_matches(&storage, &model);
        }

        /// Compaction is canonical: same blocks, same storage, whatever the edit history.
        #[test]
        fn compact_is_canonical(edits in edits()) {
            let (mut edited, model) = apply(&edits);
            let mut rebuilt = ChunkStorage::Direct(direct_from(|i| model[i]));
            edited.compact();
            rebuilt.compact();
            prop_assert_eq!(edited, rebuilt);
        }
    }
}
