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
    /// The bytes this storage holds on the heap (its palette and indices, or its direct
    /// array): none for a uniform chunk, such as a sea's fluid layer (ADR 0047). What memory
    /// accounting reads.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::Uniform(_) => 0,
            Self::Paletted(p) => {
                p.palette.capacity() * size_of::<BlockId>() + p.data.capacity() * size_of::<u64>()
            }
            Self::Direct(_) => size_of::<[BlockId; CHUNK_VOLUME]>(),
        }
    }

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
        *self = match self {
            Self::Uniform(_) => return,
            Self::Paletted(p) => match p.compacted() {
                Some(compacted) => compacted,
                None => return,
            },
            // Already Direct when more than 256 blocks remain.
            Self::Direct(blocks) => match Self::canonical(blocks.iter().copied()) {
                Some(compacted) => compacted,
                None => return,
            },
        };
    }

    /// The canonical storage (as [`compact`](Self::compact) leaves it) of the chunk whose
    /// voxel at `pos` is `block_at(pos)`, read twice per voxel, in index order (so it must
    /// be a pure lookup). Builds it without growing through [`set`](Self::set) (a palette
    /// search per write, a repack at each wider index) and compacting after: for a whole
    /// chunk written at once, such as a generated one.
    pub fn from_fn(block_at: impl Fn(LocalPos) -> BlockId) -> Self {
        let blocks = LocalPos::all().map(&block_at);
        Self::canonical(blocks.clone()).unwrap_or_else(|| Self::Direct(collect_direct(blocks)))
    }

    /// `Uniform` or the canonical `Paletted` form of `blocks` (all `CHUNK_VOLUME` voxels in
    /// index order, walked twice), `None` when they hold more than 256 distinct blocks (then
    /// `Direct` is canonical). Blocks seen are marked in a set over every id (8 KiB), so the
    /// palette comes out sorted without sorting 32,768 blocks; runs of one block, the common
    /// case, cost one comparison per voxel.
    fn canonical(blocks: impl Iterator<Item = BlockId> + Clone) -> Option<Self> {
        const WORDS: usize = (u16::MAX as usize + 1) / 64;
        let mut seen = [0u64; WORDS];
        let mut last = None;
        for block in blocks.clone() {
            if last != Some(block) {
                last = Some(block);
                seen[usize::from(block.0) / 64] |= 1 << (block.0 % 64);
            }
        }
        let mut palette = Vec::new();
        for (word, &bits) in seen.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                if palette.len() == MAX_PALETTE {
                    return None;
                }
                // word < 1024 and the bit < 64: the id fits in u16.
                palette.push(BlockId((word * 64) as u16 + bits.trailing_zeros() as u16));
                bits &= bits - 1;
            }
        }
        if let [only] = palette[..] {
            return Some(Self::Uniform(only));
        }
        // Every block is in the palette: the search always succeeds. Runs reuse the last slot.
        let mut cached: Option<(BlockId, usize)> = None;
        let slots = blocks.map(|block| match cached {
            Some((last, slot)) if last == block => slot,
            _ => {
                let slot = palette.binary_search(&block).unwrap_or(0);
                cached = Some((block, slot));
                slot
            }
        });
        Some(Self::Paletted(Paletted::pack(palette.clone(), slots)))
    }
}

impl Paletted {
    /// Packs `index_of(i)` for every voxel `i`, at the smallest width that fits `palette`.
    fn new(palette: Vec<BlockId>, index_of: impl FnMut(usize) -> usize) -> Self {
        Self::pack(palette, (0..CHUNK_VOLUME).map(index_of))
    }

    /// Packs `indices`, one per voxel in index order (at most `CHUNK_VOLUME` are read), at
    /// the smallest width that fits `palette`.
    fn pack(palette: Vec<BlockId>, indices: impl Iterator<Item = usize>) -> Self {
        let bits = bits_for(palette.len());
        let mut p = Self {
            palette,
            bits,
            data: vec![0; CHUNK_VOLUME * usize::from(bits) / 64],
        };
        for (i, index) in indices.take(CHUNK_VOLUME).enumerate() {
            if index != 0 {
                p.write(i, index);
            }
        }
        p
    }

