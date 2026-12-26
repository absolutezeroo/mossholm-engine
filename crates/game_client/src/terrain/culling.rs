//! GPU-only frustum culling of chunk meshes: chunk entities get Bevy's `NoCpuCulling` (0.19+)
//! when the GPU culls meshes itself.
//!
//! With CPU culling, Bevy tests every chunk against every view each frame (the camera and
//! each shadow cascade), and a camera turn flips the `ViewVisibility` of the chunks entering
//! or leaving the frustum, which re-extracts them to the render world
//! (`extract_meshes_for_gpu_building` reacts to `Changed<ViewVisibility>`, bevy_pbr 0.20.1).
//! With `NoCpuCulling`, the CPU visibility systems of cameras and lights skip the entity, its
//! `ViewVisibility` follows `InheritedVisibility` only, and the GPU preprocessing pass culls it
//! against each view with the entity's `Aabb`. A chunk is then extracted when spawned or
//! remeshed, never because the camera turned.
//!
//! Except what is blended ([`Blended`]), which Bevy still culls on the CPU. It keeps those meshes in
//! one list from the farthest to the nearest, and each frame, on the render thread, sorts it whole,
//! and gives nearly each mesh a draw and a compute pass of its own (neighbours of the list are
//! rarely in one mesh slab), whether the camera sees it or not: more than a millisecond at view
//! distance 32 for water that takes the card some hundredths of one. Culled first, the list holds
//! what the camera looks towards alone. A turn extracts again those that come into view, few beside
//! the chunks.
//!
//! That `Aabb` is given with the mesh ([`fixed_bounds`]), not left to Bevy's `calculate_bounds`:
//! while any mesh changes, it looks up the mesh of every entity it follows, each frame.
//!
//! Only when the device supports GPU culling (`GpuPreprocessingMode::Culling`): without GPU
//! preprocessing (WebGL, the GL backend, some Android drivers) Bevy builds mesh uniforms on the
//! CPU and lists visible meshes from the CPU culling alone, so an entity with `NoCpuCulling`
//! would never be drawn; with preprocessing but no culling it would be drawn in every view,
//! unculled. The render world knows the mode (`GpuPreprocessingSupport`, created at
//! `RenderStartup` once the device exists) and the main world spawns the chunks, so the
//! answer crosses through [`GpuCulling`], one atomic shared by both worlds.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bevy::{
    camera::primitives::{Aabb, MeshAabb},
    camera::visibility::{NoAutoAabb, NoCpuCulling},
    prelude::*,
    render::{Render, RenderApp, batching::gpu_preprocessing::GpuPreprocessingSupport},
};

use super::chunks::{Blended, TerrainChunk};
use super::far::FarTileSlice;

const UNKNOWN: u8 = 0;
const UNSUPPORTED: u8 = 1;
const SUPPORTED: u8 = 2;

/// Whether the GPU frustum-culls meshes, as the render world found it. The same `Arc` is a
/// resource of both worlds: the render world writes it, the main world reads it. Unknown
/// until the render device exists, and absent headless: chunks keep Bevy's CPU culling then.
#[derive(Resource, Clone, Debug, Default)]
pub struct GpuCulling(Arc<AtomicU8>);

impl GpuCulling {
    /// Whether chunk entities may opt out of CPU culling.
    pub fn is_supported(&self) -> bool {
        // Relaxed: a lone flag, nothing else is published through it.
        self.0.load(Ordering::Relaxed) == SUPPORTED
    }

    /// Records the render world's answer; `None` while it has none.
    pub fn record(&self, culling_supported: Option<bool>) {
        let state = match culling_supported {
            None => UNKNOWN,
            Some(false) => UNSUPPORTED,
            Some(true) => SUPPORTED,
        };
        self.0.store(state, Ordering::Relaxed);
    }
}

/// The bounds of `mesh`, for the entity that draws it: what culls it, and what keeps Bevy from
/// looking for them itself (`NoAutoAabb`). Given again each time the mesh is replaced, whose
/// bounds are its own. A mesh of ours always has some (`chunks::packed_mesh`); an entity without
/// is never culled.
pub fn fixed_bounds(mesh: &Mesh) -> Option<(Aabb, NoAutoAabb)> {
    mesh.get_aabb().map(|bounds| (bounds, NoAutoAabb))
}

/// Windowed app only: needs the render sub-app.
pub fn plugin(app: &mut App) {
    let culling = GpuCulling::default();
    app.insert_resource(culling.clone()).add_systems(
        Update,
        opt_out_of_cpu_culling
            .run_if(gpu_culls)
            .in_set(crate::schedule::ClientSet::Scene),
    );
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .insert_resource(culling)
            .add_systems(Render, record_gpu_culling);
    }
}

/// Render world, every frame (one atomic store): so a device created late, or re-created,
/// is followed.
// ponytail: a device re-created without culling leaves `NoCpuCulling` on the chunks already
// spawned (drawn unculled, or not drawn without preprocessing); remove it here if render
// recovery ever lands on such a device.
fn record_gpu_culling(
    support: Option<Res<'_, GpuPreprocessingSupport>>,
    culling: Res<'_, GpuCulling>,
) {
    culling.record(support.map(|support| support.is_culling_supported()));
}

/// Run condition: the GPU culls meshes.
fn gpu_culls(culling: Res<'_, GpuCulling>) -> bool {
    culling.is_supported()
}

/// Chunks and far tile slices spawned before the render world answered (`ChunkMeshes::apply`
/// and `FarTiles::show` insert `NoCpuCulling` at spawn once it has): they opt out now, but what is
/// blended. Matches nothing afterwards.
fn opt_out_of_cpu_culling(
    mut commands: Commands<'_, '_>,
    chunks: Query<
        '_,
        '_,
        Entity,
        (
            Or<(With<TerrainChunk>, With<FarTileSlice>)>,
            Without<NoCpuCulling>,
            Without<Blended>,
        ),
    >,
) {
    for entity in &chunks {
        commands.entity(entity).insert(NoCpuCulling);
    }
}

#[cfg(test)]
mod gpu_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_is_shared_and_starts_unknown() {
        let main = GpuCulling::default();
        let render = main.clone();
        assert!(!main.is_supported(), "unknown: CPU culling");
        render.record(Some(true));
        assert!(main.is_supported());
        render.record(Some(false));
        assert!(!main.is_supported());
        render.record(None);
        assert!(!main.is_supported());
    }

    /// Chunks keep CPU culling until the GPU is known to cull, then every chunk opts out but what
    /// is blended, and only chunks do.
    #[test]
    fn chunks_opt_out_once_the_gpu_culls() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<GpuCulling>()
            .add_systems(Update, opt_out_of_cpu_culling.run_if(gpu_culls));
        let chunk = app.world_mut().spawn(TerrainChunk).id();
        let blended = app.world_mut().spawn((TerrainChunk, Blended)).id();
        let key = game_voxel::far::TileKey::new(1, 0, 0).expect("a tile in the world");
        let tile = app.world_mut().spawn(FarTileSlice { key, slice: 0 }).id();
        let other = app.world_mut().spawn(Transform::default()).id();
        app.update();
        assert!(!app.world().entity(chunk).contains::<NoCpuCulling>());

        app.world().resource::<GpuCulling>().record(Some(true));
        app.update();
        assert!(app.world().entity(chunk).contains::<NoCpuCulling>());
        assert!(app.world().entity(tile).contains::<NoCpuCulling>());
        assert!(!app.world().entity(other).contains::<NoCpuCulling>());
        assert!(!app.world().entity(blended).contains::<NoCpuCulling>());
    }
}
