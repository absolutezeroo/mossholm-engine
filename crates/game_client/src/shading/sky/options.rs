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

choices! {
    /// How far around what falls from the sky is drawn.
    pub enum Precipitation {
        Off = "off";
        #[default]
        Near = "near";
        Far = "far";
    }
}

impl Precipitation {
    /// In blocks; `None`: not at all.
    #[must_use]
    pub fn reach(self) -> Option<i32> {
        match self {
            Self::Off => None,
            Self::Near => Some(5),
            Self::Far => Some(Self::MOST),
        }
    }

    pub const MOST: i32 = 10;
}

choices! {
    /// What is seen of a strike.
    pub enum Flashes {
        Off = "off";
        #[default]
        Reduced = "reduced";
        Full = "full";
    }
}

/// The `sky` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SkySettings {
    pub clouds: Clouds,
    /// How far clouds are drawn, in blocks.
    pub cloud_distance: f32,
    pub precipitation: Precipitation,
    pub flashes: Flashes,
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
            precipitation: Precipitation::default(),
            flashes: Flashes::default(),
        }
    }
}
