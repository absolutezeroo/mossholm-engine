//! GPU mesh slabs (stage 4 of `research_notes/Rendering performance/view_distance_scaling.md`):
//! the size and growth of the shared vertex and index buffers every chunk mesh lives in.
//!
//! Bevy 0.20.1 packs the meshes of one vertex layout into "slabs" (`bevy_render`
//! `slab_allocator.rs`): a slab starts at `min_slab_size`, and when a mesh does not fit it
//! grows by `growth_factor` up to `max_slab_size`, each growth allocating a new GPU buffer
//! and copying the whole old one into it (`reallocate_slab`), then re-preparing every mesh
//! it holds (`displaced_keys`). With Bevy's defaults (1 MiB, ×1.5, 512 MiB) a view distance
//! of 32 (~600–750 MB of terrain vertices and indices, estimate) grows each slab about 16
//! times, the last copies moving 230–340 MiB in one frame: hitches while the world fills
//! after a view distance step. A full slab is never copied: the allocator opens a new one.
//!
//! The client's defaults (`MeshingSettings`): 8 MiB, ×2, 128 MiB. A terrain slab fills in 4
//! copies (8 → 16 → 32 → 64 → 128 MiB, 120 MiB copied in all, the largest 64 MiB), then new
//! slabs are opened without any copy. Costs: every vertex layout (terrain, grass, characters,
//! each index format) starts with an 8 MiB buffer instead of 1 MiB (a few tens of MiB of
//! video memory at most), up to half of the last growing slab of each layout stays unused
//! (≤ 64 MiB for the terrain), and a radius 32 world needs about 6 terrain slabs instead of
//! 2, one more multi-draw each per pass (negligible next to the copies).

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::mesh::allocator::MeshAllocatorSettings;
use bevy::render::slab_allocator::SlabAllocatorSettings;

use super::meshing::MeshingSettings;

/// Bytes per MiB.
const MIB: u64 = 1024 * 1024;

/// Windowed app only (needs the render sub-app): gives the render world's mesh allocator the
/// slab sizes of `MeshingSettings`, read at start-up (the settings are inserted before any
/// plugin is built).
pub fn plugin(app: &mut App) {
    let settings = app
        .world()
        .get_resource::<MeshingSettings>()
        .cloned()
        .unwrap_or_default();
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.insert_resource(MeshAllocatorSettings {
            slab_allocator_settings: slab_settings(&settings),
            ..default()
        });
    }
}

/// The slab sizes from the settings, clamped where used (the file's values are validated
/// already): a minimum of 1 to 256 MiB, a maximum of 8 to 512 MiB and at least the minimum
/// (512 MiB is Bevy's own default ceiling), a growth factor of 1.1 to 4 (a NaN or a factor
/// of 1 or less, which would never grow, is ×2). The large-mesh threshold stays Bevy's.
pub fn slab_settings(settings: &MeshingSettings) -> SlabAllocatorSettings {
    let min = u64::from(settings.mesh_slab_min_mib.clamp(1, 256)) * MIB;
    let max = (u64::from(settings.mesh_slab_max_mib.clamp(8, 512)) * MIB).max(min);
    let growth = if settings.mesh_slab_growth > 1.0 {
        f64::from(settings.mesh_slab_growth.clamp(1.1, 4.0))
    } else {
        2.0
    };
    SlabAllocatorSettings {
        min_slab_size: min,
        max_slab_size: max,
        growth_factor: growth,
        ..SlabAllocatorSettings::default()
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::SubApp;

    use super::*;

    #[test]
    fn defaults_and_bad_values() {
        let defaults = slab_settings(&MeshingSettings::default());
        assert_eq!(defaults.min_slab_size, 8 * MIB);
        assert_eq!(defaults.max_slab_size, 128 * MIB);
        assert_eq!(defaults.growth_factor, 2.0);
        assert_eq!(
            defaults.large_threshold,
            SlabAllocatorSettings::default().large_threshold
        );
        let bad = slab_settings(&MeshingSettings {
            mesh_slab_min_mib: 1000,
            mesh_slab_max_mib: 0,
            mesh_slab_growth: f32::NAN,
            ..MeshingSettings::default()
        });
        assert_eq!(bad.min_slab_size, 256 * MIB);
        assert_eq!(bad.max_slab_size, 256 * MIB, "never below the minimum");
        assert_eq!(bad.growth_factor, 2.0);
        let flat = slab_settings(&MeshingSettings {
            mesh_slab_growth: 1.0,
            ..MeshingSettings::default()
        });
        assert_eq!(flat.growth_factor, 2.0, "a factor of 1 would never grow");
    }

    /// The render world gets the settings the app was started with.
    #[test]
    fn the_render_world_gets_the_slab_settings() {
        let mut app = App::new();
        app.insert_sub_app(RenderApp, SubApp::new());
        app.insert_resource(MeshingSettings {
            mesh_slab_min_mib: 4,
            ..MeshingSettings::default()
        });
        plugin(&mut app);
        let render = app.sub_app(RenderApp);
        let settings = render.world().resource::<MeshAllocatorSettings>();
        assert_eq!(settings.slab_allocator_settings.min_slab_size, 4 * MIB);
    }
}
