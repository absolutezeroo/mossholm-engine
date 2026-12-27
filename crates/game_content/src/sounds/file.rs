//! A sound, a set of sounds and an ambience as their files write them.

use serde::Deserialize;

use super::places::{Band, FallsAs, Near};
use crate::between::Between;

/// What a sound is part of: the player sets how loud each is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// What happens to blocks, and what they do.
    #[default]
    Blocks,
    /// What players do.
    Players,
    /// What creatures do.
    Creatures,
    /// The sounds of a place.
    Places,
    Weather,
    /// The menus.
    Interface,
    Music,
}

impl Category {
    pub const ALL: [Self; 7] = [
        Self::Blocks,
        Self::Players,
        Self::Creatures,
        Self::Places,
        Self::Weather,
        Self::Interface,
        Self::Music,
    ];
}

/// A sound: `assets/sounds/<name>.ron`. It plays one of its recordings each time, never the same twice in
/// a row when it has several.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundFile {
    /// Its recordings, `name` for `assets/audio/<name>.ogg` of this pack or `pack:name` for one of a pack
    /// it depends on: 1 to 32. Ogg Vorbis, at most 1 MiB and 120 seconds, 8 to 48 kHz; one channel for
    /// what comes from somewhere, two for what is all around.
    pub files: Vec<String>,
    /// How loud, 0 to 4: one number, or two to draw between each time. 1 is the recording as it is.
    #[serde(default = "whole")]
    pub volume: Between,
    /// How high and fast, 0.25 to 4: 2 is an octave higher.
    #[serde(default = "whole")]
    pub pitch: Between,
    /// From how far it is heard, 1 to 128 blocks.
    #[serde(default = "near")]
    pub heard_from: f32,
    /// What it is part of: how loud the player wants it.
    #[serde(default)]
    pub category: Category,
    /// How many of it are heard at once, 1 to 16: the next one takes the place of the oldest.
    #[serde(default = "some")]
    pub at_once: usize,
    /// Whoever does not hear it comes to harm. When as many sounds as there may be are heard, room is kept for
    /// these, and one of the others gives way to it, however loud.
    #[serde(default)]
    pub warns: bool,
    /// How much of it the place gives back, 0 to 2: 0 has no echo, 1 is as any other.
    #[serde(default = "one")]
    pub echoes: f32,
    /// How much walls take of it, 0 to 2: 0 goes through them, 1 is as any other.
    #[serde(default = "one")]
    pub muffled: f32,
    /// What it is in words, for who reads the sounds: the key of a text (`mymod.sound.opens`). Several sounds
    /// may say the same, one for each material. Left out, nothing is written for it.
    #[serde(default)]
    pub says: Option<String>,
    /// The sound of a pack this one depends on that it takes the place of, everywhere.
    #[serde(default)]
    pub replaces: Option<String>,
}

const fn whole() -> Between {
    Between::one(1.0)
}

const fn near() -> f32 {
    16.0
}

const fn some() -> usize {
    4
}

const fn one() -> f32 {
    1.0
}

/// What a kind of block sounds like: `assets/sound_sets/<name>.ron`. Each list names sounds, `name` or
/// `pack:name`, all started together. A list left out is that of the event it is like (`jumped` and
/// `climbed` are like `stepped`, `crashed` like `landed`), else the engine pack's; an empty one, `[]`, is
/// silence.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SetFile {
    /// When one is broken.
    pub broken: Option<Vec<String>>,
    /// When one is placed.
    pub placed: Option<Vec<String>>,
    /// Again and again while one is being mined.
    pub struck: Option<Vec<String>>,
    /// When someone walks on one.
    pub stepped: Option<Vec<String>>,
    /// When someone jumps from one.
    pub jumped: Option<Vec<String>>,
    /// When someone falls on one: the harder, the louder.
    pub landed: Option<Vec<String>>,
    /// When someone climbs along one.
    pub climbed: Option<Vec<String>>,
    /// When someone gets into it, for a fluid.
    pub entered: Option<Vec<String>>,
    /// When someone gets out of it, for a fluid.
    pub left: Option<Vec<String>>,
    /// When someone swims in it, for a fluid.
    pub swum: Option<Vec<String>>,
    /// When a structure of it breaks away and begins to come down.
    pub cracked: Option<Vec<String>>,
    /// When it lands, after it came down.
    pub crashed: Option<Vec<String>>,
    /// When it is pushed.
    pub pushed: Option<Vec<String>>,
    /// How much a whole block of it takes of a sound that goes through it, 0 to 8: 0 nothing, 1 as a
    /// hard, full block, 2 muffles as two would.
    pub muffles: f32,
    /// How much it gives back of a sound that hits it, 0 to 1: a cave of what gives much back rings.
    pub echoes: f32,
    /// The set of a pack this one depends on that it takes the place of.
    pub replaces: Option<String>,
}

