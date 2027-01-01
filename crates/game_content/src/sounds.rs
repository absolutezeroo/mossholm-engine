//! The sounds of a set of packs (ADR 0084): each sound (`assets/sounds/<name>.ron`, [`Sound`]) and its
//! recordings (`assets/audio/<name>.ogg`), what a kind of block sounds like
//! (`assets/sound_sets/<name>.ron`, [`SoundSet`]), what a block says of its own in its appearance file
//! ([`SoundsOfBlock`]), and the sounds of a place (`assets/ambiences/<name>.ron`, [`Ambience`]). Read by
//! the client alone, checked by [`load_sounds`]: neither in the content hash nor read by a server, which
//! only says the name of a sound it has players hear.

mod bodies;
mod file;
mod load;
mod notes;
mod places;
mod resolve;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use crate::appearance::sounds::{
    ChangedSound, GivenSound, GoesOn, MAX_OWN, MAX_STARTED, OwnSounds, SoundEvent, SoundsOfBlock,
};
pub use bodies::{ClipSounds, PartSounds};
pub(crate) use bodies::{clip_problems, part_problems};
pub use file::{AmbienceFile, Category, SetFile, SoundFile};
pub use load::{SoundPack, load_sounds};
pub use places::{Ambience, Band, FallsAs, Near, NowAndThen};
pub use resolve::{BlockVoice, Sounding};

use crate::between::Between;
use crate::pack::ENGINE_PACK_ID;

pub use crate::blocks::MAX_EFFECT_NAME_BYTES as MAX_SOUND_NAME_BYTES;

/// The folder of a pack's recordings, from the pack's own.
pub const RECORDINGS: &str = "assets/audio";
/// The most bytes a recording has: what a server may send of one file.
pub const MAX_RECORDING_BYTES: usize = crate::assets::MAX_ASSET_FILE_BYTES as usize;
/// The most sounds a set of packs has.
pub const MAX_SOUNDS: usize = 4096;
/// The most sets of sounds.
pub const MAX_SETS: usize = 1024;
/// The most ambiences.
pub const MAX_AMBIENCES: usize = 256;
/// The most recordings of a sound.
pub const MAX_RECORDINGS: usize = 32;
/// The most entries of an ambience's `near`.
pub const MAX_NEAR: usize = 8;
/// The most bytes one file may have, checked before it is parsed.
pub const MAX_SOUND_FILE_BYTES: usize = 64 * 1024;

/// A sound, checked.
#[derive(Clone, PartialEq, Debug)]
pub struct Sound {
    /// `pack:name`: its own, where it took the place of another too.
    pub name: String,
    /// Its recordings, `pack:name`: another each time.
    pub files: Vec<String>,
    pub volume: Between,
    pub pitch: Between,
    /// From how far it is heard, in blocks.
    pub heard_from: f32,
    pub category: Category,
    /// How many of it are heard at once.
    pub at_once: usize,
    /// Room is kept for it among the others.
    pub warns: bool,
    /// How much of it the place gives back, and how much walls take of it: 1 as any other.
    pub echoes: f32,
    pub muffled: f32,
    /// What it is in words: the key of a text.
    pub says: Option<String>,
}

/// What a kind of block sounds like, checked.
#[derive(Clone, PartialEq, Debug)]
pub struct SoundSet {
    events: BTreeMap<SoundEvent, Vec<String>>,
    /// How much of a sound a whole block of it takes: 1 as a hard, full one would.
    pub muffles: f32,
    /// How much of a sound it gives back, 0 to 1.
    pub echoes: f32,
}

/// The sounds of a set of packs, and what each block says of its own.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sounds {
    /// By name, `pack:name`; under the name of one that another pack replaces is the other's.
    pub sounds: BTreeMap<String, Arc<Sound>>,
    pub sets: BTreeMap<String, Arc<SoundSet>>,
    /// By name; one that another pack replaces is not there.
    pub ambiences: BTreeMap<String, Arc<Ambience>>,
    /// By the block's name.
    pub blocks: BTreeMap<String, OwnSounds>,
    /// Each sound that another takes the place of, with that other: for who checks the packs ([`Self::notes`]).
    pub replaced: Vec<(Arc<Sound>, Arc<Sound>)>,
}

/// The set of a block that names none: the engine pack's.
pub const USUAL_SET: &str = "usual";

impl Sounds {
    /// Every recording the sounds play, by name.
    #[must_use]
    pub fn recordings(&self) -> BTreeSet<&str> {
        let files = self.sounds.values().flat_map(|sound| &sound.files);
        files.map(String::as_str).collect()
    }

    /// The set of the block `block`: the one it names, else the engine pack's.
    #[must_use]
    pub fn set_of(&self, block: &str) -> Option<&Arc<SoundSet>> {
        let named = self.blocks.get(block).and_then(|own| own.set.as_ref());
        named
            .and_then(|name| self.sets.get(name))
            .or_else(|| self.usual())
    }

    fn usual(&self) -> Option<&Arc<SoundSet>> {
        self.sets.get(&format!("{ENGINE_PACK_ID}:{USUAL_SET}"))
    }

    /// The names of what `event` of the block `block` starts: what the block says, else its set, else the
    /// engine pack's. One that says nothing of an event but something of the one it is like has that one's.
    fn names_at(&self, block: &str, event: SoundEvent) -> &[String] {
        let own = self.blocks.get(block).map(|own| &own.events);
        let set = self.set_of(block).map(|set| &set.events);
        let usual = self.usual().map(|set| &set.events);
        for events in [own, set, usual].into_iter().flatten() {
            let mut like = Some(event);
            while let Some(event) = like {
                if let Some(names) = events.get(&event) {
                    return names;
                }
                like = event.like();
            }
        }
        &[]
    }

    /// What `event` of the block `block` starts.
    #[must_use]
    pub fn at(&self, block: &str, event: SoundEvent) -> Vec<&Arc<Sound>> {
        let names = self.names_at(block, event).iter();
        names.filter_map(|name| self.sounds.get(name)).collect()
    }

    /// How much the block `block` takes of a sound, and how much it gives back.
    #[must_use]
    pub fn walls(&self, block: &str) -> (f32, f32) {
        let own = self.blocks.get(block);
        let set = self.set_of(block);
        let muffles = own
            .and_then(|own| own.muffles)
            .or(set.map(|set| set.muffles));
        let echoes = own.and_then(|own| own.echoes).or(set.map(|set| set.echoes));
        (muffles.unwrap_or(1.0), echoes.unwrap_or(0.5))
    }
}

#[cfg(test)]
mod tests;
