//! Reads and checks the animations of a set of packs, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::is_valid_name;

use super::{
    AnimationPack, AnimationsFile, BlowClip, BodySlot, CharacterAnimations, Filled, InHand,
    MAX_ANIMATIONS_FILE_BYTES, MAX_CLIP_FADE_MS, MAX_CLIP_NAME_BYTES, MAX_HAND_CLIPS,
    MAX_STATUS_CLIPS, OfBlow, Poise, STRIDE_RANGE, StrikeClip,
};
use crate::{
    ContentError, LoadError,
    emotes::MAX_EMOTES,
    file_stem, is_pack_path,
    items::MAX_BLOWS,
    pack::{PackManifest, pack_set},
    parse_ron_with,
    particles::{ClipParticles, clip_problems},
    sounds::{self, ClipSounds},
};

/// The clips of every character of `characters` (`pack:name`), which each have some, from the
/// files of `packs`.
pub fn load_animations<S: AsRef<str>>(
    packs: &[AnimationPack<'_, S>],
    characters: &BTreeSet<String>,
) -> Result<BTreeMap<String, CharacterAnimations>, LoadError> {
    let mut load = Load {
        manifests: packs.iter().map(|pack| pack.manifest.clone()).collect(),
        characters,
        found: BTreeMap::new(),
        errors: Vec::new(),
    };
    // A pack after those it depends on: it replaces their entries, never the other way round.
    let mut ordered: Vec<_> = packs
        .iter()
        .map(|pack| (pack_set(&load.manifests, [pack.manifest.id.as_str()]), pack))
        .collect();
    ordered.sort_by_key(|(needs, pack)| (needs.len(), pack.manifest.id.as_str()));
    for (needs, pack) in &ordered {
        load.pack(needs, pack);
    }
    load.whole()
}

/// An entry read, by the pack that wrote it.
struct Entry<T> {
    pack: String,
    filled: Filled<T>,
}

#[derive(Default)]
struct Slots {
    body: BTreeMap<BodySlot, Entry<super::BodyClip>>,
    mine: BTreeMap<InHand, Entry<super::StrikeClip>>,
    strike: BTreeMap<OfBlow, Entry<super::StrikeClip>>,
    uses: BTreeMap<InHand, Entry<super::StrikeClip>>,
    hold: BTreeMap<InHand, Entry<super::HoldClip>>,
    consume: BTreeMap<InHand, Entry<super::ConsumeClip>>,
    draw: BTreeMap<InHand, Entry<super::ConsumeClip>>,
    emote: BTreeMap<String, Entry<super::EmoteClip>>,
    status: BTreeMap<String, Entry<super::StatusClip>>,
    poise: BTreeMap<Poise, Entry<f32>>,
}

struct Load<'a> {
    manifests: Vec<PackManifest>,
    characters: &'a BTreeSet<String>,
    found: BTreeMap<String, Slots>,
    errors: Vec<ContentError>,
}

/// One file being read: its path as shown, its pack, and what that pack depends on.
#[derive(Clone, Copy)]
struct Source<'a> {
    file: &'a str,
    pack: &'a str,
    needs: &'a BTreeSet<String>,
}

fn error_at(at: &str, message: String) -> ContentError {
    ContentError::CharacterAnimation {
        at: at.to_owned(),
        message,
    }
}

