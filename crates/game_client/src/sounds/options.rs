//! What the player says of the sounds, whatever the packs play ([`SoundSettings`]).

use bevy::prelude::*;
use game_content::sounds::Category;

use super::acoustics::echo::Quality;
use crate::settings::fields::choices;

choices! {
    /// How well what a place gives back of a sound is worked out.
    pub enum Echoes {
        Off = "off";
        Reduced = "reduced";
        #[default]
        Full = "full";
    }
}

impl Echoes {
    #[must_use]
    pub fn quality(self) -> Option<Quality> {
        let (lines, turns) = match self {
            Self::Off => return None,
            Self::Reduced => (12, 2),
            Self::Full => (24, 4),
        };
        Some(Quality { lines, turns })
    }
}

/// The `sounds` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SoundSettings {
    /// How loud everything is, then each category: 1 is as the packs say, 0 is silent.
    pub master: f32,
    pub blocks: f32,
    pub players: f32,
    pub creatures: f32,
    pub places: f32,
    pub weather: f32,
    pub interface: f32,
    pub music: f32,
    pub echoes: Echoes,
    /// What is between a sound and the ear muffles it.
    pub walls: bool,
    /// Silent while the window is not in front.
    pub only_in_front: bool,
    /// The most at once: the faintest give way.
    pub most: usize,
    /// The share of them that only what warns takes.
    pub kept_for_warnings: f32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            master: 1.0,
            blocks: 1.0,
            players: 1.0,
            creatures: 1.0,
            places: 1.0,
            weather: 1.0,
            interface: 1.0,
            music: 1.0,
            echoes: Echoes::default(),
            walls: true,
            only_in_front: true,
            most: 48,
            kept_for_warnings: 0.1,
        }
    }
}

/// What a slider asks for, as loudness: an ear hears half of it about half as loud.
fn heard(slider: f32) -> f32 {
    slider * slider
}

impl SoundSettings {
    /// How many sounds that do not warn are heard at once at most.
    #[must_use]
    pub fn most_others(&self) -> usize {
        let kept = (self.most as f32 * self.kept_for_warnings).round();
        self.most.saturating_sub(kept as usize)
    }

    /// How loud everything is, 0 to 1.
    #[must_use]
    pub fn whole(&self) -> f32 {
        heard(self.master)
    }

    /// How loud `category` is, 0 to 1.
    #[must_use]
    pub fn of(&self, category: Category) -> f32 {
        heard(match category {
            Category::Blocks => self.blocks,
            Category::Players => self.players,
            Category::Creatures => self.creatures,
            Category::Places => self.places,
            Category::Weather => self.weather,
            Category::Interface => self.interface,
            Category::Music => self.music,
        })
    }
}
