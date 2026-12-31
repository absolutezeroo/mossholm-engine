//! What creatures look like (ADR 0096): `assets/creatures/<name>.ron` ([`CreatureLookFile`]) is the look of the
//! pack's creature of that name: a model, the clips it plays as it moves, what it sounds like, and what its own
//! kind differs by, colours and sizes. `assets/creature_changes/<name>.ron` ([`CreatureLookChangeFile`]) changes those of
//! another pack.
//!
//! Read by the client alone, checked by [`load_creature_looks`]: neither in the content hash nor sent. A
//! creature without a look, or whose model does not load, is drawn as a box of its body's size.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::animations::BodySlot;
pub use crate::between::Between;
use crate::changes::Needs;
use crate::checks::{Checks, named_files};
use crate::creatures::{MAX_ACT_NAME_BYTES, MAX_CALLS};
use crate::pack::{PackManifest, is_valid_pack_id, pack_set};
use crate::particles::ClipParticles;
use crate::skins::PartClip;
use crate::sounds::ClipSounds;
use crate::{ContentError, LoadError, parse_ron_with};

mod based;
mod changes;
#[cfg(test)]
mod tests;

use self::based::{Done, PackLooks, Written};
use self::changes::Changes;

/// The most bytes one look may have, checked before it is parsed.
pub const MAX_CREATURE_LOOK_BYTES: usize = 16 * 1024;
/// The most acts of a creature.
pub const MAX_CREATURE_ACTS: usize = 32;
/// The most looks of creatures a set of packs has.
pub const MAX_CREATURE_LOOKS: usize = 1024;

/// The most models that only give clips to one look.
pub const MAX_CREATURE_CLIP_MODELS: usize = 8;
/// The most drawn beside one creature that is many.
pub const MAX_SWARM: u8 = 24;
/// The most coats of a creature.
pub const MAX_COATS: usize = 16;

/// The longest an act takes to come in, in milliseconds.
const MOST_FADE_MS: u16 = 5000;

/// One pack's `assets/creatures/` and `assets/creature_changes/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct CreatureLookPack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
    /// Those of `assets/creature_changes/`.
    pub changes: &'a [(S, S)],
}

/// Contents of an `assets/creature_changes/<name>.ron` file: what this pack changes of how the creatures of the packs it
/// depends on look and sound. What they do is changed in `creature_changes/`.
///
/// ```ron
/// // content/mymod/assets/creature_changes/calm.ron
/// (
///     creatures: ["other:walker"],
///     changes: (
///         without: ["acts.stamp", "gives.run"],
///         acts: { "doze": (clip: "doze", model: "assets/models/walker_more.glb", fade_ms: 600) },
///         calls: { "hum": [(sound: "mymod:hums", from: "head")] },
///         coats: [(weight: 2, tint: (90, 80, 70))],
///     ),
/// )
/// ```
///
/// What a change says holds for the looks that are `based_on` the changed one too, unless their own files say otherwise.
/// Two files may change one look, as long as they do not say one thing of it otherwise (the same act, the same call, the same
/// field...): that is refused, unless the pack of one depends on the pack of the other, and then has the last word. A
/// look that another pack gives in place of the creature's own (`replaces`) is changed too, unless that pack depends on
/// this one: it then says all there is.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureLookChangeFile {
    /// Whose look it changes, 1 to 64 names `pack:name`, each of a pack that this one depends on, critters' too. No
    /// groups: each is named. One of this pack says it in its own file.
    pub creatures: Vec<String>,
    /// What changes, in the words of a look's own file; a file it names (`model`, `skin`) is of this pack.
    /// `without` comes first, and takes away; then an entry of `plays`, `acts`, `gives` or `calls` takes the place of the one
    /// of the same name, or is a new one; `coats` are added to those there, and a look that has none then comes in these alone: `()`
    /// is the one its model is painted with; any other field is the whole of it. A `model` leaves none of the coats there
    /// were. A coat with a `skin` is left out where another pack, that this one does not depend on, gives the look another model. No
    /// `based_on` nor `replaces`.
    pub changes: CreatureLookFile,
}

