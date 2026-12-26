//! Where the blocks that do something by themselves are around the camera ([`Cells`]): listed a chunk at a
//! time, again when the chunk changed. Whether something is over or under one is for who asks to look at:
//! a change of the blocks around costs nothing.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use bevy::platform::collections::HashMap;
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, LocalPos};

/// The chunks looked at around the camera's, each way: 32 blocks at least.
const CHUNKS: i32 = 1;

/// The cells of a layer of a chunk that hold a wanted block, by block.
#[derive(Default, Debug)]
struct Layer {
    /// What was read. Weak: what writes the chunk then makes another one of it, for the cost of a small
    /// allocation, and it is seen here that it is not the same.
    read: Option<Weak<ChunkStorage>>,
    cells: Vec<(BlockId, Vec<LocalPos>)>,
}

impl Layer {
    fn follows(&self, now: Option<&Arc<ChunkStorage>>) -> bool {
        match (&self.read, now) {
            (None, None) => true,
            (Some(read), Some(now)) => std::ptr::eq(read.as_ptr(), Arc::as_ptr(now)),
            _ => false,
        }
    }

    fn read(&mut self, now: Option<&Arc<ChunkStorage>>, wanted: impl Fn(BlockId) -> bool) {
        self.read = now.map(Arc::downgrade);
        self.cells.clear();
        let Some(now) = now else {
            return;
        };
        let known = now.palette();
        if known.is_some_and(|known| !known.iter().any(|&block| wanted(block))) {
            return;
        }
        let mut cells: BTreeMap<BlockId, Vec<LocalPos>> = BTreeMap::new();
        for local in LocalPos::all() {
            let block = now.get(local);
            if wanted(block) {
                cells.entry(block).or_default().push(local);
            }
        }
        self.cells = cells.into_iter().collect();
    }
}

/// The wanted blocks around (module doc).
#[derive(Default, Debug)]
pub struct Cells {
    /// The blocks, then the fluids.
    chunks: HashMap<ChunkPos, [Layer; 2]>,
    /// The place around the camera looked at first: after the last one read, so that a chunk that
    /// changes every frame does not keep the others waiting.
    next: i32,
}

impl Cells {
    /// Lists everything again: other blocks are wanted.
    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    /// Lists the chunks around `eye` again, one that changed at most.
    pub fn follow(&mut self, eye: BlockPos, world: &VoxelWorld, wanted: impl Fn(BlockId) -> bool) {
        let center = eye.chunk();
        let near = |pos: &ChunkPos| {
            [pos.x - center.x, pos.y - center.y, pos.z - center.z]
                .iter()
                .all(|away| away.abs() <= CHUNKS)
        };
        self.chunks.retain(|pos, _| near(pos));
        let side = 2 * CHUNKS + 1;
        let places = side * side * side;
        for step in 0..places {
            let place = (self.next + step) % places;
            let [x, y, z] = [place / (side * side), place / side % side, place % side];
            let away = [x, y, z].map(|axis| axis - CHUNKS);
            let pos = ChunkPos::new(center.x + away[0], center.y + away[1], center.z + away[2]);
            let now = [world.shared_chunk(pos), world.fluid_layer(pos)];
            let held = self.chunks.entry(pos).or_default();
            let mut read = false;
            for (layer, now) in held.iter_mut().zip(now) {
                if !layer.follows(now) {
                    layer.read(now, &wanted);
                    read = true;
                }
            }
            if read {
                self.next = (place + 1) % places;
                return;
            }
        }
    }

    /// The cells of each block, chunk by chunk.
    pub fn iter(&self) -> impl Iterator<Item = (ChunkPos, BlockId, &[LocalPos])> {
        self.chunks.iter().flat_map(|(&pos, layers)| {
            let cells = layers.iter().flat_map(|layer| &layer.cells);
            cells.map(move |(block, cells)| (pos, *block, cells.as_slice()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::tests::{BLOCK, OTHER};

    /// A chunk is listed again once it changed, whatever the way it was written.
    #[test]
    fn the_lists_follow_the_blocks() {
        let at = BlockPos::new(4, 4, 4);
        let mut world = VoxelWorld::default();
        world.insert_chunk(at.chunk(), ChunkStorage::Uniform(BlockId::AIR));
        world.set_block(at, BLOCK);
        let mut cells = Cells::default();
        let count = |cells: &mut Cells, world: &VoxelWorld| {
            for _ in 0..30 {
                cells.follow(at, world, |block| block == BLOCK);
            }
            cells.iter().map(|(.., cells)| cells.len()).sum::<usize>()
        };
        assert_eq!(count(&mut cells, &world), 1);
        world.set_block(BlockPos::new(9, 4, 4), BLOCK);
        world.set_block(BlockPos::new(10, 4, 4), OTHER);
        assert_eq!(count(&mut cells, &world), 2);
        world.set_block(at, BlockId::AIR);
        assert_eq!(count(&mut cells, &world), 1);
        world.remove_chunk(at.chunk());
        assert_eq!(count(&mut cells, &world), 0);
        // Far away, nothing is kept.
        cells.follow(BlockPos::new(500, 4, 4), &world, |_| true);
        assert_eq!(cells.iter().count(), 0);
    }
}
