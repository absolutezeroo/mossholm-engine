//! Far tile meshes (ADR 0046): a held tile is meshed on the `AsyncComputeTaskPool`
//! (`game_voxel::mesh_surface_tile`, then each slice into the terrain's packed vertex by
//! `chunks::to_bevy_mesh`: positions 0 to 32 in samples, the same 12-byte layout and `u32`
//! indices as every chunk, so the tiles share the chunks' GPU mesh buffers and culling), at most
//! `FarViewSettings::max_tile_meshes_in_flight` tasks at once, in arrival order (the server's
//! nearest first); at most `max_tile_uploads_per_frame` results are put in the scene a frame.
//! A result whose tile was replaced or unloaded meanwhile is dropped (`FarTiles::take_finished`).

use bevy::{prelude::*, tasks::AsyncComputeTaskPool};
use game_voxel::{BlockAppearances, SurfaceTile, TileKey, mesh_surface_tile};

use super::tiles::{FarTiles, SliceSpawn, TileMeshes};
use super::{FarMaterial, FarViewSettings};
use crate::terrain::chunks::{Appearances, to_bevy_mesh};
use crate::terrain::culling::GpuCulling;

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        run_far_meshing.in_set(crate::schedule::ClientSet::Terrain),
    );
}

/// The meshes of tile `key`: one per vertical slice holding a face, in the terrain's packed
/// vertex (local positions in samples; the slice's entity scales them by the tile's cell).
pub fn build_tile_meshes(tile: &SurfaceTile, key: TileKey, looks: &BlockAppearances) -> TileMeshes {
    mesh_surface_tile(tile, key, looks)
        .into_iter()
        .filter_map(|slice| to_bevy_mesh(slice.mesh, looks).map(|mesh| (slice.slice, mesh)))
        .collect()
}

/// Uploads what finished since the last frame, then starts tasks for the tiles waiting.
pub fn run_far_meshing(
    mut tiles: ResMut<'_, FarTiles>,
    settings: Res<'_, FarViewSettings>,
    appearances: Res<'_, Appearances>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    material: Option<Res<'_, FarMaterial>>,
    culling: Option<Res<'_, GpuCulling>>,
    mut commands: Commands<'_, '_>,
) {
    tiles.collect_finished();
    let spawn = SliceSpawn {
        material: material.as_ref().map(|material| &material.0),
        gpu_culling: culling
            .as_ref()
            .is_some_and(|culling| culling.is_supported()),
    };
    for _ in 0..settings.max_tile_uploads_per_frame.max(1) {
        let Some(done) = tiles.take_finished() else {
            break;
        };
        tiles.show(done, &mut meshes, &mut commands, &spawn);
    }
    while tiles.in_flight() < settings.max_tile_meshes_in_flight.max(1) {
        let Some((key, revision, tile)) = tiles.next_to_mesh() else {
            break;
        };
        let looks = std::sync::Arc::clone(&appearances.0);
        let task =
            AsyncComputeTaskPool::get().spawn(async move { build_tile_meshes(&tile, key, &looks) });
        tiles.start(key, revision, task);
    }
}