/// Contents of an `assets/creatures/<name>.ron` file: the look of the creature `<name>` of this pack.
///
/// ```ron
/// // content/mymod/assets/creatures/walker.ron
/// (
///     model: "assets/models/walker.glb",
///     plays: {
///         idle: (clip: "stand"),
///         walk: (clip: "walk", stride: 1.2),
///         run: (clip: "gallop", stride: 2.4),
///     },
///     acts: {
///         "graze": (clip: "graze", sounds: [(sound: "mymod:chews", from: "head", every_s: 1.5)]),
///         "sleep": (clip: "sleep", fade_ms: 600),
///     },
///     head: (bone: "head", side: 70),
///     gives: { run: (particles: [(effect: "mymod:dust", every_s: 0.4)]) },
///     calls: { "alarm": [(sound: "mymod:warns", from: "head")] },
///     steps: (loud: 1.4, pitch: 0.8),
///     coats: [(weight: 6), (tint: (150, 110, 80)), (skin: "textures/creatures/walker_dark.png")],
///     sizes: (0.9, 1.1),
///     glides: (for_s: (2, 5), beats_s: (0.8, 1.6)),
///     leans: 40,
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureLookFile {
    /// The look of another creature of this pack, by its name: what it says holds here too, unless this file says
    /// otherwise. `plays`, `acts`, `gives` and `calls` go entry by entry; any other field that is written here is the
    /// whole of it. A file with a `model` of its own has no `coats` but its own: a picture is laid out for one model.
    /// 8 files one on the other at most.
    #[serde(default)]
    pub based_on: Option<String>,
    /// What it takes nothing of from the one it is based on: a field (`"coats"`, `"head"`), or an entry of `plays`,
    /// `acts`, `gives` or `calls` (`"acts.graze"`, `"plays.run"`).
    #[serde(default)]
    pub without: Vec<String>,
    /// The creature of another pack this is the look of, in place of its own: `pack:name`. Without it, that
    /// of this pack with the file's name.
    #[serde(default)]
    pub replaces: Option<String>,
    /// Its model, a `.glb` file from the pack's folder: a block is one unit, its feet at the origin, its
    /// front towards −Z. It must have one, of its own or of the look it is based on.
    #[serde(default)]
    pub model: Option<String>,
    /// The clip of the model for each movement: `idle`, `walk`, `run`, `jump_start`, `fall`, `land`,
    /// `swim`, `tread`, `fly`... A movement left out plays the nearest that is there.
    #[serde(default)]
    pub plays: BTreeMap<BodySlot, MovementClip>,
    /// The clip of the model for each act of its deeds (`act` and `sleep`, in `creatures/`), by the act's
    /// name, 32 at most. It plays over and over while the creature rests; one left out shows nothing.
    #[serde(default)]
    pub acts: BTreeMap<String, ActClip>,
    /// What of the model turns to who it looks at: nothing does without it.
    #[serde(default)]
    pub head: Option<TurningHead>,
    /// The sounds and the particles that go with each movement: `idle`, `walk`, `run`, `jump_start`, `fall`,
    /// `land`, `swim`... Its steps are not here: see `steps`.
    #[serde(default)]
    pub gives: BTreeMap<BodySlot, MovementGives>,
    /// What each of its calls sounds like, by the names of the `calls` of its file in `creatures/`; one left out
    /// is not heard. One whose `from` is left out comes from its head. `every_s` says nothing here: a call is made
    /// once.
    #[serde(default)]
    pub calls: BTreeMap<String, Vec<ClipSounds>>,
    /// The sound of its steps, on what each ground says a step sounds like.
    #[serde(default)]
    pub steps: Option<CreatureSteps>,
    /// The colours its kind comes in, 16 at most, each drawn by its weight: the same one for a creature as long
    /// as it lives. As its model is painted without any.
    #[serde(default)]
    pub coats: Vec<Coat>,
    /// How large it is drawn, as shares of its model: the least and the most, 0.8 to 1.25, one between the two for
    /// each creature. Its body stays that of its file in `bodies/`. As its model is without it.
    #[serde(default)]
    pub sizes: Option<(f32, f32)>,
    /// How it holds its wings out between two flights of beats; without it, they beat as long as it flies.
    #[serde(default)]
    pub glides: Option<Glides>,
    /// How far its body leans up and down as it rises and sinks where it swims or flies, in degrees, 0 to 80; it stays level
    /// without it.
    #[serde(default)]
    pub leans: Option<f32>,
    /// Those drawn around it, each as it is: one creature that is many, as far as the eye goes. What strikes the one
    /// strikes them all.
    #[serde(default)]
    pub swarm: Option<Swarm>,
}

