//! What a block says of its sounds: its set, and what it has of its own over it.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{MAX_OWN, MAX_STARTED};
use crate::blocks::Condition;
use crate::checks::Checks;
use crate::particles::{Neighbour, need_problems};

/// What happens to a block that makes a sound.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum SoundEvent {
    Broken,
    Placed,
    Struck,
    Stepped,
    Jumped,
    Landed,
    Climbed,
    Entered,
    Left,
    Swum,
    Cracked,
    Crashed,
    Pushed,
}

impl SoundEvent {
    /// Its name in the files.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Broken => "broken",
            Self::Placed => "placed",
            Self::Struck => "struck",
            Self::Stepped => "stepped",
            Self::Jumped => "jumped",
            Self::Landed => "landed",
            Self::Climbed => "climbed",
            Self::Entered => "entered",
            Self::Left => "left",
            Self::Swum => "swum",
            Self::Cracked => "cracked",
            Self::Crashed => "crashed",
            Self::Pushed => "pushed",
        }
    }

    /// The event whose sounds it has when nothing is said of it.
    #[must_use]
    pub fn like(self) -> Option<Self> {
        match self {
            Self::Jumped | Self::Climbed => Some(Self::Stepped),
            Self::Left => Some(Self::Entered),
            Self::Crashed => Some(Self::Landed),
            Self::Cracked => Some(Self::Broken),
            _ => None,
        }
    }
}

/// The sounds of a block (ADR 0084). Each list names sounds, `name` for one of this pack's
/// `assets/sounds/` or `pack:name` for one of a pack it depends on; it takes the place of its set's.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SoundsOfBlock {
    /// What kind of block it sounds like, `name` for `assets/sound_sets/<name>.ron` of this pack or
    /// `pack:name`. The engine pack's `usual` when left out.
    pub set: Option<String>,
    /// When it is broken.
    pub broken: Option<Vec<String>>,
    /// When it is placed.
    pub placed: Option<Vec<String>>,
    /// Again and again while it is being mined.
    pub struck: Option<Vec<String>>,
    /// When someone walks on it.
    pub stepped: Option<Vec<String>>,
    /// When someone jumps from it.
    pub jumped: Option<Vec<String>>,
    /// When someone falls on it: the harder, the louder.
    pub landed: Option<Vec<String>>,
    /// When someone climbs along it.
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
    /// When it goes from a state to another: what opens, what lights up.
    pub changed: Vec<ChangedSound>,
    /// What it gives off by itself now and then, as long as it is there.
    pub given_off: Vec<GivenSound>,
    /// What goes on as long as it is there. All those around that say the same are heard as one, from the
    /// nearest, louder the more there are.
    pub goes_on: Vec<GoesOn>,
    /// In place of its set's.
    pub muffles: Option<f32>,
    /// In place of its set's.
    pub echoes: Option<f32>,
}

/// A sound of a change of state.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangedSound {
    /// The states it goes to, `{"open": true}`: heard when it was in none of them before.
    pub when: BTreeMap<String, Condition>,
    /// The sound, `name` or `pack:name`.
    pub sound: String,
}

/// A sound a block makes by itself now and then.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenSound {
    /// The sound, `name` or `pack:name`.
    pub sound: String,
    /// How often, a second and a block: above 0, to 20. `0.02` is once in 50 seconds.
    pub per_s: f32,
    /// The states it does so in, `{"lit": true}`: every one when left out.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// What must be around the block, all of it: `[(side: top, of: ["ns:fluid"], within: 2)]`.
    #[serde(default)]
    pub needs: Vec<Neighbour>,
}

/// A sound that goes on as long as a block is there.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoesOn {
    /// The sound, `name` or `pack:name`.
    pub sound: String,
    /// The states it does so in: every one when left out.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// How many around make it as loud as it gets, 1 to 4096; one alone is heard at a part of it.
    #[serde(default = "one")]
    pub whole: f32,
}

const fn one() -> f32 {
    1.0
}

// Compared as the files wrote them; no number is refused before anything compares it.
impl Eq for SoundsOfBlock {}
impl Eq for GivenSound {}
impl Eq for GoesOn {}
impl Eq for ChangedSound {}

/// The lists of the events of a set or a block, by event: one macro, so that neither forgets one.
macro_rules! events_of {
    ($from:expr) => {
        [
            ($crate::sounds::SoundEvent::Broken, $from.broken),
            ($crate::sounds::SoundEvent::Placed, $from.placed),
            ($crate::sounds::SoundEvent::Struck, $from.struck),
            ($crate::sounds::SoundEvent::Stepped, $from.stepped),
            ($crate::sounds::SoundEvent::Jumped, $from.jumped),
            ($crate::sounds::SoundEvent::Landed, $from.landed),
            ($crate::sounds::SoundEvent::Climbed, $from.climbed),
            ($crate::sounds::SoundEvent::Entered, $from.entered),
            ($crate::sounds::SoundEvent::Left, $from.left),
            ($crate::sounds::SoundEvent::Swum, $from.swum),
            ($crate::sounds::SoundEvent::Cracked, $from.cracked),
            ($crate::sounds::SoundEvent::Crashed, $from.crashed),
            ($crate::sounds::SoundEvent::Pushed, $from.pushed),
        ]
    };
}
pub(super) use events_of;

