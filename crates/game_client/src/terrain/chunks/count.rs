//! What the mesh of a chunk is made of (`game_voxel`'s `census`), counted on a background thread
//! for the tools that ask: nothing of it is kept when the chunk is meshed.

use std::sync::Arc;

use bevy::ecs::change_detection::Tick;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockId, BlockRegistry, ChunkPos,
    mesher::{BlockTriangles, Neighbourhood, census},
};

use super::build::sample;
use super::{Appearances, Picture};
use crate::terrain::fall::columns::Drops;
use crate::terrain::light::TerrainLight;
use crate::terrain::meshing::{MeshQueue, MeshingSettings, SeenAfar};
use crate::terrain::moving::MovingParts;

/// The triangles of a chunk, by block.
pub type Counted = Vec<(BlockId, BlockTriangles)>;

/// Counts chunks as they would be meshed now.
#[derive(SystemParam)]
pub struct ChunkCounter<'w, 's> {
    world: Res<'w, VoxelWorld>,
    light: Res<'w, TerrainLight>,
    /// Absent before the handshake installs the registry.
    blocks: Option<Res<'w, Blocks>>,
    looks: Res<'w, Appearances>,
    drops: Res<'w, Drops>,
    moving: Res<'w, MovingParts>,
    afar: Res<'w, SeenAfar>,
    settings: Res<'w, MeshingSettings>,
    queue: Res<'w, MeshQueue>,
    /// Shared by the tasks, with when it was last changed: made again when it is.
    registry: Local<'s, Option<(Tick, Arc<BlockRegistry>)>>,
}

impl ChunkCounter<'_, '_> {
    /// Counts chunk `pos` on a background thread; `None` when it cannot be meshed now, one of its
    /// neighbours not being there.
    pub fn count(&mut self, pos: ChunkPos) -> Option<Task<Counted>> {
        let blocks = self.blocks.as_ref()?;
        if !self.queue.neighbours_loaded(pos) {
            return None;
        }
        let changed = blocks.last_changed();
        if self.registry.as_ref().is_none_or(|(of, _)| *of != changed) {
            *self.registry = Some((changed, Arc::new(blocks.0.clone())));
        }
        let (_, registry) = self.registry.as_ref()?;
        let registry = Arc::clone(registry);
        let looks = Arc::clone(&self.looks.0);
        // Shared, not copied, as for a mesh (`meshing::run_meshing`).
        let hood = Neighbourhood::collect(pos, |p| self.world.shared_chunk(p).cloned());
        let layers = Neighbourhood::collect(pos, |p| self.world.second_layer(p).cloned());
        let fluids = Neighbourhood::collect(pos, |p| self.world.fluid_layer(p).cloned());
        let light = self.light.around(pos);
        let picture = Picture::of(pos, &self.settings, &self.drops, &self.moving, &self.afar);
        Some(AsyncComputeTaskPool::get().spawn(async move {
            let (padded, _) = sample(
                &hood.borrowed(),
                &layers.borrowed(),
                &fluids.borrowed(),
                &light,
                &picture,
                &looks,
            );
            census(&padded, &registry, &looks)
        }))
    }
}