    /// This chunk's canonical form ([`ChunkStorage::compact`]): the blocks its voxels use,
    /// sorted, at the smallest width, or `Uniform` for one; `None` when it is already that.
    /// Counts the use of each palette slot (one read per voxel) instead of sorting 32,768
    /// blocks, then remaps through a table of at most 256 slots. The palette never holds a
    /// block twice (`set` searches it, `decode` refuses duplicates), so one slot is one block.
    fn compacted(&self) -> Option<ChunkStorage> {
        let mut used = [false; MAX_PALETTE];
        for i in 0..CHUNK_VOLUME {
            used[self.read(i)] = true;
        }
        let mut palette: Vec<BlockId> = self
            .palette
            .iter()
            .zip(used)
            .filter_map(|(&block, used)| used.then_some(block))
            .collect();
        palette.sort_unstable();
        if let [only] = palette[..] {
            return Some(ChunkStorage::Uniform(only));
        }
        if palette == self.palette && bits_for(palette.len()) == self.bits {
            return None;
        }
        let mut remap = [0usize; MAX_PALETTE];
        for (slot, block) in self.palette.iter().enumerate() {
            // A used slot's block is in `palette`; an unused one is never read.
            remap[slot] = palette.binary_search(block).unwrap_or(0);
        }
        Some(ChunkStorage::Paletted(Paletted::new(palette, |i| {
            remap[self.read(i)]
        })))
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
pub(crate) fn direct_from(block_at: impl Fn(usize) -> BlockId) -> Box<[BlockId; CHUNK_VOLUME]> {
    collect_direct((0..CHUNK_VOLUME).map(block_at))
}

/// [`direct_from`] over `blocks`, which yields exactly `CHUNK_VOLUME` blocks.
#[expect(
    clippy::expect_used,
    reason = "callers pass exactly CHUNK_VOLUME blocks, the conversion cannot fail"
)]
fn collect_direct(blocks: impl Iterator<Item = BlockId>) -> Box<[BlockId; CHUNK_VOLUME]> {
    let blocks: Vec<BlockId> = blocks.collect();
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

    /// A paletted chunk in a form `decode` accepts but `set` never makes (unsorted palette,
    /// unused entries, a width too wide) compacts exactly like the same blocks stored direct.
    #[test]
    fn a_non_canonical_palette_compacts_like_its_blocks() {
        let palette = vec![BlockId(9), BlockId(2), BlockId(40), BlockId(5), BlockId(7)];
        // Slots 0, 1 and 3 only: 40 and 7 are unused.
        let slot = |i: usize| [3, 0, 1, 0][i % 4];
        let paletted = ChunkStorage::Paletted(Paletted::new(palette.clone(), slot));
        let blocks = direct_from(|i| palette[slot(i)]);
        let (mut compacted, mut expected) = (paletted, ChunkStorage::Direct(blocks));
        compacted.compact();
        expected.compact();
        assert_eq!(compacted, expected);
        assert_eq!(layout(&compacted), "2 bits");
        assert_eq!(
            compacted.palette(),
            Some(&[BlockId(2), BlockId(5), BlockId(9)][..])
        );

        // Already canonical: unchanged.
        let again = compacted.clone();
        compacted.compact();
        assert_eq!(compacted, again);
    }

    /// `from_fn` builds exactly what writing the blocks and compacting gives, for every
    /// layout (up to Direct).
    #[test]
    fn from_fn_is_the_compacted_chunk() {
        for distinct in [1u16, 2, 5, 256, 257, 400] {
            let block_at = |i: usize| BlockId((i * 7 % usize::from(distinct)) as u16 + 3);
            let mut expected = ChunkStorage::Direct(direct_from(block_at));
            expected.compact();
            let built = ChunkStorage::from_fn(|pos| block_at(pos.index()));
            assert_eq!(built, expected, "{distinct} distinct blocks");
        }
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

        /// `from_fn` over a chunk's blocks is that chunk compacted.
        #[test]
        fn from_fn_matches_compact(edits in edits()) {
            let (mut edited, model) = apply(&edits);
            edited.compact();
            prop_assert_eq!(ChunkStorage::from_fn(|pos| model[pos.index()]), edited);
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
