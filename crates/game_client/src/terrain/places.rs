//! The places the work behind the frame shares (ADR 0089): the chunk meshes, the light and the far
//! view here, and in single player the server's chunks and far tiles, which are given the same ones.

use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::available_parallelism;
use game_work::Places;

use super::meshing::MeshingSettings;

/// The process's places. The `game` binary hands a clone to the server it starts.
#[derive(Resource, Clone, Debug)]
pub struct WorkPlaces(pub Arc<Places>);

impl WorkPlaces {
    /// How many [`MeshingSettings::background_places`] asks for on this machine.
    pub fn wanted(settings: &MeshingSettings) -> usize {
        match settings.background_places {
            0 => Places::automatic(available_parallelism()),
            places => places,
        }
    }

    /// Those of `settings`.
    pub fn of(settings: &MeshingSettings) -> Self {
        Self(Arc::new(Places::new(Self::wanted(settings))))
    }
}

impl Default for WorkPlaces {
    /// No limit: an app without the chunk meshes (tests).
    fn default() -> Self {
        Self(Arc::new(Places::new(usize::MAX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_the_machine_unless_the_settings_say() {
        let mut settings = MeshingSettings::default();
        let half = (available_parallelism() / 2).max(1);
        assert_eq!(WorkPlaces::of(&settings).0.most(), half);
        settings.background_places = 3;
        assert_eq!(WorkPlaces::of(&settings).0.most(), 3);
    }

    /// Whichever plugin comes first, the settings' places are the app's.
    #[test]
    fn the_settings_places_win_over_the_default_ones() {
        let mut app = App::new();
        app.insert_resource(MeshingSettings {
            background_places: 3,
            ..default()
        })
        .init_resource::<WorkPlaces>();
        crate::terrain::meshing::plugin(&mut app);
        app.init_resource::<WorkPlaces>();
        assert_eq!(app.world().resource::<WorkPlaces>().0.most(), 3);
    }
}
