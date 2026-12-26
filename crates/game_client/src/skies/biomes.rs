//! The biomes around the player ([`BiomeMaps`], ADR 0019): one map for each column of chunks held, as
//! the server names them in each of its chunks. A biome is its number among those the world's sky
//! lists, 0 for any other.

use std::collections::HashMap;

use bevy::prelude::*;
use game_protocol::ChunkBiomes;
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos};

/// The biome of each column of the chunks held: a kilobyte at most for each column of chunks, and
/// the client holds only as many chunks as the view it was granted.
#[derive(Resource, Default, Debug)]
pub struct BiomeMaps {
    /// By the X and Z of a column of chunks.
    columns: HashMap<(i32, i32), Held>,
}

#[derive(Debug)]
struct Held {
    map: Map,
    /// The chunks held of the column, a bit each: a world is 32 chunks high.
    chunks: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Map {
    Uniform(u8),
    /// Row by row (`x + 32 z`).
    Columns(Box<[u8]>),
}

/// The bit of a chunk among those of its column.
fn bit(pos: ChunkPos) -> u32 {
    1 << pos.y.rem_euclid(32)
}

impl BiomeMaps {
    /// The chunk at `pos` is held, with `biomes`: those of its whole column, the last told.
    pub(crate) fn hold(&mut self, pos: ChunkPos, biomes: &ChunkBiomes) {
        let same = |map: &Map| matches!((map, biomes), (Map::Uniform(a), ChunkBiomes::Uniform(b)) if a == b);
        let known = self.columns.remove(&(pos.x, pos.z));
        let chunks = known.as_ref().map_or(0, |held| held.chunks) | bit(pos);
        let map = match known {
            Some(held) if same(&held.map) => held.map,
            _ => match biomes {
                ChunkBiomes::Uniform(biome) => Map::Uniform(*biome),
                ChunkBiomes::Runs(_) => Map::Columns(biomes.columns().into()),
            },
        };
        self.columns.insert((pos.x, pos.z), Held { map, chunks });
    }

    /// The chunk at `pos` is held no more.
    pub(crate) fn forget(&mut self, pos: ChunkPos) {
        let column = (pos.x, pos.z);
        if let Some(held) = self.columns.get_mut(&column) {
            held.chunks &= !bit(pos);
            if held.chunks == 0 {
                self.columns.remove(&column);
            }
        }
    }

    /// The biome of the block column `(x, z)`; `None` where no chunk is held.
    #[must_use]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the looks of the biomes read it")
    )]
    pub fn at(&self, x: i32, z: i32) -> Option<u8> {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        Some(match &self.columns.get(&(chunk.x, chunk.z))?.map {
            Map::Uniform(biome) => *biome,
            Map::Columns(biomes) => {
                let layer = (CHUNK_SIZE * CHUNK_SIZE) as usize;
                *biomes.get(local.index() % layer)?
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::BIOME_COLUMNS;

    use super::*;

    fn split_at(row: usize) -> ChunkBiomes {
        ChunkBiomes::of(&std::array::from_fn::<_, BIOME_COLUMNS, _>(|at| {
            u8::from(at / 32 >= row) + 1
        }))
    }

    #[test]
    fn a_column_tells_its_biome_while_one_of_its_chunks_is_held() {
        let mut maps = BiomeMaps::default();
        let (low, high) = (ChunkPos::new(-1, -16, 2), ChunkPos::new(-1, 15, 2));
        assert_eq!(maps.at(-1, 64), None);
        maps.hold(low, &split_at(10));
        maps.hold(high, &split_at(10));
        maps.hold(high, &split_at(10));
        // The chunk (-1, 2): x -32 to -1, z 64 to 95.
        assert_eq!(maps.at(-32, 64), Some(1));
        assert_eq!(maps.at(-1, 73), Some(1));
        assert_eq!(maps.at(-1, 74), Some(2));
        assert_eq!(maps.at(0, 74), None);
        maps.forget(high);
        assert_eq!(maps.at(-1, 74), Some(2), "the low one is held");
        // Not held: nothing to forget.
        maps.forget(ChunkPos::new(-1, 3, 2));
        maps.forget(low);
        assert_eq!(maps.at(-1, 74), None);
        assert!(maps.columns.is_empty());
    }

    #[test]
    fn the_last_map_told_is_the_columns() {
        let mut maps = BiomeMaps::default();
        let pos = ChunkPos::new(0, 0, 0);
        maps.hold(pos, &split_at(1));
        maps.hold(pos, &ChunkBiomes::Uniform(9));
        assert_eq!(maps.at(31, 31), Some(9));
        maps.hold(ChunkPos::new(0, 1, 0), &split_at(31));
        assert_eq!((maps.at(31, 30), maps.at(31, 31)), (Some(1), Some(2)));
    }
}