const AS_IT_IS: (f32, f32) = (1.0, 1.0);

/// A creature in the air plays `fly` while it climbs or hangs in one place, `glide` while it goes down, and one after the
/// other while it goes on at one height.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Glides {
    /// How long it glides at a time, in seconds: a number, or the least and the most, 0.2 to 60.
    pub for_s: Between,
    /// How long its wings beat between two glides, in seconds, the same way.
    pub beats_s: Between,
}

/// Those drawn with a creature that is many.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swarm {
    /// How many beside it, the least and the most, 1 to 24: as many for one creature as long as it lives. In a fluid they go
    /// the way it goes, as a shoal does; in the air each goes its own.
    pub count: (u8, u8),
    /// How far from it they go, in blocks: 0.2 to 4.
    pub within: f32,
}

impl Swarm {
    /// How many are drawn beside a creature whose own number is `own`.
    #[must_use]
    pub fn count_of(&self, own: u8) -> u8 {
        let (least, most) = self.count;
        let wide = u16::from(most.saturating_sub(least)) + 1;
        // Mixed otherwise than its size, or the large ones would be the many.
        let share = u16::from(own.wrapping_mul(101).wrapping_add(37)) % wide;
        least.saturating_add(u8::try_from(share).unwrap_or(0))
    }
}

/// What goes with a movement of a creature.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovementGives {
    /// Its sounds, 8 at most.
    #[serde(default)]
    pub sounds: Vec<ClipSounds>,
    /// Its particles, 8 at most.
    #[serde(default)]
    pub particles: Vec<ClipParticles>,
}

/// How the steps of a creature sound, beside those of a player on the same ground.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureSteps {
    /// How loud: 0, for none, to 4.
    #[serde(default = "as_a_player")]
    pub loud: f32,
    /// How high: 0.25 to 4, 1 being as the ground says.
    #[serde(default = "as_a_player")]
    pub pitch: f32,
    /// How far it goes between two, in blocks: 0.2 to 8.
    #[serde(default = "a_stride")]
    pub each: f32,
}

const fn as_a_player() -> f32 {
    1.0
}

const fn a_stride() -> f32 {
    1.2
}

impl Default for CreatureSteps {
    fn default() -> Self {
        Self {
            loud: as_a_player(),
            pitch: as_a_player(),
            each: a_stride(),
        }
    }
}

/// A colour that a kind of creature comes in: as its model is painted, unless it says more.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coat {
    /// How often it comes, beside the others: above 0, to 1000.
    #[serde(default = "as_a_player")]
    pub weight: f32,
    /// What the colours of its model are multiplied by, `(red, green, blue)`, each 0 to 255; white changes nothing.
    #[serde(default = "white")]
    pub tint: (u8, u8, u8),
    /// The picture its model is painted with in place of its own, a `.png` file from the pack's folder, laid out
    /// as its own is.
    #[serde(default)]
    pub skin: Option<String>,
}

const fn white() -> (u8, u8, u8) {
    (255, 255, 255)
}

/// The part of a creature that turns to who it looks at.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurningHead {
    /// The bone of the model that turns, with all that hangs from it.
    pub bone: String,
    /// How far it turns to each side, in degrees: 0 to 180.
    #[serde(default = "head_side")]
    pub side: f32,
    /// How far it turns up and down, in degrees: 0 to 90.
    #[serde(default = "head_up")]
    pub up: f32,
    /// How fast it turns, a second: 0.1 to 60, the higher the faster.
    #[serde(default = "head_rate")]
    pub rate: f32,
}

const fn head_side() -> f32 {
    70.0
}

const fn head_up() -> f32 {
    40.0
}

const fn head_rate() -> f32 {
    7.0
}

/// The clip of a movement.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovementClip {
    /// Its name in the model.
    pub clip: String,
    /// The `.glb` that holds it, from the pack's folder, when it is not the look's own model: one with the same bones, by
    /// their names, each of which goes as far from its place as it does there. 4 MiB at most, and 8 such files for a look.
    #[serde(default)]
    pub model: Option<String>,
    /// How far it goes in a cycle, in blocks, for a clip that goes with the steps. Without it, the clip goes with time.
    #[serde(default)]
    pub stride: Option<f32>,
    /// How long it takes to come in over the last clip; without it, the player's own setting.
    #[serde(default)]
    pub fade_ms: Option<u16>,
}

