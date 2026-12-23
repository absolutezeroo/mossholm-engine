//! The light of the terrain (ADR 0042 and its amendments of 2026-12-20 and 2026-12-21): the
//! client computes each loaded chunk's light from its blocks, on the light thread
//! ([`worker`], [`engine`]), told of every write of `VoxelWorld` by [`LightWorker`]; the frame
//! keeps a read-only mirror of what it published, [`TerrainLight`], read by the meshes
//! ([`LightHood`]) and the characters. Light is derived, never sent nor saved; only the open
//! sky's masks come from the server (step L5).

pub mod engine;
pub mod worker;

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockPos, ChunkCells, ChunkLight, ChunkPos, ChunkSource, Light, MAX_LIGHT_LEVEL};

use crate::session::LeaveSession;
use crate::terrain::chunks::ChunkMeshes;
pub use worker::{LightMode, LightWorker};

/// The light the light thread published for every chunk, shared (each chunk an `Arc`, as the
/// thread made it): what the meshes and the characters read. Written only by
/// [`apply_light_results`]; a chunk whose arrival's light is not published yet is absent.
#[derive(Resource, Default)]
pub struct TerrainLight {
    chunks: HashMap<ChunkPos, Arc<ChunkLight>>,
}

impl TerrainLight {
    /// Chunk `pos`'s light, shared.
    #[must_use]
    pub fn shared_chunk(&self, pos: ChunkPos) -> Option<&Arc<ChunkLight>> {
        self.chunks.get(&pos)
    }

    /// The light of cell `pos`; `None` when its chunk's is not published.
    #[must_use]
    pub fn light(&self, pos: BlockPos) -> Option<Light> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk).map(|light| light.get(local))
    }

    /// Takes the chunks a result published: a new light, or `None` for a chunk gone.
    pub fn publish(&mut self, chunks: Vec<(ChunkPos, Option<Arc<ChunkLight>>)>) {
        for (pos, light) in chunks {
            match light {
                Some(light) => self.chunks.insert(pos, light),
                None => self.chunks.remove(&pos),
            };
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<TerrainLight>()
        .init_resource::<LightWorker>()
        .init_resource::<LightMode>()
        .add_systems(
            Update,
            apply_light_results
                .run_if(resource_exists::<Blocks>)
                .in_set(crate::schedule::ClientSet::Terrain)
                .before(crate::terrain::meshing::run_meshing),
        );
    crate::session::reset_on_leave::<TerrainLight>(app);
    // Its thread stops with the session (dropped, never joined).
    crate::session::reset_on_leave::<LightWorker>(app);
}

/// Once a frame, after the world's writes (`net::world_sync`, `player::control`): hands the
/// frame's light events to the engine and takes what it published, never waiting; a chunk
/// whose arrival's light landed is queued for meshing (with its neighbours), the chunks whose
/// blocks changed are remeshed together in this frame (no seam; their moving parts set off for
/// where their new state holds them, ADR 0059), and the other chunks whose
/// light changed asynchronously, their old mesh shown meanwhile. A dead light thread ends the
/// session.
pub fn apply_light_results(
    mode: Res<'_, LightMode>,
    blocks: Res<'_, Blocks>,
    world: Res<'_, VoxelWorld>,
    mut worker: ResMut<'_, LightWorker>,
    mut light: ResMut<'_, TerrainLight>,
    mut chunks: ChunkMeshes<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    let landed = match worker.exchange(*mode, &blocks) {
        Ok(landed) => landed,
        Err(error) => {
            error!(%error, "the terrain's light cannot follow its blocks: leaving the session");
            crate::session::notify(&mut commands, "the light thread stopped".to_owned());
            commands.trigger(LeaveSession);
            return;
        }
    };
    let mut relit = std::collections::BTreeSet::new();
    for result in landed.results {
        light.publish(result.chunks);
        relit.extend(result.remesh);
    }
    for pos in landed.arrived {
        chunks.queue.chunk_loaded(pos);
    }
    // Before the meshes that show them on their way.
    if chunks.draws() {
        chunks.follow(&landed.written, &blocks);
    }
    chunks.remesh_now(landed.now.iter().copied(), &world, &blocks, &light);
    for pos in relit.difference(&landed.now) {
        chunks.queue.mesh_again(*pos);
    }
}

/// The client's chunks as the light engine reads them (a chunk at a time, in
/// `game_voxel`): a chunk not loaded is `None`.
pub struct WorldChunks<'a>(pub &'a VoxelWorld);

impl ChunkSource for WorldChunks<'_> {
    fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
        self.0.chunk(pos).map(|blocks| ChunkCells {
            blocks,
            seconds: self.0.second_layer(pos).map(|layer| &**layer),
            fluids: self.0.fluid_layer(pos).map(|layer| &**layer),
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
    pub fn collect(light: &TerrainLight, center: ChunkPos) -> Self {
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
        let mut mirror = TerrainLight::default();
        mirror.publish(
            [-1, 0]
                .map(|x| {
                    let pos = ChunkPos::new(x, 0, 0);
                    (pos, light.shared_chunk(pos).cloned())
                })
                .to_vec(),
        );
        let hood = LightHood::collect(&mirror, ChunkPos::new(0, 0, 0));
        // A held chunk under the open sky: the engine's 15.
        assert_eq!(hood.light_at(BlockPos::new(-1, 3, 3)), [0, 0, 0, 15]);
        // Not held, inside the world: dark.
        assert_eq!(hood.light_at(BlockPos::new(40, 3, 3)), [0; 4]);
        // Above the world: the open sky.
        let top = ChunkPos::new(0, 15, 0);
        let high = LightHood::collect(&mirror, top);
        assert!(!top.offset(0, 1, 0).is_in_world(), "the world's top layer");
        assert_eq!(
            high.light_at(top.offset(0, 1, 0).block(Default::default())),
            [0, 0, 0, 15]
        );
    }
}
