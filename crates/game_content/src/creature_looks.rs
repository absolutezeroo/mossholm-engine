//! What creatures look like (ADR 0096): `assets/creatures/<name>.ron` ([`CreatureLookFile`]) is the look of the
//! pack's creature of that name: a model, the clips it plays as it moves, what it sounds like, and what its own
//! kind differs by, colours and sizes.
//!
//! Read by the client alone, checked by [`load_creature_looks`]: neither in the content hash nor sent. A
//! creature without a look, or whose model does not load, is drawn as a box of its body's size.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Deserialize;

use crate::animations::BodySlot;
pub use crate::between::Between;
use crate::checks::Checks;
use crate::creatures::{MAX_ACT_NAME_BYTES, MAX_BASED_ON, MAX_CALLS};
use crate::pack::{PackManifest, is_valid_pack_id, pack_set};
use crate::particles::ClipParticles;
use crate::skins::PartClip;
use crate::sounds::ClipSounds;
use crate::{ContentError, LoadError, file_stem, is_pack_path, parse_ron_with};

/// The most bytes one look may have, checked before it is parsed.
pub const MAX_CREATURE_LOOK_BYTES: usize = 16 * 1024;
/// The most acts of a creature.
pub const MAX_CREATURE_ACTS: usize = 32;
/// The most looks of creatures a set of packs has.
pub const MAX_CREATURE_LOOKS: usize = 1024;

/// The most drawn beside one creature that is many.
pub const MAX_SWARM: u8 = 24;
/// The most coats of a creature.
pub const MAX_COATS: usize = 16;

/// The longest an act takes to come in, in milliseconds.
const MOST_FADE_MS: u16 = 5000;

/// One pack's `assets/creatures/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct CreatureLookPack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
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
    pub plays: BTreeMap<BodySlot, PartClip>,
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

/// The clip of an act.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActClip {
    /// Its name in the model.
    pub clip: String,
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

/// The look of a creature, checked.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLook {
    /// The pack whose file it is: its model is in that pack's folder.
    pub pack: String,
    pub model: String,
    pub plays: BTreeMap<BodySlot, PartClip>,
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

