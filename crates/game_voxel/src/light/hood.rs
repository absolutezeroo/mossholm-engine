//! The light around a chunk, as its mesh reads it ([`LightHood`]).

use std::sync::Arc;

use super::world::Part;
use super::{ChunkLight, Light};
use crate::emission::MAX_LIGHT_LEVEL;
use crate::spatial::coords::{BlockPos, ChunkPos};

/// Side of a mesh's sample: the chunk and one cell around it.
const SAMPLE_SIDE: usize = 34;

/// The light of a chunk and its 26 neighbours, shared with a mesh task (27 reference counts):
/// what [`crate::mesher::PaddedChunk::with_light_hood`] reads.
pub struct LightHood {
    center: ChunkPos,
    /// In the order of [`ChunkPos::neighbourhood`] of `center`.
    chunks: [Option<Arc<ChunkLight>>; 27],
}

impl LightHood {
    /// Takes the light of `center` and its 26 neighbours from `light_of`; `None`: not held.
    pub fn collect(
        center: ChunkPos,
        light_of: impl FnMut(ChunkPos) -> Option<Arc<ChunkLight>>,
    ) -> Self {
        Self {
            center,
            chunks: center.neighbourhood().map(light_of),
        }
    }

    /// The chunk the light is around.
    #[must_use]
    pub const fn center(&self) -> ChunkPos {
        self.center
    }

    /// The light of the cell at `pos`. In a chunk not held, the open sky above the world (the
    /// top layer's faces stay lit) and dark anywhere else: a mesh waits for its neighbours, so
    /// only outside the world.
    #[must_use]
    pub fn light_at(&self, pos: BlockPos) -> Light {
        let (chunk, local) = pos.split();
        let held = self
            .center
            .neighbourhood_index(chunk)
            .and_then(|index| self.chunks.get(index))
            .and_then(Option::as_ref);
        match held {
            Some(light) => light.get(local),
            None => self.unheld(chunk),
        }
    }

    /// The light of a chunk not held.
    fn unheld(&self, chunk: ChunkPos) -> Light {
        if chunk.y > self.center.y && !chunk.is_in_world() {
            [0, 0, 0, MAX_LIGHT_LEVEL]
        } else {
            [0; 4]
        }
    }

    /// [`Self::light_at`] of every cell of a mesh's sample, in its order (x fastest, then z, then
    /// y). Chunk by chunk and channel by channel, because most channels hold one level for the
    /// whole chunk: cell by cell, this was a third of a mesh's cost.
    pub(crate) fn sample(&self) -> Vec<Light> {
        let mut sample = vec![[0; 4]; SAMPLE_SIDE.pow(3)];
        // Which of the chunk's cells the sample holds, and where, on one axis.
        let part = |from: i32, to: i32| match to - from {
            ..0 => Part::new(31, 0, 1),
            0 => Part::new(0, 1, 32),
            1.. => Part::new(0, 33, 1),
        };
        for (chunk, held) in self.center.neighbourhood().into_iter().zip(&self.chunks) {
            let parts = [
                part(self.center.x, chunk.x),
                part(self.center.y, chunk.y),
                part(self.center.z, chunk.z),
            ];
            match held {
                Some(light) => light.write(parts, SAMPLE_SIDE, &mut sample),
                None => ChunkLight::even(self.unheld(chunk)).write(parts, SAMPLE_SIDE, &mut sample),
            }
        }
        sample
    }
}

#[cfg(test)]
mod tests {
    use crate::light::{ChunkCells, ChunkSource, LightWorld};
    use crate::mesher::PaddedChunk;
    use crate::{
        BlockFlags, BlockId, BlockRegistry, ChunkStorage, chunk::ColumnMask, registry::BlockDef,
    };

    use super::*;

    /// Chunks of air, the two along x at `y`.
    struct Air(i32, ChunkStorage);

    impl ChunkSource for Air {
        fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
            ((-1..=0).contains(&pos.x) && pos.y == self.0 && pos.z == 0).then_some(ChunkCells {
                blocks: &self.1,
                seconds: None,
                fluids: None,
            })
        }
    }

    /// The light of [`Air`]'s two chunks under the open sky, around the second.
    fn around(y: i32) -> LightHood {
        let registry = BlockRegistry::new(vec![BlockDef {
            name: crate::AIR_NAME.to_owned(),
            flags: BlockFlags::default(),
            color: [0; 3],
        }])
        .unwrap();
        let air = Air(y, ChunkStorage::default());
        let mut light = LightWorld::default();
        for x in [-1, 0] {
            light.arrive(ChunkPos::new(x, y, 0), ColumnMask::FULL, &air, &registry);
        }
        LightHood::collect(ChunkPos::new(0, y, 0), |pos| {
            light.shared_chunk(pos).cloned()
        })
    }

    #[test]
    fn it_reads_across_borders_and_outside_what_is_held() {
        let hood = around(0);
        // A held chunk under the open sky, across the border.
        assert_eq!(hood.light_at(BlockPos::new(-1, 3, 3)), [0, 0, 0, 15]);
        // Not held, inside the world: dark, above too.
        assert_eq!(hood.light_at(BlockPos::new(40, 3, 3)), [0; 4]);
        assert_eq!(hood.light_at(BlockPos::new(3, 32, 3)), [0; 4]);
        // Above the world: the open sky. Two chunks away: nothing is known.
        let top = ChunkPos::new(0, 15, 0);
        assert!(top.is_in_world() && !top.offset(0, 1, 0).is_in_world());
        let above = |dy| top.offset(0, dy, 0).block(Default::default());
        assert_eq!(around(15).light_at(above(1)), [0, 0, 0, 15]);
    }

    /// The sample made by the entry point the client calls is the one made cell by cell: each of
    /// the 27 chunks with a light of its own (even channels and uneven ones, a level per cell),
    /// some not held, under the world's top and in the middle of it.
    #[test]
    fn the_padded_sample_holds_the_hoods_light() {
        for center in [ChunkPos::new(-1, 0, 2), ChunkPos::new(0, 15, 0)] {
            for not_held in 0..5 {
                let mut chunk = 0;
                let hood = LightHood::collect(center, |_| {
                    chunk += 1;
                    (chunk % 5 != not_held).then(|| {
                        Arc::new(ChunkLight::from_fn(|at| {
                            let cell = at.x() * 7 + at.y() * 5 + at.z() * 3 + chunk;
                            let level = |n: u16| (n % 16) as u8;
                            let even = level(chunk);
                            match chunk % 3 {
                                0 => [even, 0, level(cell), level(cell / 3)],
                                1 => [0, 0, 0, even],
                                _ => [level(cell / 2), level(cell), 15, 0],
                            }
                        }))
                    })
                });
                let sample = || PaddedChunk::sample(center, |_| BlockId::AIR);
                let by_cell = sample().with_light(center, |pos| hood.light_at(pos));
                assert!(sample().with_light_hood(&hood) == by_cell, "{center:?}");
                assert!(sample() != by_cell);
            }
        }
    }
}
