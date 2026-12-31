//! Removing blocks from a chunk's two layers (ADR 0037): what a world does to its missing
//! content once a person accepts the removal. A removed block becomes air; in a mixed cell the
//! other part stays, in its one form (ADR 0036, amendment of 2026-12-19): a removed second part
//! leaves the first as a single block, a removed first part lets the second become the single
//! block, both removed leave air.
//!
//! Pure and without a registry: removing only ever turns a valid pair into a single block, and a
//! single half is always a cell, so no other rule is needed.
//!
//! A chunk's fluid layer (ADR 0047) is removed from on its own ([`remove_fluids`]): a removed
//! fluid leaves no fluid. Neither removal breaks the pair rule: air holds any fluid, and a part
//! left alone in its cell held the fluid already, as both parts of a mixed cell must.

use crate::BlockId;
use crate::chunk::storage::ChunkStorage;
use crate::spatial::coords::{CHUNK_VOLUME, LocalPos};

/// A chunk's two layers after a removal, both in their canonical form
/// ([`ChunkStorage::compact`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RemovedBlocks {
    /// The first layer: each cell's block, or its first part.
    pub blocks: ChunkStorage,
    /// The second layer, `None` when no mixed cell remains.
    pub parts: Option<ChunkStorage>,
    /// How many cells changed (at most [`CHUNK_VOLUME`]).
    pub cells: u32,
}

impl ChunkStorage {
    /// Whether any voxel may hold a block `matches` accepts: read from the palette (at most
    /// 256 calls) when there is one, so it may answer yes for a palette entry no voxel uses
    /// (that is never an error: the caller then reads the voxels); every voxel for a direct
    /// chunk. Air is never matched.
    pub fn may_hold(&self, matches: impl Fn(BlockId) -> bool) -> bool {
        let matches = |block: BlockId| block != BlockId::AIR && matches(block);
        match self.palette() {
            Some(palette) => palette.iter().any(|&block| matches(block)),
            None => LocalPos::all().any(|pos| matches(self.get(pos))),
        }
    }
}

/// Removes every block `removed` names from the chunk whose layers are `blocks` and `parts`
/// (module doc), or `None` when neither layer holds one: such a chunk is never rewritten. Air
/// is never removed, whatever `removed` says. The layers are read, never changed: the caller
/// writes the result back (a checkpoint), or keeps the old ones if that fails.
#[must_use]
pub fn remove_blocks(
    blocks: &ChunkStorage,
    parts: Option<&ChunkStorage>,
    removed: impl Fn(BlockId) -> bool,
) -> Option<RemovedBlocks> {
    let removed = |block: BlockId| block != BlockId::AIR && removed(block);
    if !blocks.may_hold(removed) && !parts.is_some_and(|parts| parts.may_hold(removed)) {
        return None;
    }
    let mut firsts = vec![BlockId::AIR; CHUNK_VOLUME];
    let mut seconds = vec![BlockId::AIR; CHUNK_VOLUME];
    let mut cells = 0u32;
    // Runs of one block are the common case: decide each run once.
    let mut last: Option<(BlockId, bool)> = None;
    let mut is_removed = |block: BlockId| match last {
        Some((seen, verdict)) if seen == block => verdict,
        _ => {
            let verdict = removed(block);
            last = Some((block, verdict));
            verdict
        }
    };
    for pos in LocalPos::all() {
        let i = pos.index();
        let first = blocks.get(pos);
        let second = parts.map_or(BlockId::AIR, |parts| parts.get(pos));
        let (first_gone, second_gone) = (is_removed(first), is_removed(second));
        let (first, second) = match (first_gone, second_gone) {
            (false, false) => (first, second),
            // The second part becomes the single block (or air when there was none).
            (true, false) => (second, BlockId::AIR),
            (false, true) => (first, BlockId::AIR),
            (true, true) => (BlockId::AIR, BlockId::AIR),
        };
        if first_gone || second_gone {
            cells += 1;
        }
        firsts[i] = first;
        seconds[i] = second;
    }
    if cells == 0 {
        // A palette entry no voxel used: nothing changed, nothing to write.
        return None;
    }
    let blocks = ChunkStorage::from_fn(|pos| firsts[pos.index()]);
    let parts = Some(ChunkStorage::from_fn(|pos| seconds[pos.index()]))
        .filter(|parts| *parts != ChunkStorage::Uniform(BlockId::AIR));
    Some(RemovedBlocks {
        blocks,
        parts,
        cells,
    })
}

/// A chunk's fluid layer after a removal (ADR 0047).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RemovedFluids {
    /// The fluid layer in its canonical form, `None` when no fluid remains.
    pub fluids: Option<ChunkStorage>,
    /// How many cells changed (at most [`CHUNK_VOLUME`]).
    pub cells: u32,
}