/// The clip of an act.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActClip {
    /// Its name in the model.
    pub clip: String,
    /// The `.glb` that holds it when it is not the look's own model, as for a movement.
    #[serde(default)]
    pub model: Option<String>,
    /// How long it takes to come in and to go, in milliseconds: 0 to 5000.
    #[serde(default = "act_fade")]
    pub fade_ms: u16,
    /// `true`: it is played over its steps too, as one that strikes on the run does; else only while it stands still. Its
    /// clip then holds the bones it moves alone.
    #[serde(default)]
    pub moving: bool,
    /// The sounds that go with it, 8 at most.
    #[serde(default)]
    pub sounds: Vec<ClipSounds>,
    /// The particles that go with it, 8 at most.
    #[serde(default)]
    pub particles: Vec<ClipParticles>,
}

const fn act_fade() -> u16 {
    400
}

/// The look of a creature, checked. Every file it names is from the content folder, `pack/assets/...`: several packs may
/// have a part in it.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLook {
    pub model: String,
    pub plays: BTreeMap<BodySlot, MovementClip>,
    pub acts: BTreeMap<String, ActClip>,
    pub head: Option<TurningHead>,
    pub gives: BTreeMap<BodySlot, MovementGives>,
    pub calls: BTreeMap<String, Vec<ClipSounds>>,
    pub steps: CreatureSteps,
    pub coats: Vec<Coat>,
    pub sizes: (f32, f32),
    pub glides: Option<Glides>,
    /// In degrees; 0: not at all.
    pub leans: f32,
    pub swarm: Option<Swarm>,
}

impl CreatureLook {
    /// The models that only give it clips.
    #[must_use]
    pub fn clip_models(&self) -> BTreeSet<&str> {
        let plays = self.plays.values().map(|played| &played.model);
        let acts = self.acts.values().map(|act| &act.model);
        (plays.chain(acts)).filter_map(Option::as_deref).collect()
    }

    /// Every file it is drawn from: its model, those that give it clips, and the pictures of its coats.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        let skins = self.coats.iter().filter_map(|coat| coat.skin.as_deref());
        std::iter::once(self.model.as_str())
            .chain(self.clip_models())
            .chain(skins)
    }

    /// Leaves out every movement and every act whose clip is in `model`, one of [`Self::clip_models`].
    pub fn leave_out_model(&mut self, model: &str) {
        let other = |its: &Option<String>| its.as_deref() != Some(model);
        self.plays.retain(|_, played| other(&played.model));
        self.acts.retain(|_, act| other(&act.model));
    }

    /// The place among the coats of the one of a creature whose own number is `own`; `None` without coats.
    #[must_use]
    pub fn coat(&self, own: u8) -> Option<usize> {
        let whole: f32 = self.coats.iter().map(|coat| coat.weight).sum();
        let mut left = f32::from(own) / 256.0 * whole;
        for (at, coat) in self.coats.iter().enumerate() {
            left -= coat.weight;
            if left < 0.0 {
                return Some(at);
            }
        }
        self.coats.len().checked_sub(1)
    }

    /// How large a creature whose own number is `own` is drawn.
    #[must_use]
    pub fn size(&self, own: u8) -> f32 {
        let (least, most) = self.sizes;
        // Mixed, or each colour would have its sizes: any odd number goes through all of them.
        let share = f32::from(own.wrapping_mul(151).wrapping_add(89)) / 255.0;
        least + (most - least) * share
    }
}

/// The looks of a set of packs, by the name of the creature they show (`pack:name`).
pub type CreatureLooks = BTreeMap<String, Arc<CreatureLook>>;