impl Default for SetFile {
    fn default() -> Self {
        Self {
            broken: None,
            placed: None,
            struck: None,
            stepped: None,
            jumped: None,
            landed: None,
            climbed: None,
            entered: None,
            left: None,
            swum: None,
            cracked: None,
            crashed: None,
            pushed: None,
            muffles: 1.0,
            echoes: 0.5,
            replaces: None,
        }
    }
}

/// A sound of a place: `assets/ambiences/<name>.ron`. It is there as much as all it says holds, each part
/// giving way little by little (`fade`), and comes and goes over `fade_s`.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbienceFile {
    /// The sound, `name` or `pack:name`. It goes on without an end, all around, unless `every_s` is said.
    pub sound: String,
    /// How loud at most, 0 to 4, over the sound's own.
    #[serde(default = "one")]
    pub volume: f32,
    /// Now and then instead of all the time: the seconds between two, 0.2 to 3600.
    #[serde(default)]
    pub every_s: Option<Between>,
    /// With `every_s`: how far from the player it comes from, 1 to 96 blocks, somewhere the air goes.
    #[serde(default)]
    pub around: Option<Between>,
    /// The biomes it is in, `pack:name`: as much as they are near. Every one when left out.
    #[serde(default)]
    pub biomes: Vec<String>,
    /// The biomes it is not in.
    #[serde(default)]
    pub not_biomes: Vec<String>,
    /// The weathers it is in, `pack:name`: it comes and goes with them. Every one when left out.
    #[serde(default)]
    pub weathers: Vec<String>,
    /// Only where something falls from the sky, this way, and as much as it falls: `warm` or `cold`.
    #[serde(default)]
    pub falls: Option<FallsAs>,
    /// From an hour to another, 0 to 24, past midnight if the second is before the first.
    #[serde(default)]
    pub hours: Option<(f32, f32)>,
    /// How long it takes to come and go around `hours`, 0 to 6 hours.
    #[serde(default = "half")]
    pub hours_fade: f32,
    /// How open to the sky the place is: 0 shut in, 1 on open land.
    #[serde(default)]
    pub open: Option<Band>,
    /// How much room there is around: 0 none, 1 a very large place.
    #[serde(default)]
    pub room: Option<Band>,
    /// The height the player is at, in blocks.
    #[serde(default)]
    pub height: Option<Band>,
    /// How far under what covers the player here, land or roof, in blocks up to its top: 0 under the open
    /// sky.
    #[serde(default)]
    pub under: Option<Band>,
    /// The light of the sky here, 0 to 15, whatever the hour.
    #[serde(default)]
    pub sky_light: Option<Band>,
    /// The blocks or fluids there must be around, all of these.
    #[serde(default)]
    pub near: Vec<Near>,
    /// The fluid the player's head is in, `pack:name`. Left out: in none; what is heard in the air is
    /// not under a fluid.
    #[serde(default)]
    pub in_fluid: Option<String>,
    /// How much of the other ambiences it takes away while it is there, 0 to 1.
    #[serde(default)]
    pub quiets: f32,
    /// How long it takes to come and to go, 0.05 to 60 seconds.
    #[serde(default = "seconds")]
    pub fade_s: f32,
    /// The ambience of a pack this one depends on that it takes the place of.
    #[serde(default)]
    pub replaces: Option<String>,
}

const fn half() -> f32 {
    0.5
}

const fn seconds() -> f32 {
    3.0
}