impl Load<'_> {
    fn error(&mut self, file: &str, message: String) {
        self.errors.push(error_at(file, message));
    }

    fn pack<S: AsRef<str>>(&mut self, needs: &BTreeSet<String>, pack: &AnimationPack<'_, S>) {
        for (name, src) in pack.files {
            let (name, src) = (name.as_ref(), src.as_ref());
            let file = format!("{}/assets/animations/{name}", pack.dir);
            if file_stem(name, "ron").is_none() {
                self.errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            }
            if src.len() > MAX_ANIMATIONS_FILE_BYTES {
                let message = format!("{} bytes, at most {MAX_ANIMATIONS_FILE_BYTES}", src.len());
                self.error(&file, message);
                continue;
            }
            // `implicit_some`: the file writes `stride: 2.0`, not `Some(2.0)`.
            let options = ron::Options::default()
                .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
            match parse_ron_with::<AnimationsFile>(&options, src) {
                Ok(read) => {
                    let source = Source {
                        file: &file,
                        pack: &pack.manifest.id,
                        needs,
                    };
                    self.file(source, read);
                }
                Err(error) => self.errors.push(ContentError::Parse { file, error }),
            }
        }
    }

    fn file(&mut self, source: Source<'_>, read: AnimationsFile) {
        let character = read.character;
        if !self.characters.contains(&character) {
            self.error(source.file, format!("unknown character `{character}`"));
            return;
        }
        self.within_reach(source, &character);
        let mut slots = self.found.remove(&character).unwrap_or_default();
        for (slot, mut clip) in read.body {
            let at = format!("{}: {}", source.file, slot.name());
            self.clip(&at, source.pack, &clip.clip, &mut clip.model);
            match clip.stride {
                None if slot.takes_stride() => {
                    self.error(&at, "expected a `stride`, how far a cycle goes".to_owned());
                }
                Some(_) if !slot.takes_stride() => {
                    self.error(
                        &at,
                        "a `stride` is for what goes on the ground or climbs".to_owned(),
                    );
                }
                Some(stride) if !STRIDE_RANGE.contains(&stride) => {
                    let (min, max) = STRIDE_RANGE.into_inner();
                    self.error(
                        &at,
                        format!("a `stride` of {stride}, expected {min} to {max}"),
                    );
                }
                _ => {}
            }
            self.fade(&at, clip.fade_ms);
            self.particles(&at, &clip.particles);
            self.sounds(&at, &clip.sounds);
            fill(&mut slots.body, slot, clip, &at, source, &mut self.errors);
        }
        for (what, entries, into) in [
            ("mine", read.mine, &mut slots.mine),
            ("use", read.uses, &mut slots.uses),
        ] {
            for mut clip in entries {
                let at = format!("{}: {what} with {}", source.file, clip.with);
                self.arm(&at, source, &mut clip);
                let with = clip.with.clone();
                fill(into, with, clip, &at, source, &mut self.errors);
            }
        }
        for entry in read.strike {
            let BlowClip {
                clip,
                model,
                contact,
                first_person,
                with,
                blow,
            } = entry;
            let mut clip = StrikeClip {
                clip,
                model,
                contact,
                first_person,
                with: with.clone(),
            };
            let which = blow.map_or_else(String::new, |blow| format!(", blow {blow}"));
            let at = format!("{}: strike with {with}{which}", source.file);
            if blow.is_some_and(|blow| !(1..=MAX_BLOWS).contains(&usize::from(blow))) {
                self.error(&at, format!("a chain has 1 to {MAX_BLOWS} blows"));
            }
            self.arm(&at, source, &mut clip);
            let of = (with, blow);
            fill(&mut slots.strike, of, clip, &at, source, &mut self.errors);
        }
        for mut clip in read.hold {
            let at = format!("{}: hold with {}", source.file, clip.with);
            self.clip(&at, source.pack, &clip.clip, &mut clip.model);
            self.clip_name(&at, clip.first_person.as_deref());
            self.in_hand(&at, source, &clip.with);
            let with = clip.with.clone();
            fill(&mut slots.hold, with, clip, &at, source, &mut self.errors);
        }
        for clip in read.consume {
            self.held_in_use(("consume", source), clip, &mut slots.consume);
        }
        for clip in read.draw {
            if !(clip.end_particles.is_empty() && clip.end_sounds.is_empty()) {
                let at = format!("{}: draw with {}", source.file, clip.with);
                let message = "`end_particles` and `end_sounds` are of what is consumed: what is let go says its own \
                               as it flies"
                    .to_owned();
                self.error(&at, message);
            }
            self.held_in_use(("draw", source), clip, &mut slots.draw);
        }
        for (name, mut clip) in read.emote {
            let at = format!("{}: emote `{name}`", source.file);
            self.clip(&at, source.pack, &clip.clip, &mut clip.model);
            self.fade(&at, clip.fade_ms);
            self.particles(&at, &clip.particles);
            self.sounds(&at, &clip.sounds);
            self.named(&at, source, &name);
            fill(&mut slots.emote, name, clip, &at, source, &mut self.errors);
        }
        for (name, mut clip) in read.status {
            let at = format!("{}: status `{name}`", source.file);
            self.clip(&at, source.pack, &clip.clip, &mut clip.model);
            self.fade(&at, clip.fade_ms);
            self.particles(&at, &clip.particles);
            self.sounds(&at, &clip.sounds);
            self.named(&at, source, &name);
            fill(&mut slots.status, name, clip, &at, source, &mut self.errors);
        }
        for (poise, value) in read.poise {
            let at = format!("{}: poise {}", source.file, poise.name());
            // No number is in no range.
            if !poise.range().contains(&value) {
                let (min, max) = poise.range().into_inner();
                self.error(&at, format!("{value}, expected {min} to {max}"));
            }
            fill(
                &mut slots.poise,
                poise,
                value,
                &at,
                source,
                &mut self.errors,
            );
        }
        self.found.insert(character, slots);
    }

    /// `name` is of the pack of `source`, or of one it depends on.
    fn within_reach(&mut self, source: Source<'_>, name: &str) {
        let pack = name.split(':').next().unwrap_or_default();
        if !source.needs.contains(pack) {
            let message = format!("`{name}` is of a pack this one does not depend on");
            self.error(source.file, message);
        }
    }

    /// The clip of an arm that strikes, for whatever it does.
    fn arm(&mut self, at: &str, source: Source<'_>, clip: &mut StrikeClip) {
        self.clip(at, source.pack, &clip.clip, &mut clip.model);
        // Not `<=`: a contact that is no number is refused too.
        if !(clip.contact > 0.0 && clip.contact.is_finite()) {
            let message = format!("a `contact` of {}, expected above 0", clip.contact);
            self.error(at, message);
        }
        self.clip_name(at, clip.first_person.as_deref());
        self.in_hand(at, source, &clip.with);
    }

    /// The item or the class an entry is for.
    /// `clip`, an entry of the list `what`, plays while the item in hand is held in use: it goes in `slots`.
    fn held_in_use(
        &mut self,
        (what, source): (&str, Source<'_>),
        mut clip: super::ConsumeClip,
        slots: &mut BTreeMap<InHand, Entry<super::ConsumeClip>>,
    ) {
        let at = format!("{}: {what} with {}", source.file, clip.with);
        self.clip(&at, source.pack, &clip.clip, &mut clip.model);
        self.clip_name(&at, clip.first_person.as_deref());
        self.fade(&at, clip.fade_ms);
        for particles in [&clip.particles, &clip.end_particles] {
            self.particles(&at, particles);
        }
        for sounds in [&clip.sounds, &clip.end_sounds] {
            self.sounds(&at, sounds);
        }
        let particles = (clip.end_particles.iter()).map(|one| (one.at_s, one.every_s));
        let sounds = (clip.end_sounds.iter()).map(|one| (one.at_s, one.every_s));
        if (particles.chain(sounds)).any(|(at_s, every_s)| at_s > 0.0 || every_s.is_some()) {
            let message = "what comes at its end has no `at_s` nor `every_s`".to_owned();
            self.error(&at, message);
        }
        self.in_hand(&at, source, &clip.with);
        let with = clip.with.clone();
        fill(slots, with, clip, &at, source, &mut self.errors);
    }

    fn in_hand(&mut self, at: &str, source: Source<'_>, with: &InHand) {
        if let InHand::Class(name) | InHand::Item(name) = with {
            self.named(at, source, name);
        }
    }

    /// The `namespace:name` an entry is for.
    fn named(&mut self, at: &str, source: Source<'_>, name: &str) {
        if is_valid_name(name) {
            self.within_reach(Source { file: at, ..source }, name);
        } else {
            self.error(at, "expected `namespace:name`".to_owned());
        }
    }

    fn particles(&mut self, at: &str, particles: &[ClipParticles]) {
        for problem in clip_problems(particles) {
            self.error(at, problem);
        }
    }

    fn sounds(&mut self, at: &str, sounds: &[ClipSounds]) {
        for problem in sounds::clip_problems(sounds) {
            self.error(at, problem);
        }
    }

    fn fade(&mut self, at: &str, fade_ms: Option<u16>) {
        if fade_ms.is_some_and(|fade| fade > MAX_CLIP_FADE_MS) {
            self.error(at, format!("a `fade_ms` past {MAX_CLIP_FADE_MS}"));
        }
    }

    fn clip_name(&mut self, at: &str, clip: Option<&str>) {
        if clip.is_some_and(|clip| clip.is_empty() || clip.len() > MAX_CLIP_NAME_BYTES) {
            let message = format!("a clip's name takes 1 to {MAX_CLIP_NAME_BYTES} bytes");
            self.error(at, message);
        }
    }

    /// The name of a clip and its model's path, made one from the content folder.
    fn clip(&mut self, at: &str, pack: &str, clip: &str, model: &mut Option<String>) {
        self.clip_name(at, Some(clip));
        if let Some(path) = model {
            if !is_pack_path(path, "glb") {
                let message =
                    format!("model `{path}`: expected a path as `assets/models/name.glb`");
                self.error(at, message);
            }
            *path = format!("{pack}/{path}");
        }
    }

    fn whole(mut self) -> Result<BTreeMap<String, CharacterAnimations>, LoadError> {
        let mut all = BTreeMap::new();
        for character in self.characters {
            let slots = self.found.remove(character).unwrap_or_default();
            // A file refused may have filled it.
            if self.errors.is_empty() && !slots.body.contains_key(&BodySlot::Idle) {
                let message = "no pack fills its `idle` slot".to_owned();
                self.error(&format!("character `{character}`"), message);
            }
            for (what, count, most) in [
                ("mine", slots.mine.len(), MAX_HAND_CLIPS),
                ("strike", slots.strike.len(), MAX_HAND_CLIPS),
                ("use", slots.uses.len(), MAX_HAND_CLIPS),
                ("hold", slots.hold.len(), MAX_HAND_CLIPS),
                ("consume", slots.consume.len(), MAX_HAND_CLIPS),
                ("draw", slots.draw.len(), MAX_HAND_CLIPS),
                ("emote", slots.emote.len(), MAX_EMOTES),
                ("status", slots.status.len(), MAX_STATUS_CLIPS),
            ] {
                if count > most {
                    let message = format!("{count} `{what}` entries, at most {most}");
                    self.error(&format!("character `{character}`"), message);
                }
            }
            let animations = CharacterAnimations {
                body: filled(slots.body),
                mine: filled(slots.mine),
                strike: filled(slots.strike),
                uses: filled(slots.uses),
                hold: filled(slots.hold),
                consume: filled(slots.consume),
                draw: filled(slots.draw),
                emote: filled(slots.emote),
                status: filled(slots.status),
                poise: filled(slots.poise),
            };
            let (calm, hard) = (Poise::LandCalm, Poise::LandHard);
            if self.errors.is_empty() && animations.holds(calm) >= animations.holds(hard) {
                let said = |poise: Poise| {
                    let from = animations.poise.get(&poise);
                    let from = from.map_or("no pack says it", |filled| filled.file.as_str());
                    format!("`{}` is {} ({from})", poise.name(), animations.holds(poise))
                };
                let message = format!("{}, expected below: {}", said(calm), said(hard));
                self.error(&format!("character `{character}`: poise"), message);
            }
            all.insert(character.clone(), animations);
        }
        if self.errors.is_empty() {
            Ok(all)
        } else {
            Err(LoadError::Invalid(self.errors))
        }
    }
}

fn filled<K: Ord, T>(slots: BTreeMap<K, Entry<T>>) -> BTreeMap<K, Filled<T>> {
    (slots.into_iter())
        .map(|(slot, entry)| (slot, entry.filled))
        .collect()
}

/// Puts `clip` in its slot: over the entry of a pack this one depends on, else refused.
fn fill<K: Ord, T>(
    slots: &mut BTreeMap<K, Entry<T>>,
    slot: K,
    clip: T,
    at: &str,
    source: Source<'_>,
    errors: &mut Vec<ContentError>,
) {
    let mut replaced = Vec::new();
    if let Some(before) = slots.remove(&slot) {
        if before.pack == source.pack || !source.needs.contains(&before.pack) {
            errors.push(error_at(
                at,
                format!(
                    "already filled by {}: only a pack that depends on `{}` replaces it",
                    before.filled.file, before.pack
                ),
            ));
        }
        replaced = before.filled.replaced;
        replaced.push(before.filled.file);
    }
    let entry = Entry {
        pack: source.pack.to_owned(),
        filled: Filled {
            clip,
            file: source.file.to_owned(),
            replaced,
        },
    };
    slots.insert(slot, entry);
}