/// The looks of the creatures of `packs`, with what packs change of those of others, every error collected. That a model
/// is there and has the clips named is seen as it loads.
pub fn load_creature_looks<S: AsRef<str>>(
    packs: &[CreatureLookPack<'_, S>],
) -> Result<CreatureLooks, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let needs: Needs<'_> = (packs.iter())
        .map(|pack| pack.manifest.id.as_str())
        .map(|id| (id, pack_set(&manifests, [id])))
        .collect();
    let none = BTreeSet::new();
    let needs_of = |pack: &str| needs.get(pack).unwrap_or(&none);
    let mut errors = Vec::new();
    // Every one with a file, one that is not read too: what changes it is not at fault.
    let mut there = BTreeSet::new();
    let mut read: Vec<PackLooks<'_>> = Vec::with_capacity(packs.len());
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let mut looks = PackLooks::default();
        let folder = format!("{}/assets/creatures", pack.dir);
        for (stem, file, text) in named_files(&folder, pack.files, &mut errors) {
            looks.stems.insert(stem);
            let mut says: CreatureLookFile = match parsed(&file, text) {
                Ok(says) => says,
                Err(error) => {
                    there.insert(format!("{id}:{stem}"));
                    errors.push(error);
                    continue;
                }
            };
            let mut checks = Checks {
                at: file.clone(),
                pack: id,
                needs: needs_of(id),
                errors: &mut errors,
                problem,
            };
            checks.whole_paths(&mut says);
            let of = match &says.replaces {
                Some(other) => checks.replaces(other),
                None => Some(format!("{id}:{stem}")),
            };
            there.extend(of.clone());
            let one = Written {
                file,
                pack: id,
                says,
                of,
            };
            looks.written.insert(stem, one);
        }
        read.push(looks);
    }
    let changes = Changes::of_packs(packs, &there, &needs, &mut errors);
    let mut done = Done::default();
    let mut looks = BTreeMap::new();
    // Those that take the place of one of another pack, each with its file.
    let mut instead: BTreeMap<String, (String, CreatureLook)> = BTreeMap::new();
    for pack in &read {
        for (&stem, one) in &pack.written {
            let mut checks = Checks {
                at: one.file.clone(),
                pack: one.pack,
                needs: needs_of(one.pack),
                errors: &mut errors,
                problem,
            };
            let Some(chain) = checks.look_chain(stem, pack) else {
                continue;
            };
            let says = checks.look_whole(&chain, (&changes, &needs), &mut done);
            // What is wrong of it may be of any of them.
            let by: Vec<&str> = (chain.iter())
                .flat_map(|one| changes.of(one, &needs))
                .map(|(_, change)| change.file.as_str())
                .collect();
            if !by.is_empty() {
                checks.at = format!("{}, changed by {}", one.file, by.join(", "));
            }
            let Some(look) = checks.creature_look(says) else {
                continue;
            };
            // Refused, and said.
            let Some(name) = one.of.clone() else {
                continue;
            };
            if one.says.replaces.is_none() {
                looks.insert(name, look);
                continue;
            }
            let at = format!("{}: replaces `{name}`", one.file);
            if let Some((before, _)) = instead.insert(name, (one.file.clone(), look)) {
                let message = format!("{before} replaces it too: only one may");
                errors.push(problem(&at, message));
            }
        }
    }
    changes.refuse_not_there(&done, &mut errors);
    looks.extend((instead.into_iter()).map(|(name, (_, look))| (name, look)));
    if looks.len() > MAX_CREATURE_LOOKS {
        let message = format!("{} looks, at most {MAX_CREATURE_LOOKS}", looks.len());
        errors.push(problem("assets/creatures", message));
    }
    if errors.is_empty() {
        Ok((looks.into_iter())
            .map(|(name, look)| (name, Arc::new(look)))
            .collect())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::CreatureLook {
        at: at.to_owned(),
        message,
    }
}

