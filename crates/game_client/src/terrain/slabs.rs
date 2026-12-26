//! GPU mesh slabs (stage 4 of `research_notes/Rendering performance/view_distance_scaling.md`):
//! the size and growth of the shared vertex and index buffers every chunk mesh lives in.
//!
//! Bevy 0.20.1 packs the meshes of one vertex layout into "slabs" (`bevy_render`
//! `slab_allocator.rs`): a slab starts at `min_slab_size`, and when a mesh does not fit it
//! grows by `growth_factor` up to `max_slab_size`, each growth allocating a new GPU buffer
//! and copying the whole old one into it (`reallocate_slab`), then re-preparing every mesh
//! it holds (`displaced_keys`). With Bevy's defaults (1 MiB, ×1.5, 512 MiB) a view distance
//! of 32 (over 1 GiB of terrain vertices and indices) grows each slab about 16
//! times, the last copies moving 230–340 MiB in one frame: hitches while the world fills
//! after a view distance step. A full slab is never copied: the allocator opens a new one.
//!
//! The client's defaults (`MeshingSettings`): 8 MiB, ×2, 256 MiB. A terrain slab fills in 5
//! copies (8 → 16 → 32 → 64 → 128 → 256 MiB, the largest 128 MiB), then another is opened.
//! Costs: every vertex layout (terrain, characters, each index format) starts with an 8 MiB
//! buffer instead of 1 MiB (a few tens of MiB of video memory at most), up to half of the last
//! growing slab of each layout stays unused (≤ 128 MiB for the terrain).
//!
//! Nor may slabs be small, for they are many then: Bevy draws together the meshes that share
//! their slab of vertices and their slab of indices, and for each such pair, every frame, writes
//! tables, binds them twice and runs compute jobs. At view distance 32 (flights over the scene
//! `land`, 2026-12-26), slabs of at most 128 MiB were 33 and the mean frame 8.7 to 9.4 ms; of 256,
//! 21 and 7.6 ms, for the same meshes and 300 MiB more of the card, no frame standing out where
//! one of them grew. Of 512, the game went past a memory limit of 5 GiB and lost view distance.
//!
//! What a slab takes from the card is decided one level lower: wgpu puts buffers in blocks of
//! memory, and gives a block back only once nothing is left in it. It also makes every vertex
//! buffer a few bytes longer than asked, so a slab of exactly 128 MiB did not fit twice in a
//! block of 256: half of the memory the game took was empty (3.6 GiB for 1.9 in use at view
//! distance 32, which filled an 8 GiB card). So a slab is slightly smaller than its size in the
//! settings ([`trimmed`]), and a block is as large as the largest slab ([`block_mib`]): a full
//! slab has a block to itself, given back with it.

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::mesh::allocator::MeshAllocatorSettings;
use bevy::render::slab_allocator::SlabAllocatorSettings;

use super::meshing::MeshingSettings;

/// Bytes per MiB.
const MIB: u64 = 1024 * 1024;

/// `mib` in bytes, less a 2,048th: what a slab of that size asks for, so that it still fits a
/// block of `mib` once wgpu has lengthened it. In proportion, so that doubling the smallest
/// slab reaches the largest one without a last tiny growth.
fn trimmed(mib: u64) -> u64 {
    mib * MIB - mib * MIB / 2048
}

/// The size, in MiB, of the blocks of memory wgpu takes from the card, for slabs of these
/// settings: the largest slab's, within wgpu's 4 to 256.
pub fn block_mib(settings: &MeshingSettings) -> u64 {
    slab_mib(settings).1.min(256)
}

/// The smallest and the largest slab, in MiB, clamped.
fn slab_mib(settings: &MeshingSettings) -> (u64, u64) {
    let min = u64::from(settings.mesh_slab_min_mib.clamp(1, 256));
    let max = u64::from(settings.mesh_slab_max_mib.clamp(8, 512)).max(min);
    (min, max)
}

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
/// of 1 or less, which would never grow, is ×2), each size [`trimmed`]. The large-mesh threshold stays Bevy's.
pub fn slab_settings(settings: &MeshingSettings) -> SlabAllocatorSettings {
    let (min, max) = slab_mib(settings);
    let growth = if settings.mesh_slab_growth > 1.0 {
        f64::from(settings.mesh_slab_growth.clamp(1.1, 4.0))
    } else {
        2.0
    };
    SlabAllocatorSettings {
        min_slab_size: trimmed(min),
        max_slab_size: trimmed(max),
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
        assert_eq!(defaults.min_slab_size, trimmed(8));
        assert_eq!(defaults.max_slab_size, trimmed(256));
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
        assert_eq!(bad.min_slab_size, trimmed(256));
        assert_eq!(bad.max_slab_size, trimmed(256), "never below the minimum");
        assert_eq!(bad.growth_factor, 2.0);
        let flat = slab_settings(&MeshingSettings {
            mesh_slab_growth: 1.0,
            ..MeshingSettings::default()
        });
        assert_eq!(flat.growth_factor, 2.0, "a factor of 1 would never grow");
    }

    /// The sizes a slab of the default settings takes as it grows, as Bevy computes them
    /// (`GeneralSlab::grow_if_necessary`), each with what wgpu adds to a vertex buffer
    /// (wgpu-core's `create_buffer`: one byte, then a multiple of 4). Before the sizes were
    /// trimmed, each went past its power of two, and a full slab took two blocks' worth.
    #[test]
    fn a_growing_slab_always_fits_its_power_of_two() {
        let settings = MeshingSettings::default();
        let slab = slab_settings(&settings);
        for slot in [4, 12] {
            let last = slab.max_slab_size / slot;
            let mut slots = slab.min_slab_size.div_ceil(slot);
            let mut sizes = Vec::new();
            loop {
                let buffer = (slots * slot + 1).next_multiple_of(4);
                sizes.push(buffer.div_ceil(MIB));
                assert!(buffer <= buffer.div_ceil(MIB) * MIB);
                if slots == last {
                    break;
                }
                slots = ((slots as f64 * slab.growth_factor).ceil() as u64).min(last);
            }
            assert_eq!(sizes, [8, 16, 32, 64, 128, 256], "{slot} bytes a slot");
            assert_eq!(sizes.last(), Some(&block_mib(&settings)), "a block each");
        }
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
        assert_eq!(settings.slab_allocator_settings.min_slab_size, trimmed(4));
    }
}