/// The most a block takes of a sound.
pub(super) const MOST_MUFFLES: f32 = 8.0;

/// [`SoundsOfBlock`], every name whole and checked.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct OwnSounds {
    pub set: Option<String>,
    pub(super) events: BTreeMap<SoundEvent, Vec<String>>,
    pub changed: Vec<ChangedSound>,
    pub given_off: Vec<GivenSound>,
    pub goes_on: Vec<GoesOn>,
    pub muffles: Option<f32>,
    pub echoes: Option<f32>,
}

/// The names of each event, whole and checked.
pub(super) fn checked_events(
    said: impl IntoIterator<Item = (SoundEvent, Option<Vec<String>>)>,
    checks: &mut Checks<'_>,
) -> BTreeMap<SoundEvent, Vec<String>> {
    let mut events = BTreeMap::new();
    for (event, names) in said {
        let Some(names) = names else { continue };
        checks.count(event.name(), names.len(), 0..=MAX_STARTED);
        let whole = names
            .iter()
            .filter_map(|name| checks.name(event.name(), name));
        events.insert(event, whole.collect());
    }
    events
}

impl OwnSounds {
    /// Every sound it names, and where.
    pub(super) fn named(&self) -> impl Iterator<Item = (String, &str)> {
        let changed = self.changed.iter().map(|one| &one.sound).enumerate();
        let given = self.given_off.iter().map(|one| &one.sound).enumerate();
        let goes_on = self.goes_on.iter().map(|one| &one.sound).enumerate();
        named(&self.events)
            .chain(changed.map(|(i, name)| (format!("changed[{i}]"), name.as_str())))
            .chain(given.map(|(i, name)| (format!("given_off[{i}]"), name.as_str())))
            .chain(goes_on.map(|(i, name)| (format!("goes_on[{i}]"), name.as_str())))
    }
}

/// Every sound `events` name, and at which.
pub(super) fn named(
    events: &BTreeMap<SoundEvent, Vec<String>>,
) -> impl Iterator<Item = (String, &str)> {
    events.iter().flat_map(|(event, names)| {
        let names = names.iter();
        names.map(move |name| (event.name().to_owned(), name.as_str()))
    })
}

impl SoundsOfBlock {
    /// Checked, each problem at the field it is in.
    pub(super) fn checked(mut self, checks: &mut Checks<'_>) -> OwnSounds {
        for (field, count) in [
            ("changed", self.changed.len()),
            ("given_off", self.given_off.len()),
            ("goes_on", self.goes_on.len()),
        ] {
            checks.count(field, count, 0..=MAX_OWN);
        }
        let mut whole = |field: &str, i: usize, name: &mut String| {
            if let Some(found) = checks.name(&format!("{field}[{i}].sound"), name) {
                *name = found;
            }
        };
        for (i, one) in self.changed.iter_mut().enumerate() {
            whole("changed", i, &mut one.sound);
        }
        for (i, one) in self.given_off.iter_mut().enumerate() {
            whole("given_off", i, &mut one.sound);
        }
        for (i, one) in self.goes_on.iter_mut().enumerate() {
            whole("goes_on", i, &mut one.sound);
        }
        for (i, one) in self.changed.iter().enumerate() {
            if one.when.is_empty() {
                checks.refuse(format!(
                    "`changed[{i}].when`: expected the states it goes to"
                ));
            }
        }
        for (i, one) in self.given_off.iter().enumerate() {
            // Not `<=`: no number is refused too.
            if !(one.per_s > 0.0 && one.per_s <= 20.0) {
                let per_s = one.per_s;
                checks.refuse(format!(
                    "`given_off[{i}].per_s` is {per_s}, expected above 0, to 20"
                ));
            }
            for message in need_problems(&one.needs) {
                checks.refuse(format!("given_off[{i}]: {message}"));
            }
        }
        for (i, one) in self.goes_on.iter().enumerate() {
            checks.within(&format!("goes_on[{i}].whole"), one.whole, 1.0..=4096.0);
        }
        OwnSounds {
            muffles: (self.muffles)
                .map(|share| checks.within("muffles", share, 0.0..=MOST_MUFFLES)),
            echoes: self
                .echoes
                .map(|share| checks.within("echoes", share, 0.0..=1.0)),
            set: (self.set.as_ref()).and_then(|name| checks.name("set", name)),
            events: checked_events(events_of!(self), checks),
            changed: self.changed,
            given_off: self.given_off,
            goes_on: self.goes_on,
        }
    }

    /// Its conditions, each with the field it is in.
    pub(crate) fn conditions(
        &self,
    ) -> impl Iterator<Item = (String, &BTreeMap<String, Condition>)> {
        let changed = self.changed.iter().map(|one| &one.when).enumerate();
        let given = self.given_off.iter().map(|one| &one.when).enumerate();
        let goes_on = self.goes_on.iter().map(|one| &one.when).enumerate();
        (changed.map(|(i, when)| (format!("sounds.changed[{i}].when"), when)))
            .chain(given.map(|(i, when)| (format!("sounds.given_off[{i}].when"), when)))
            .chain(goes_on.map(|(i, when)| (format!("sounds.goes_on[{i}].when"), when)))
    }
}