fn parsed<T: DeserializeOwned>(file: &str, text: &str) -> Result<T, ContentError> {
    if text.len() > MAX_CREATURE_LOOK_BYTES {
        let message = format!("{} bytes, at most {MAX_CREATURE_LOOK_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `stride: 1.2`, not `Some(1.2)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

impl Checks<'_> {
    /// The look that `file` says, once put together; `None` without a model.
    fn creature_look(&mut self, file: CreatureLookFile) -> Option<CreatureLook> {
        let Some(model) = file.model.clone() else {
            self.refuse("`model`: it has none, of its own or of one it is `based_on`".to_owned());
            return None;
        };
        self.creature_look_fields(&file);
        let look = CreatureLook {
            model,
            plays: file.plays,
            acts: file.acts,
            head: file.head,
            gives: file.gives,
            calls: file.calls,
            steps: file.steps.unwrap_or_default(),
            coats: file.coats,
            sizes: file.sizes.unwrap_or(AS_IT_IS),
            glides: file.glides,
            leans: file.leans.unwrap_or(0.0),
            swarm: file.swarm,
        };
        let models = look.clip_models().len();
        self.count(
            "the models that only give clips",
            models,
            0..=MAX_CREATURE_CLIP_MODELS,
        );
        Some(look)
    }

    fn creature_look_fields(&mut self, file: &CreatureLookFile) {
        for (slot, played) in &file.plays {
            let part = PartClip {
                clip: played.clip.clone(),
                stride: played.stride,
                fade_ms: played.fade_ms,
            };
            for expected in part.problems(*slot) {
                self.refuse(format!("`plays.{}`: expected {expected}", slot.name()));
            }
        }
        self.count("acts", file.acts.len(), 0..=MAX_CREATURE_ACTS);
        for (name, act) in &file.acts {
            if !is_valid_pack_id(name) || name.len() > MAX_ACT_NAME_BYTES {
                self.refuse(format!(
                    "`acts`: `{name}`, expected a name `[a-z0-9_]+` of at most {MAX_ACT_NAME_BYTES} bytes"
                ));
            }
            if act.clip.is_empty() {
                self.refuse(format!("`acts.{name}.clip`: expected the name of a clip"));
            }
            if act.fade_ms > MOST_FADE_MS {
                let ms = act.fade_ms;
                self.refuse(format!(
                    "`acts.{name}.fade_ms` is {ms}, expected 0 to {MOST_FADE_MS}"
                ));
            }
            self.goes_with(&format!("acts.{name}"), &act.sounds, &act.particles);
        }
        for (slot, gives) in &file.gives {
            let at = format!("gives.{}", slot.name());
            self.goes_with(&at, &gives.sounds, &gives.particles);
        }
        self.count("calls", file.calls.len(), 0..=MAX_CALLS);
        for (name, sounds) in &file.calls {
            if !is_valid_pack_id(name) || name.len() > MAX_ACT_NAME_BYTES {
                self.refuse(format!(
                    "`calls`: `{name}`, expected a name `[a-z0-9_]+` of at most {MAX_ACT_NAME_BYTES} bytes"
                ));
            }
            self.goes_with(&format!("calls.{name}"), sounds, &[]);
            if sounds.iter().any(|sound| sound.every_s.is_some()) {
                self.refuse(format!(
                    "`calls.{name}`: `every_s`, but a call is made once"
                ));
            }
        }
        let CreatureSteps { loud, pitch, each } = file.steps.unwrap_or_default();
        self.within("steps.loud", loud, 0.0..=4.0);
        self.within("steps.pitch", pitch, 0.25..=4.0);
        self.within("steps.each", each, 0.2..=8.0);
        self.count("coats", file.coats.len(), 0..=MAX_COATS);
        for (at, coat) in file.coats.iter().enumerate() {
            // Not `<=`: no number is refused too.
            if !(coat.weight > 0.0 && coat.weight <= 1000.0) {
                let weight = coat.weight;
                self.refuse(format!(
                    "`coats[{at}].weight` is {weight}, expected above 0, to 1000"
                ));
            }
        }
        let (least, most) = file.sizes.unwrap_or(AS_IT_IS);
        self.within("sizes.0", least, 0.8..=1.25);
        self.within("sizes.1", most, 0.8..=1.25);
        if least > most {
            self.refuse("`sizes`: expected the least first".to_owned());
        }
        if let Some(Glides { for_s, beats_s }) = file.glides {
            self.span("glides.for_s", for_s, 0.2..=60.0);
            self.span("glides.beats_s", beats_s, 0.2..=60.0);
        }
        if let Some(leans) = file.leans {
            self.within("leans", leans, 0.0..=80.0);
        }
        if let Some(Swarm { count, within }) = file.swarm {
            let (least, most) = count;
            if !(1 <= least && least <= most && most <= MAX_SWARM) {
                self.refuse(format!(
                    "`swarm.count` is ({least}, {most}), expected 1 to {MAX_SWARM}, the least first"
                ));
            }
            self.within("swarm.within", within, 0.2..=4.0);
        }
        if let Some(head) = &file.head {
            if head.bone.is_empty() {
                self.refuse("`head.bone`: expected the name of a bone".to_owned());
            }
            self.within("head.side", head.side, 0.0..=180.0);
            self.within("head.up", head.up, 0.0..=90.0);
            self.within("head.rate", head.rate, 0.1..=60.0);
        }
    }

    fn goes_with(&mut self, at: &str, sounds: &[ClipSounds], particles: &[ClipParticles]) {
        let sounds = crate::sounds::clip_problems(sounds);
        for problem in sounds.chain(crate::particles::clip_problems(particles)) {
            self.refuse(format!("`{at}`: {problem}"));
        }
    }
}