/// The looks of the creatures of `packs`, every error collected. That a model is there and has the clips
/// named is seen as it loads.
pub fn load_creature_looks<S: AsRef<str>>(
    packs: &[CreatureLookPack<'_, S>],
) -> Result<CreatureLooks, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut errors = Vec::new();
    let mut looks = BTreeMap::new();
    // Those that take the place of one of another pack, each with its file.
    let mut instead: BTreeMap<String, (String, CreatureLook)> = BTreeMap::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let needs = pack_set(&manifests, [id]);
        let mut written: BTreeMap<&str, (String, CreatureLookFile)> = BTreeMap::new();
        // Of every file, one that cannot be read too: what is based on it is not at fault.
        let mut stems = BTreeSet::new();
        for (file_name, text) in pack.files {
            let file_name = file_name.as_ref();
            let file = format!("{}/assets/creatures/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            stems.insert(stem);
            match parsed(&file, text.as_ref()) {
                Ok(says) => {
                    written.insert(stem, (file, says));
                }
                Err(error) => errors.push(error),
            }
        }
        for (&stem, (file, says)) in &written {
            let file = file.clone();
            let mut checks = Checks {
                at: file.clone(),
                pack: id,
                needs: &needs,
                errors: &mut errors,
                problem,
            };
            let Some(written) = checks.look_whole(stem, says, (&written, &stems)) else {
                continue;
            };
            let Some(model) = written.model.clone() else {
                checks.refuse(
                    "`model`: it has none, of its own or of one it is `based_on`".to_owned(),
                );
                continue;
            };
            checks.creature_look(&written, &model);
            let replaces = written.replaces.map(|other| checks.replaces(&other));
            let look = CreatureLook {
                pack: id.to_owned(),
                model,
                plays: written.plays,
                acts: written.acts,
                head: written.head,
                gives: written.gives,
                calls: written.calls,
                steps: written.steps.unwrap_or_default(),
                coats: written.coats,
                sizes: written.sizes.unwrap_or(AS_IT_IS),
                glides: written.glides,
                leans: written.leans.unwrap_or(0.0),
                swarm: written.swarm,
            };
            match replaces {
                None => {
                    looks.insert(format!("{id}:{stem}"), look);
                }
                // Refused, and said.
                Some(None) => {}
                Some(Some(other)) => {
                    let at = format!("{file}: replaces `{other}`");
                    if let Some((before, _)) = instead.insert(other, (file, look)) {
                        let message = format!("{before} replaces it too: only one may");
                        errors.push(problem(&at, message));
                    }
                }
            }
        }
    }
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

fn parsed(file: &str, text: &str) -> Result<CreatureLookFile, ContentError> {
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

/// `whole` says what differs from `under`, and is based on what that one is.
fn lay_under(whole: &mut CreatureLookFile, under: CreatureLookFile) {
    let CreatureLookFile {
        based_on,
        // It is the look of this creature, whichever that one is of.
        replaces: _,
        model,
        plays,
        acts,
        head,
        gives,
        calls,
        steps,
        coats,
        sizes,
        glides,
        leans,
        swarm,
    } = under;
    fn each<K: Ord, V>(whole: &mut BTreeMap<K, V>, under: BTreeMap<K, V>) {
        for (key, value) in under {
            whole.entry(key).or_insert(value);
        }
    }
    whole.based_on = based_on;
    // Before its model is taken: they go together.
    if whole.model.is_none() && whole.coats.is_empty() {
        whole.coats = coats;
    }
    whole.model = whole.model.take().or(model);
    each(&mut whole.plays, plays);
    each(&mut whole.acts, acts);
    each(&mut whole.gives, gives);
    each(&mut whole.calls, calls);
    whole.head = whole.head.take().or(head);
    whole.steps = whole.steps.or(steps);
    whole.sizes = whole.sizes.or(sizes);
    whole.glides = whole.glides.or(glides);
    whole.leans = whole.leans.or(leans);
    whole.swarm = whole.swarm.or(swarm);
}

impl Checks<'_> {
    /// What `says`, the look `stem` of this pack, comes to with the ones it is based on, among `written`. `None` when
    /// one of them is none; `stems` are those that have a file.
    fn look_whole(
        &mut self,
        stem: &str,
        says: &CreatureLookFile,
        (written, stems): (&BTreeMap<&str, (String, CreatureLookFile)>, &BTreeSet<&str>),
    ) -> Option<CreatureLookFile> {
        let mut whole = says.clone();
        let mut names = BTreeSet::from([stem.to_owned()]);
        while let Some(base) = whole.based_on.take() {
            let own = names.len() == 1;
            if !names.insert(base.clone()) {
                self.refuse(format!("`based_on`: it comes round to `{base}` again"));
                return None;
            }
            if names.len() > MAX_BASED_ON + 1 {
                self.refuse(format!(
                    "`based_on`: more than {MAX_BASED_ON} files one on the other"
                ));
                return None;
            }
            let Some((_, under)) = written.get(&*base) else {
                if own && !stems.contains(&*base) {
                    self.refuse(format!("`based_on`: this pack has no look `{base}`"));
                }
                return None;
            };
            lay_under(&mut whole, under.clone());
        }
        Some(whole)
    }

    fn creature_look(&mut self, file: &CreatureLookFile, model: &str) {
        if !is_pack_path(model, "glb") {
            self.refuse(format!(
                "`model` is `{model}`, expected a `.glb` file from the pack's folder"
            ));
        }
        for (slot, played) in &file.plays {
            for expected in played.problems(*slot) {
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
            if let Some(skin) = &coat.skin
                && !is_pack_path(skin, "png")
            {
                self.refuse(format!(
                    "`coats[{at}].skin` is `{skin}`, expected a `.png` file from the pack's folder"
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;
    use crate::test_support::{
        GAME_CREATURE_FILES, GAME_CREATURE_LOOK_FILES, GAME_CRITTER_FILES, GAME_DIR, GAME_MANIFEST,
    };

    type Files<'a> = &'a [(&'a str, &'a str)];

    /// The looks of a pack `a`, then of a pack `b` that depends on it.
    fn load(a: Files<'_>, b: Files<'_>) -> Result<CreatureLooks, String> {
        let manifest = |id: &str, depends: &str| {
            let text =
                format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
            parse_manifest(&text).unwrap()
        };
        let first = manifest("a", "");
        let second = manifest("b", r#"(id: "a", version: "*")"#);
        load_creature_looks(&[
            CreatureLookPack {
                dir: "a",
                manifest: &first,
                files: a,
            },
            CreatureLookPack {
                dir: "b",
                manifest: &second,
                files: b,
            },
        ])
        .map_err(|error| error.to_string())
    }

    const PLAIN: &str = r#"(model: "assets/models/walker.glb")"#;

    #[test]
    fn a_look_is_that_of_the_creature_of_its_name() {
        let text = r#"(model: "assets/models/walker.glb", plays: {
            idle: (clip: "stand"), walk: (clip: "walk", stride: 1.2, fade_ms: 100),
        }, acts: { "graze": (clip: "eats"), "nap": (clip: "nap", fade_ms: 900) }, head: (bone: "skull", side: 30))"#;
        let looks = load(&[("walker.ron", text)], &[]).unwrap();
        let look = &looks["a:walker"];
        assert_eq!(
            (&*look.pack, &*look.model),
            ("a", "assets/models/walker.glb")
        );
        assert_eq!(look.plays[&BodySlot::Walk].stride, Some(1.2));
        assert_eq!(look.plays.len(), 2);
        let fades = ["graze", "nap"].map(|act| look.acts[act].fade_ms);
        assert_eq!(fades, [400, 900]);
        let head = look.head.as_ref().unwrap();
        assert_eq!((&*head.bone, head.side, head.up), ("skull", 30.0, 40.0));
        assert_eq!(look.steps, CreatureSteps::default());
        assert_eq!((look.coat(9), look.size(9)), (None, 1.0));
    }

    #[test]
    fn a_look_says_how_it_glides_and_how_many_it_is() {
        let of = |more: &str| format!(r#"(model: "m.glb", {more})"#);
        let text = of(
            "glides: (for_s: (2, 5), beats_s: 1), swarm: (count: (3, 6), within: 1.5), leans: 30",
        );
        let looks = load(&[("many.ron", &text)], &[]).unwrap();
        let look = &looks["a:many"];
        let glides = look.glides.unwrap();
        assert_eq!((glides.for_s.least, glides.beats_s.most), (2.0, 1.0));
        assert_eq!(look.leans, 30.0);
        let counts: BTreeSet<u8> = (0..=255)
            .map(|own| look.swarm.unwrap().count_of(own))
            .collect();
        assert_eq!(counts, BTreeSet::from([3, 4, 5, 6]));
        for (more, at) in [
            ("glides: (for_s: 0, beats_s: 1)", "glides.for_s"),
            ("swarm: (count: (0, 3), within: 1)", "swarm.count"),
            ("swarm: (count: (4, 3), within: 1)", "swarm.count"),
            ("swarm: (count: (1, 25), within: 1)", "swarm.count"),
            ("swarm: (count: (1, 3), within: 9)", "swarm.within"),
            ("leans: 90", "leans"),
        ] {
            let error = load(&[("many.ron", &of(more))], &[]).unwrap_err();
            assert!(error.contains(at), "{more}: {error}");
        }
    }

    #[test]
    fn a_look_says_what_is_heard_and_how_one_differs_from_another() {
        let text = r#"(model: "m.glb",
            gives: { run: (particles: [(effect: "a:dust", every_s: 0.4)], sounds: [(sound: "a:pants")]) },
            acts: { "graze": (clip: "g", sounds: [(sound: "a:chews", every_s: 1)]) },
            calls: { "alarm": [(sound: "a:barks", from: "head")] }, steps: (pitch: 0.5),
            coats: [(weight: 3), (tint: (150, 110, 80))], sizes: (0.9, 1.1))"#;
        let looks = load(&[("walker.ron", text)], &[]).unwrap();
        let look = &looks["a:walker"];
        assert_eq!(look.gives[&BodySlot::Run].particles[0].effect, "a:dust");
        assert_eq!(look.acts["graze"].sounds.len(), 1);
        assert_eq!(look.calls["alarm"][0].sound, "a:barks");
        assert_eq!((look.steps.loud, look.steps.pitch), (1.0, 0.5));
        // Three in four, and the same for the same one.
        let first = (0..=255).filter(|&own| look.coat(own) == Some(0)).count();
        assert_eq!(first, 192);
        assert_eq!(look.coat(255), Some(1));
        let sizes: Vec<f32> = (0..=255).map(|own| look.size(own)).collect();
        assert!(sizes.iter().all(|size| (0.899..=1.101).contains(size)));
        // Those of one coat are of every size.
        let small = (0..192).filter(|&own| look.size(own) < 1.0).count();
        assert!((80..112).contains(&small), "{small}");
    }

    /// A young one, or one of the other sex, says only what differs.
    #[test]
    fn a_look_says_only_what_differs_from_the_one_it_is_based_on() {
        let base = r#"(model: "m.glb", plays: { idle: (clip: "stand"), walk: (clip: "walk", stride: 1.2) },
            acts: { "nap": (clip: "nap") }, steps: (pitch: 0.5), coats: [(weight: 1), (weight: 2)], sizes: (0.9, 1.1))"#;
        let young = r#"(based_on: "walker", model: "young.glb", plays: { walk: (clip: "walk", stride: 0.6) }, sizes: (0.8, 0.9))"#;
        let other =
            r#"(based_on: "young", acts: { "nap": (clip: "sprawl") }, coats: [(weight: 4)])"#;
        let same = r#"(based_on: "walker")"#;
        let files = [
            ("other.ron", other),
            ("same.ron", same),
            ("walker.ron", base),
            ("young.ron", young),
        ];
        let looks = load(&files, &[]).unwrap();
        let young = &looks["a:young"];
        assert_eq!((&*young.model, young.sizes), ("young.glb", (0.8, 0.9)));
        assert_eq!(young.plays[&BodySlot::Walk].stride, Some(0.6));
        assert_eq!(young.plays[&BodySlot::Idle].clip, "stand");
        assert_eq!((young.steps.pitch, young.coats.len()), (0.5, 0));
        let other = &looks["a:other"];
        assert_eq!((&*other.model, other.coats.len()), ("young.glb", 1));
        assert_eq!(other.acts["nap"].clip, "sprawl");
        assert_eq!(looks["a:same"], looks["a:walker"]);

        for (files, said) in [
            (&[("a.ron", r#"(based_on: "b")"#)][..], "no look `b`"),
            (
                &[("a.ron", r#"(based_on: "a")"#)][..],
                "comes round to `a` again",
            ),
            (
                &[
                    ("a.ron", r#"(based_on: "b")"#),
                    ("b.ron", r#"(steps: (loud: 1))"#),
                ][..],
                "`model`: it has none",
            ),
        ] {
            let error = load(files, &[]).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
        }
    }

    #[test]
    fn a_pack_gives_the_creature_of_another_its_look() {
        let other = r#"(replaces: "a:walker", model: "assets/models/other.glb")"#;
        let looks = load(&[("walker.ron", PLAIN)], &[("mine.ron", other)]).unwrap();
        assert_eq!(looks.len(), 1);
        let look = &looks["a:walker"];
        assert_eq!(
            (&*look.pack, &*look.model),
            ("b", "assets/models/other.glb")
        );
        let twice = load(&[], &[("mine.ron", other), ("too.ron", other)]).unwrap_err();
        assert!(twice.contains("only one may"), "{twice}");
        let own = load(&[("x.ron", r#"(replaces: "a:y", model: "m.glb")"#)], &[]).unwrap_err();
        assert!(own.contains("one of this pack itself"), "{own}");
    }

    #[test]
    fn what_cannot_be_is_refused() {
        let long = " ".repeat(MAX_CREATURE_LOOK_BYTES + 1);
        for (name, text, said) in [
            ("a.ron", "()", "model"),
            ("a.ron", r#"(model: "../up.glb")"#, "`../up.glb`"),
            ("a.ron", r#"(model: "m.gltf")"#, "`m.gltf`"),
            ("a.ron", r#"(model: "m.glb", size: 2)"#, "size"),
            (
                "a.ron",
                r#"(model: "m.glb", plays: {idle: (clip: "")})"#,
                "`plays.idle`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", plays: {fall: (clip: "f", stride: 1)})"#,
                "`stride`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", acts: {"Nap": (clip: "n")})"#,
                "`Nap`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", acts: {"nap": (clip: "")})"#,
                "`acts.nap.clip`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", acts: {"nap": (clip: "n", fade_ms: 5001)})"#,
                "`acts.nap.fade_ms` is 5001",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", head: (bone: ""))"#,
                "`head.bone`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", head: (bone: "h", side: 181))"#,
                "head.side",
            ),
            ("a.ron", r#"(model: "m.glb", calls: {"Moo": []})"#, "`Moo`"),
            (
                "a.ron",
                r#"(model: "m.glb", calls: {"moo": [(sound: "a:moo", every_s: 1)]})"#,
                "a call is made once",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", calls: {"moo": [(sound: "moo")]})"#,
                "`calls.moo`: sounds: `moo`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", gives: {run: (particles: [(effect: "dust")])})"#,
                "`gives.run`: particles: `dust`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", acts: {"nap": (clip: "n", sounds: [(sound: "a:b", at_s: -1)])})"#,
                "`acts.nap`: sounds: `at_s`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", steps: (loud: 5))"#,
                "steps.loud",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", coats: [(weight: 0)])"#,
                "`coats[0].weight` is 0",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", coats: [(skin: "../a.png")])"#,
                "`coats[0].skin`",
            ),
            ("a.ron", r#"(model: "m.glb", sizes: (0.5, 1))"#, "sizes.0"),
            (
                "a.ron",
                r#"(model: "m.glb", sizes: (1.1, 0.9))"#,
                "the least first",
            ),
            ("a.ron", &long, "bytes"),
            ("A.ron", PLAIN, "A.ron"),
        ] {
            let error = load(&[(name, text)], &[]).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
        }
    }

    /// Each shipped creature has its look, and each look its model, and its creature or its critter.
    #[test]
    fn the_shipped_looks_are_those_of_the_shipped_creatures() {
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let looks = load_creature_looks(&[CreatureLookPack {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_CREATURE_LOOK_FILES[..],
        }])
        .unwrap();
        let names = |files: &[(&'static str, &'static str)]| -> Vec<&'static str> {
            files.iter().map(|(name, _)| *name).collect()
        };
        let mut worn = names(&GAME_CREATURE_FILES[..]);
        let critters = names(&GAME_CRITTER_FILES[..]);
        assert!(critters.iter().all(|name| !worn.contains(name)));
        worn.extend(critters);
        worn.sort_unstable();
        assert_eq!(worn, names(&GAME_CREATURE_LOOK_FILES[..]));
        let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        for (name, look) in &looks {
            let model = content.join(&look.pack).join(&look.model);
            assert!(model.is_file(), "{name}: {}", model.display());
            assert!(look.plays.contains_key(&BodySlot::Idle), "{name}");
        }
    }
}