/// Removes every fluid `removed` names from the fluid layer `fluids`, or `None` when it holds
/// none of them (the layer is then never rewritten). A removed fluid leaves no fluid; the block
/// layers are untouched. Read, never changed, as [`remove_blocks`].
#[must_use]
pub fn remove_fluids(
    fluids: &ChunkStorage,
    removed: impl Fn(BlockId) -> bool,
) -> Option<RemovedFluids> {
    let removed = |fluid: BlockId| fluid != BlockId::AIR && removed(fluid);
    if !fluids.may_hold(removed) {
        return None;
    }
    let mut cells = 0u32;
    let kept: Vec<BlockId> = LocalPos::all()
        .map(|pos| {
            let fluid = fluids.get(pos);
            if removed(fluid) {
                cells += 1;
                BlockId::AIR
            } else {
                fluid
            }
        })
        .collect();
    if cells == 0 {
        return None;
    }
    let fluids = Some(ChunkStorage::from_fn(|pos| kept[pos.index()]))
        .filter(|fluids| *fluids != ChunkStorage::Uniform(BlockId::AIR));
    Some(RemovedFluids { fluids, cells })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::storage::direct_from;
    use proptest::prelude::*;

    const OAK: BlockId = BlockId(3);
    const STONE: BlockId = BlockId(4);
    const MISSING: BlockId = BlockId(9);
    const OTHER_MISSING: BlockId = BlockId(10);

    fn at(index: usize) -> LocalPos {
        LocalPos::from_index(index as u16).unwrap()
    }

    fn gone(block: BlockId) -> bool {
        block == MISSING || block == OTHER_MISSING
    }

    fn layer(cells: &[(usize, BlockId)]) -> ChunkStorage {
        let mut storage = ChunkStorage::default();
        for &(i, block) in cells {
            storage.set(at(i), block);
        }
        storage
    }

    #[test]
    fn a_chunk_without_a_removed_block_is_left_alone() {
        let blocks = layer(&[(0, OAK), (1, STONE)]);
        let parts = layer(&[(0, STONE)]);
        assert_eq!(remove_blocks(&blocks, Some(&parts), gone), None);
        assert_eq!(remove_blocks(&blocks, None, gone), None);
        // Direct storage: every voxel is read.
        let direct = ChunkStorage::Direct(direct_from(|i| BlockId(11 + (i % 300) as u16)));
        assert_eq!(remove_blocks(&direct, None, gone), None);
        // A palette entry no voxel uses: may hold, but nothing changes.
        let mut stale = layer(&[(5, MISSING)]);
        stale.set(at(5), OAK);
        assert!(stale.may_hold(gone));
        assert_eq!(remove_blocks(&stale, None, gone), None);
    }

    #[test]
    fn a_removed_block_becomes_air_and_the_rest_stays() {
        let blocks = layer(&[(0, OAK), (1, MISSING), (2, OTHER_MISSING), (40, STONE)]);
        let removal = remove_blocks(&blocks, None, gone).unwrap();
        assert_eq!(removal.cells, 2);
        assert_eq!(removal.parts, None);
        assert_eq!(removal.blocks, layer(&[(0, OAK), (40, STONE)]).compacted());
    }

    #[test]
    fn a_mixed_cell_keeps_the_part_that_remains_in_its_one_form() {
        // Cell 0: first missing; cell 1: second missing; cell 2: both; cell 3: neither.
        let blocks = layer(&[(0, MISSING), (1, OAK), (2, MISSING), (3, OAK)]);
        let parts = layer(&[(0, STONE), (1, MISSING), (2, OTHER_MISSING), (3, STONE)]);
        let removal = remove_blocks(&blocks, Some(&parts), gone).unwrap();
        assert_eq!(removal.cells, 3);
        let read = |i| {
            (
                removal.blocks.get(at(i)),
                removal
                    .parts
                    .as_ref()
                    .map_or(BlockId::AIR, |p| p.get(at(i))),
            )
        };
        assert_eq!(read(0), (STONE, BlockId::AIR));
        assert_eq!(read(1), (OAK, BlockId::AIR));
        assert_eq!(read(2), (BlockId::AIR, BlockId::AIR));
        assert_eq!(read(3), (OAK, STONE));
        assert_eq!(removal.parts, Some(layer(&[(3, STONE)]).compacted()));
    }

    #[test]
    fn a_second_layer_left_without_a_mixed_cell_is_dropped() {
        let blocks = layer(&[(7, OAK), (8, MISSING)]);
        let parts = layer(&[(7, MISSING), (8, STONE)]);
        let removal = remove_blocks(&blocks, Some(&parts), gone).unwrap();
        assert_eq!(removal.parts, None);
        assert_eq!(removal.blocks, layer(&[(7, OAK), (8, STONE)]).compacted());
        // Only the second layer holds a removed block: still found.
        let removal = remove_blocks(&layer(&[(7, OAK)]), Some(&layer(&[(7, MISSING)])), gone);
        assert_eq!(removal.map(|r| (r.cells, r.parts)), Some((1, None)));
    }

    #[test]
    fn air_is_never_removed() {
        let blocks = layer(&[(0, OAK)]);
        assert_eq!(remove_blocks(&blocks, None, |_| false), None);
        let removal = remove_blocks(&blocks, None, |_| true).unwrap();
        assert_eq!(removal.cells, 1);
        assert_eq!(removal.blocks, ChunkStorage::Uniform(BlockId::AIR));
        assert!(!ChunkStorage::default().may_hold(|_| true));
    }

    impl ChunkStorage {
        fn compacted(mut self) -> Self {
            self.compact();
            self
        }
    }

    /// Two layers over a small alphabet (ids 1 to 5 are removed), as a model array of cells.
    fn layers() -> impl Strategy<Value = Vec<(usize, BlockId, BlockId)>> {
        prop::collection::vec(
            (
                0..CHUNK_VOLUME,
                (0u16..12).prop_map(BlockId),
                (0u16..12).prop_map(BlockId),
            ),
            0..600,
        )
    }

    proptest! {
        /// Against a model: every cell is what the rule says, no removed block remains, the
        /// layers are canonical, and a second removal finds nothing.
        #[test]
        fn removal_matches_the_cell_rule(cells in layers()) {
            let removed = |b: BlockId| (1..=5).contains(&b.0);
            let (mut blocks, mut parts) = (ChunkStorage::default(), ChunkStorage::default());
            let mut model = vec![(BlockId::AIR, BlockId::AIR); CHUNK_VOLUME];
            for &(i, first, second) in &cells {
                blocks.set(at(i), first);
                parts.set(at(i), second);
                model[i] = (first, second);
            }
            let Some(removal) = remove_blocks(&blocks, Some(&parts), removed) else {
                prop_assert!(model.iter().all(|&(f, s)| !removed(f) && !removed(s)));
                return Ok(());
            };
            let mut changed = 0;
            for (i, &(first, second)) in model.iter().enumerate() {
                let expected = match (removed(first), removed(second)) {
                    (false, false) => (first, second),
                    (true, false) => (second, BlockId::AIR),
                    (false, true) => (first, BlockId::AIR),
                    (true, true) => (BlockId::AIR, BlockId::AIR),
                };
                changed += u32::from(removed(first) || removed(second));
                let got = (
                    removal.blocks.get(at(i)),
                    removal.parts.as_ref().map_or(BlockId::AIR, |p| p.get(at(i))),
                );
                prop_assert_eq!(got, expected, "cell {}", i);
            }
            prop_assert_eq!(removal.cells, changed);
            prop_assert_eq!(&removal.blocks, &removal.blocks.clone().compacted());
            if let Some(parts) = &removal.parts {
                prop_assert_eq!(parts, &parts.clone().compacted());
                prop_assert_ne!(parts, &ChunkStorage::Uniform(BlockId::AIR));
            }
            prop_assert_eq!(remove_blocks(&removal.blocks, removal.parts.as_ref(), removed), None);
        }
    }

    /// ADR 0047: a removed fluid leaves no fluid, the others stay, a layer left without fluid
    /// is dropped, and a layer holding none of the removed fluids is never rewritten (an unused
    /// palette entry included).
    #[test]
    fn a_removed_fluid_leaves_no_fluid() {
        let fluids = layer(&[(0, MISSING), (1, STONE), (2, OTHER_MISSING)]);
        assert_eq!(
            remove_fluids(&fluids, gone),
            Some(RemovedFluids {
                fluids: Some(layer(&[(1, STONE)])),
                cells: 2,
            })
        );
        assert_eq!(
            remove_fluids(&ChunkStorage::Uniform(MISSING), gone),
            Some(RemovedFluids {
                fluids: None,
                cells: CHUNK_VOLUME as u32,
            })
        );
        assert_eq!(remove_fluids(&layer(&[(5, STONE)]), gone), None);
        let mut unused = layer(&[(5, MISSING)]);
        unused.set(at(5), STONE);
        assert_eq!(remove_fluids(&unused, gone), None);
        assert_eq!(remove_fluids(&ChunkStorage::default(), |_| true), None);
    }
}
