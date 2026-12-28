//! Bevy's grid of lights, kept as small as it goes: the client has no light of Bevy's (ADR 0044),
//! but Bevy prepares the grid of every camera all the same.
//!
//! By default it has the graphics card sort the lights, and for that makes two buffers anew each
//! frame and writes them whole, 256 KiB of room for the lights and up to 128 KiB of cells, all
//! zeros. They are written straight to memory shared with the card, which may be very slow: about
//! 50 of the 52 ms of a frame of the title on the owner's machine (2026-12-28, 7.5 MB/s, a GeForce
//! RTX 3060 Ti on Linux). With the lights sorted by the processor ([`plugin`]) in a grid of one
//! cell ([`GRID`]), a few bytes are left. A light added one day still lights: only its sorting is
//! coarse.

use bevy::light::cluster::{ClusterConfig, GlobalClusterSettings};
use bevy::prelude::*;

/// The grid of a camera. Not `ClusterConfig::None`: one cell is what a shader always finds.
pub(crate) const GRID: ClusterConfig = ClusterConfig::Single;

pub fn plugin(app: &mut App) {
    // Bevy writes its settings as its plugins finish, after every plugin is built: changed once
    // the app starts, before the first frame is drawn.
    app.add_systems(Startup, sort_on_the_processor);
}

/// Without a renderer there are no settings.
fn sort_on_the_processor(settings: Option<ResMut<'_, GlobalClusterSettings>>) {
    if let Some(mut settings) = settings {
        settings.gpu_clustering = None;
    }
}

#[cfg(test)]
mod tests {
    use bevy::light::cluster::GlobalClusterGpuSettings;

    use super::*;

    /// The settings Bevy makes on a card that can sort lights.
    #[test]
    fn the_card_is_not_asked_to_sort_lights() {
        let mut app = App::new();
        app.add_plugins(plugin);
        app.insert_resource(GlobalClusterSettings {
            supports_storage_buffers: true,
            clustered_decals_are_usable: true,
            gpu_clustering: Some(GlobalClusterGpuSettings {
                initial_z_slice_list_capacity: 1024,
                initial_index_list_capacity: 65_536,
            }),
            max_uniform_buffer_clusterable_objects: 204,
            view_cluster_bindings_max_indices: 16_384,
        });
        app.update();
        let settings = app.world().resource::<GlobalClusterSettings>();
        assert!(settings.gpu_clustering.is_none());
    }

    #[test]
    fn an_app_without_a_renderer_starts() {
        App::new().add_plugins(plugin).update();
    }
}
