//! What the player says of the sky, whatever the packs hang in it ([`SkySettings`]).

use bevy::prelude::*;

use crate::settings::fields::choices;

choices! {
    /// How clouds are drawn.
    pub enum Clouds {
        Off = "off";
        Flat = "flat";
        #[default]
        Boxes = "boxes";
    }
}

/// The `sky` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SkySettings {
    pub clouds: Clouds,
    /// How far clouds are drawn, in blocks.
    pub cloud_distance: f32,
}

impl SkySettings {
    /// The farthest clouds are drawn: past it, their pattern would need more copies than there are
    /// (`skies::clouds`).
    pub const MAX_CLOUD_DISTANCE: f32 = 1000.0;
}

impl Default for SkySettings {
    fn default() -> Self {
        Self {
            clouds: Clouds::default(),
            cloud_distance: Self::MAX_CLOUD_DISTANCE,
        }
    }
}
