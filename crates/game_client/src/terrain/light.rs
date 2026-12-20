//! The light of the terrain (ADR 0042 and its amendment of 2026-12-20): the client keeps each
//! loaded chunk's light in [`TerrainLight`] (`game_voxel::LightWorld`), changed where its
//! blocks change: a chunk arriving, a cell written (a server change, a prediction, its
//! rollback), a chunk leaving. The meshes read it through [`LightHood`]. Light is derived, never
//! sent nor saved; the open sky comes with step L5, so until then every mesh is fully lit by
//! the sky and only block light shows.

use std::sync::Arc;

use bevy::prelude::*;
use game_sim::VoxelWorld;
use game_voxel::{
    BlockPos, ChunkCells, ChunkLight, ChunkPos, ChunkSource, Light, LightWorld, MAX_LIGHT_LEVEL,
};

/// The light of every loaded chunk, kept in step with `VoxelWorld` by the code that changes
/// it (`net::world_sync`, `player::control`).
#[derive(Resource, Default)]
pub struct TerrainLight(pub LightWorld);

pub fn plugin(app: &mut App) {
    app.init_resource::<TerrainLight>();
    crate::session::reset_on_leave::<TerrainLight>(app);
}

/// The client's chunks as the light engine reads them (a chunk at a time, in
/// `game_voxel`): a chunk not loaded is `None`.
pub struct WorldChunks<'a>(pub &'a VoxelWorld);

impl ChunkSource for WorldChunks<'_> {
    fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
        self.0.chunk(pos).map(|blocks| ChunkCells {
            blocks,
            seconds: self.0.second_layer(pos).map(|layer| &**layer),
        })
    }
}

/// The light of a chunk and its 26 neighbours, shared with a mesh task (27 reference counts).
pub struct LightHood {
    center: ChunkPos,
    chunks: [Option<Arc<ChunkLight>>; 27],
}

impl LightHood {
    /// The light `light` holds around `center`.
    #[must_use]
    pub fn collect(light: &LightWorld, center: ChunkPos) -> Self {
        let around = center.neighbourhood();
        Self {
            center,
            chunks: around.map(|pos| light.shared_chunk(pos).cloned()),
        }
    }

    /// The light of cell `pos`, for the mesher: what the engine holds there (the sky's from the
    /// server's masks, step L5); above the world the open sky, elsewhere without light dark.
    #[must_use]
    pub fn light_at(&self, pos: BlockPos) -> Light {
        let (chunk, local) = pos.split();
        let (dx, dy, dz) = (
            chunk.x - self.center.x,
            chunk.y - self.center.y,
            chunk.z - self.center.z,
        );
        // `ChunkPos::neighbourhood` order: x fastest, then z, then y.
        let light = usize::try_from((dx + 1) + (dz + 1) * 3 + (dy + 1) * 9)
            .ok()
            .filter(|_| [dx, dy, dz].iter().all(|d| (-1..=1).contains(d)))
            .and_then(|index| self.chunks.get(index))
            .and_then(Option::as_ref)
            .map(|chunk| chunk.get(local));
        // A chunk not held: above the world, the open sky (the top layer's faces stay lit);
        // anywhere else dark (a mesh waits for its neighbours, so only outside the world).
        light.unwrap_or(if dy > 0 && !chunk.is_in_world() {
            [0, 0, 0, MAX_LIGHT_LEVEL]
        } else {
            [0; 4]
        })
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::{ChunkStorage, LightWorld};

    use super::*;

    /// The mesher's sample reads the engine's light across a chunk border; a chunk not held
    /// reads dark inside the world and as the open sky above it.
    #[test]
    fn the_light_hood_reads_across_borders() {
        let registry = game_content::test_support::shipped_registry();
        let mut world = VoxelWorld::default();
        let mut light = LightWorld::default();
        for x in [-1, 0] {
            world.insert_chunk(ChunkPos::new(x, 0, 0), ChunkStorage::default());
        }
        for x in [-1, 0] {
            light.arrive(
                ChunkPos::new(x, 0, 0),
                game_voxel::ColumnMask::FULL,
                &WorldChunks(&world),
                &registry,
            );
        }
        let hood = LightHood::collect(&light, ChunkPos::new(0, 0, 0));
        // A held chunk under the open sky: the engine's 15.
        assert_eq!(hood.light_at(BlockPos::new(-1, 3, 3)), [0, 0, 0, 15]);
        // Not held, inside the world: dark.
        assert_eq!(hood.light_at(BlockPos::new(40, 3, 3)), [0; 4]);
        // Above the world: the open sky.
        let top = ChunkPos::new(0, 15, 0);
        let high = LightHood::collect(&light, top);
        assert!(!top.offset(0, 1, 0).is_in_world(), "the world's top layer");
        assert_eq!(
            high.light_at(top.offset(0, 1, 0).block(Default::default())),
            [0, 0, 0, 15]
        );
    }
}
