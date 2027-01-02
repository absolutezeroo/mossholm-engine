//! What F3 shows, element by element ([`Entry`]): never, while F3 is open, or always ([`When`]). The player
//! chooses it on the Debug page of the options (F3+F6), and `client.ron` keeps it ([`Shown`]).
//!
//! An element is a line of the text, a graph, a panel or something drawn in the world: `debug` draws each.

use bevy::prelude::Resource;

use crate::fields::{SettingKey, choices};

/// The section of `client.ron` that holds [`Shown`].
pub const SECTION: &str = "debug_screen";

choices! {
    /// When an element of the debug screen is seen.
    pub enum When {
        #[default]
        Never = "never";
        WithF3 = "with_f3";
        Always = "always";
    }
}

impl When {
    /// Whether it is seen now, F3 being open or not.
    pub fn is_seen(self, f3_is_open: bool) -> bool {
        match self {
            Self::Never => false,
            Self::WithF3 => f3_is_open,
            Self::Always => true,
        }
    }
}

/// Declares, from one list, every element: its field in the file, its name here and when it is seen by default,
/// under the key of its group's title. The order is that of the page.
macro_rules! entries {
    ($( $group:literal { $( $field:ident: $entry:ident = $when:ident; )* } )*) => {
        /// An element of the debug screen.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Entry {
            $($($entry,)*)*
        }

        impl Entry {
            pub const ALL: &'static [Self] = &[$($(Self::$entry,)*)*];

            /// As the file writes it.
            pub fn field(self) -> &'static str {
                match self {
                    $($(Self::$entry => stringify!($field),)*)*
                }
            }

            /// The key of the title it is under.
            pub fn group(self) -> &'static str {
                match self {
                    $($(Self::$entry => $group,)*)*
                }
            }
        }

        /// The `debug_screen` section (INV-22): `Default` is the code default.
        #[derive(Resource, Clone, Debug, PartialEq, Eq)]
        pub struct Shown {
            $($(pub $field: When,)*)*
        }

        impl Default for Shown {
            fn default() -> Self {
                Self {
                    $($($field: When::$when,)*)*
                }
            }
        }

        impl Shown {
            pub fn when(&self, entry: Entry) -> When {
                match entry {
                    $($(Entry::$entry => self.$field,)*)*
                }
            }

            pub fn set(&mut self, entry: Entry, when: When) {
                match entry {
                    $($(Entry::$entry => self.$field = when,)*)*
                }
            }
        }
    };
}

entries! {
    "mossholm.options.debug.player" {
        coordinates: Coordinates = WithF3;
        block_and_chunk: BlockAndChunk = Never;
        facing: Facing = WithF3;
        velocity: Velocity = Never;
        movement: Movement = Never;
        fly_speed: FlySpeed = Never;
        holding: Holding = Never;
        inventory: Inventory = Never;
    }
    "mossholm.options.debug.world" {
        target: Target = WithF3;
        inspector: Inspector = Never;
        biome: Biome = WithF3;
        cave_biome: CaveBiome = WithF3;
        hour: Hour = WithF3;
        weather: Weather = WithF3;
    }
    "mossholm.options.debug.technical" {
        fps: Fps = WithF3;
        renderer: Renderer = Never;
        chunks: Chunks = WithF3;
        view_distance: ViewDistance = Never;
        far_view: FarView = Never;
        mesh_queue: MeshQueue = Never;
        tick: Tick = Never;
        connection: Connection = WithF3;
        server: Server = Never;
    }
    "mossholm.options.debug.graphs" {
        frame_graph: FrameGraph = Never;
        server_graph: ServerGraph = Never;
        mesh_graph: MeshGraph = Never;
    }
    "mossholm.options.debug.panels" {
        triangles: Triangles = Never;
        merging: Merging = Never;
        light: Light = Never;
        sounds: Sounds = Never;
        particles: Particles = Never;
    }
    "mossholm.options.debug.in_the_world" {
        chunk_borders: ChunkBorders = Never;
        collision_boxes: CollisionBoxes = Never;
        triangle_heat: TriangleHeat = Never;
        merged_faces: MergedFaces = Never;
        light_levels: LightLevels = Never;
        particle_alone: ParticleAlone = Never;
    }
}

impl Entry {
    /// The element that the setting `key` is of.
    pub fn of(key: SettingKey) -> Option<Self> {
        if key.section != SECTION {
            return None;
        }
        let mut all = Self::ALL.iter().copied();
        all.find(|entry| entry.field() == key.field)
    }

    pub fn key(self) -> SettingKey {
        SettingKey::new(SECTION, self.field())
    }

    /// Whether it is written in the text, not drawn apart.
    pub fn is_line(self) -> bool {
        !matches!(
            self,
            Self::FrameGraph
                | Self::ServerGraph
                | Self::MeshGraph
                | Self::Triangles
                | Self::Merging
                | Self::Light
                | Self::Sounds
                | Self::Particles
                | Self::ChunkBorders
                | Self::CollisionBoxes
                | Self::TriangleHeat
                | Self::MergedFaces
                | Self::LightLevels
                | Self::ParticleAlone
        )
    }
}

/// A choice made for every element at once.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    /// What the game starts with.
    Default,
    /// The frames alone stay on the screen while one plays: their number, and the time of each.
    Performance,
}

impl Preset {
    /// When `entry` is seen with it; `None` for its default.
    pub fn when(self, entry: Entry) -> Option<When> {
        let stays = matches!(entry, Entry::Fps | Entry::FrameGraph);
        (self == Self::Performance && stays).then_some(When::Always)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_is_seen_when_it_was_asked_for() {
        for (when, closed, open) in [
            (When::Never, false, false),
            (When::WithF3, false, true),
            (When::Always, true, true),
        ] {
            assert_eq!((when.is_seen(false), when.is_seen(true)), (closed, open));
        }
    }

    /// Closed, F3 leaves nothing on the screen of who changed nothing; open, it shows its text alone.
    #[test]
    fn by_default_nothing_stays_and_f3_shows_only_text() {
        let shown = Shown::default();
        for &entry in Entry::ALL {
            assert!(!shown.when(entry).is_seen(false), "{entry:?}");
            assert!(
                entry.is_line() || !shown.when(entry).is_seen(true),
                "{entry:?}"
            );
        }
        assert!(
            Entry::ALL
                .iter()
                .any(|&entry| shown.when(entry).is_seen(true))
        );
    }

    #[test]
    fn an_element_is_found_by_its_setting_and_changed_alone() {
        for &entry in Entry::ALL {
            assert_eq!(Entry::of(entry.key()), Some(entry));
            let mut shown = Shown::default();
            shown.set(entry, When::Always);
            let changed = Entry::ALL
                .iter()
                .copied()
                .filter(|&other| shown.when(other) == When::Always);
            assert_eq!(changed.collect::<Vec<_>>(), [entry]);
        }
        assert_eq!(Entry::of(SettingKey::new("debug", "fps")), None);
        assert_eq!(Entry::of(SettingKey::new(SECTION, "none")), None);
    }

    #[test]
    fn the_performance_preset_keeps_the_frames_on_the_screen() {
        let stays = |preset: Preset| {
            let all = Entry::ALL.iter().copied();
            all.filter(|&entry| preset.when(entry).is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(stays(Preset::Default), []);
        assert_eq!(stays(Preset::Performance), [Entry::Fps, Entry::FrameGraph]);
    }
}
