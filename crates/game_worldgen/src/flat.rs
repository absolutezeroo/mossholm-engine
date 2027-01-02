//! A flat land (ADR 0109): the same layers everywhere, and air over them; without any, nothing at all. No column of it is
//! ever computed: it costs no cache, and a chunk of it is made from its height alone.

use game_voxel::{BlockId, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos, WORLD_MIN_Y};

/// The layers, resolved: generates chunks as [`crate::WorldGenerator`] does, on any thread.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FlatLand {
    /// From the highest down: the block of each, and its lowest and its highest cells.
    layers: Box<[(BlockId, i32, i32)]>,
}

impl FlatLand {
    /// `layers` from the highest down, each so many blocks thick, the first with its highest cell at `top`. What would go
    /// under the world is left out.
    #[must_use]
    pub fn new(top: i32, layers: impl IntoIterator<Item = (BlockId, u16)>) -> Self {
        let mut highest = top;
        let layers = layers.into_iter().filter_map(|(block, thick)| {
            let (from, to) = (highest.saturating_sub(i32::from(thick)), highest);
            highest = from;
            (to > from && to >= WORLD_MIN_Y).then_some((block, from.saturating_add(1), to))
        });
        Self {
            layers: layers.collect(),
        }
    }

    /// The block of every cell of height `y`.
    #[must_use]
    pub fn block_at(&self, y: i32) -> BlockId {
        let here = |&&(_, lowest, highest): &&(BlockId, i32, i32)| (lowest..=highest).contains(&y);
        (self.layers.iter().find(here)).map_or(BlockId::AIR, |&(block, ..)| block)
    }

    /// The chunk at `pos`, compacted. Chunks outside the world are air.
    #[must_use]
    pub fn generate_chunk(&self, pos: ChunkPos) -> ChunkStorage {
        if !pos.is_in_world() {
            return ChunkStorage::Uniform(BlockId::AIR);
        }
        let bottom = pos.block(LocalPos::default()).y;
        let rows: Vec<BlockId> = (0..CHUNK_SIZE).map(|y| self.block_at(bottom + y)).collect();
        match rows.first() {
            Some(&first) if rows.iter().all(|&block| block == first) => {
                ChunkStorage::Uniform(first)
            }
            _ => ChunkStorage::from_fn(|local| {
                let row = rows.get(usize::from(local.y()));
                row.copied().unwrap_or(BlockId::AIR)
            }),
        }
    }

    /// The highest cell whose block `is` what is looked for, and that block; `None` where there is none.
    #[must_use]
    pub fn highest(&self, is: impl Fn(BlockId) -> bool) -> Option<(i32, BlockId)> {
        let found = self.layers.iter().find(|&&(block, ..)| is(block));
        found.map(|&(block, _, highest)| (highest, block))
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::BlockPos;

    use super::*;

    const TOP: BlockId = BlockId(3);
    const ROCK: BlockId = BlockId(7);

    /// Every cell of a column of chunks is what its height says, whatever the chunk it is in.
    #[test]
    fn each_cell_is_of_the_layer_at_its_height() {
        let land = FlatLand::new(33, [(TOP, 1), (BlockId::AIR, 2), (ROCK, 40)]);
        for (y, block) in [
            (34, BlockId::AIR),
            (33, TOP),
            (32, BlockId::AIR),
            (31, BlockId::AIR),
            (30, ROCK),
            (-9, ROCK),
            (-10, BlockId::AIR),
        ] {
            assert_eq!(land.block_at(y), block, "{y}");
            for (x, z) in [(0, 0), (-5, 700)] {
                let (chunk, local) = BlockPos::new(x, y, z).split();
                assert_eq!(land.generate_chunk(chunk).get(local), block, "{x} {y} {z}");
            }
        }
        assert_eq!(land.highest(|block| block == ROCK), Some((30, ROCK)));
        assert_eq!(land.highest(|block| block == BlockId(9)), None);
    }

    /// Equal chunks are equal bytes: a whole one is uniform, and one of two layers as if it were written block by block.
    #[test]
    fn chunks_are_compacted() {
        let land = FlatLand::new(40, [(ROCK, 60)]);
        let whole = land.generate_chunk(ChunkPos::new(4, 0, 9));
        assert_eq!(whole, ChunkStorage::Uniform(ROCK));
        let mut part = land.generate_chunk(ChunkPos::new(0, 1, 0));
        let made = part.clone();
        part.compact();
        assert_eq!(part, made);
        assert_eq!(
            land.generate_chunk(ChunkPos::new(0, 5, 0)),
            ChunkStorage::Uniform(BlockId::AIR)
        );
    }

    /// The bottom of the world is the end of it, and no layer is no land.
    #[test]
    fn it_ends_with_the_world_and_may_be_nothing() {
        let land = FlatLand::new(WORLD_MIN_Y, [(TOP, 1), (ROCK, 9)]);
        assert_eq!(land.block_at(WORLD_MIN_Y), TOP);
        assert_eq!(land.highest(|block| block == ROCK), None);
        let (bottom, _) = BlockPos::new(0, WORLD_MIN_Y, 0).split();
        let under = ChunkPos::new(0, bottom.y - 1, 0);
        assert_eq!(land.generate_chunk(under), ChunkStorage::default());
        let nothing = FlatLand::default();
        assert_eq!(nothing.generate_chunk(bottom), ChunkStorage::default());
        assert_eq!(nothing.highest(|_| true), None);
    }
}
