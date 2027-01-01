//! Reads and checks the sounds of a set of packs, every error collected.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::de::DeserializeOwned;

use super::file::{AmbienceFile, SetFile, SoundFile};
use super::places::{Ambience, Band, Near, NowAndThen};
use super::{
    MAX_AMBIENCES, MAX_NEAR, MAX_RECORDINGS, MAX_SETS, MAX_SOUND_FILE_BYTES, MAX_SOUND_NAME_BYTES,
    MAX_SOUNDS, Sound, SoundSet, Sounds,
};
use crate::appearance::AppearanceEntry;
use crate::appearance::sounds::{MOST_MUFFLES, OwnSounds, checked_events, events_of, named};
use crate::between::Between;
use crate::checks::{Checks, replaced};
use crate::lang::is_text_key;
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, LoadError, file_stem, line_of, parse_ron_with};

/// One pack's files: its folder as messages show it, those of its `assets/sounds/`, `assets/sound_sets/`,
/// `assets/ambiences/` and `assets/blocks/`, `(file name, contents)`.
#[derive(Clone, Copy, Debug)]
pub struct SoundPack<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    pub sounds: &'a [(S, S)],
    pub sets: &'a [(S, S)],
    pub ambiences: &'a [(S, S)],
    pub block_looks: &'a [(S, S)],
}

/// The sounds of `packs`, their sets and ambiences, and what their blocks say of them. That the
/// recordings are there is for the reader of [`Sounds::recordings`] to see.
pub fn load_sounds<S: AsRef<str>>(packs: &[SoundPack<'_, S>]) -> Result<Sounds, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut load = Load::default();
    for pack in packs {
        let needs = pack_set(&manifests, [pack.manifest.id.as_str()]);
        load.sounds
            .files(pack, "sounds", pack.sounds, &needs, &mut load.errors, sound);
        load.sets
            .files(pack, "sound_sets", pack.sets, &needs, &mut load.errors, set);
        load.ambiences.files(
            pack,
            "ambiences",
            pack.ambiences,
            &needs,
            &mut load.errors,
            ambience,
        );
        load.blocks(pack, &needs);
    }
    load.whole()
}

/// One read, and who wrote it.
struct Read<T> {
    file: String,
    what: T,
    replaces: Option<String>,
}

/// Those of one folder, by name.
struct All<T> {
    read: BTreeMap<String, Read<T>>,
    /// Those whose file could not be read: what names them is not at fault.
    broken: BTreeSet<String>,
}

impl<T> Default for All<T> {
    fn default() -> Self {
        Self {
            read: BTreeMap::new(),
            broken: BTreeSet::new(),
        }
    }
}

#[derive(Default)]
struct Load {
    sounds: All<Sound>,
    sets: All<SoundSet>,
    ambiences: All<Ambience>,
    blocks: BTreeMap<String, OwnSounds>,
    /// Each sound a block names, and each set: where, and which.
    sounds_named: Vec<(String, String)>,
    sets_named: Vec<(String, String)>,
    errors: Vec<ContentError>,
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Sounds {
        at: at.to_owned(),
        message,
    }
}

fn options() -> ron::Options {
    // A file writes `most: 3`, not `Some(3)`.
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

/// The error of the file at `at` that cannot be read, or what it holds.
fn parsed<F: DeserializeOwned>(at: &str, name: &str, text: &str) -> Result<F, ContentError> {
    if text.len() > MAX_SOUND_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_SOUND_FILE_BYTES}", text.len());
        return Err(problem(at, message));
    }
    if name.len() > MAX_SOUND_NAME_BYTES {
        let message = format!("`{name}` is past {MAX_SOUND_NAME_BYTES} bytes");
        return Err(problem(at, message));
    }
    parse_ron_with(&options(), text).map_err(|error| ContentError::Parse {
        file: at.to_owned(),
        error,
    })
}

impl<T> All<T> {
    /// Reads `files`, those of `assets/<folder>/` of `pack`, each into what `read` makes of it.
    fn files<S: AsRef<str>, F: DeserializeOwned>(
        &mut self,
        pack: &SoundPack<'_, S>,
        folder: &str,
        files: &[(S, S)],
        needs: &BTreeSet<String>,
        errors: &mut Vec<ContentError>,
        read: fn(F, &str, &mut Checks<'_>) -> (T, Option<String>),
    ) {
        for (file_name, text) in files {
            let file_name = file_name.as_ref();
            let file = format!("{}/assets/{folder}/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            let written = match parsed::<F>(&file, &name, text.as_ref()) {
                Ok(written) => written,
                Err(error) => {
                    errors.push(error);
                    self.broken.insert(name);
                    continue;
                }
            };
            let mut checks = Checks {
                at: file.clone(),
                pack: &pack.manifest.id,
                needs,
                errors,
                problem,
            };
            let (what, replaces) = read(written, &name, &mut checks);
            let replaces = replaces.and_then(|other| checks.replaces(&other));
            self.read.insert(
                name,
                Read {
                    file,
                    what,
                    replaces,
                },
            );
        }
    }

    /// Each of `named` is there, as is each one replaced.
    fn check(&self, what: &str, named: &[(String, String)], errors: &mut Vec<ContentError>) {
        let replaced = self.read.values().filter_map(|read| {
            let name = read.replaces.as_ref()?;
            Some((format!("{}: replaces", read.file), name))
        });
        let named = named.iter().map(|(at, name)| (at.clone(), name));
        for (at, name) in named.chain(replaced) {
            if !self.read.contains_key(name) && !self.broken.contains(name) {
                let message = format!("no loaded pack has the {what} `{name}`");
                errors.push(problem(&at, message));
            }
        }
    }

    /// Which is there in place of each one replaced.
    fn taken(&self, errors: &mut Vec<ContentError>) -> BTreeMap<String, String> {
        let said = (self.read.iter())
            .map(|(name, read)| (name.as_str(), read.file.as_str(), read.replaces.as_deref()));
        replaced(said, problem, errors)
    }

    /// Each by its name, one replaced as the other.
    fn by_name(self, taken: &BTreeMap<String, String>) -> BTreeMap<String, Arc<T>> {
        let all: BTreeMap<String, Arc<T>> = (self.read.into_iter())
            .map(|(name, read)| (name, Arc::new(read.what)))
            .collect();
        let shown = all.keys().filter_map(|name| {
            let shown = taken.get(name).unwrap_or(name);
            Some((name.clone(), Arc::clone(all.get(shown)?)))
        });
        shown.collect()
    }
}

fn sound(file: SoundFile, name: &str, checks: &mut Checks<'_>) -> (Sound, Option<String>) {
    checks.count("files", file.files.len(), 1..=MAX_RECORDINGS);
    checks.count("at_once", file.at_once, 1..=16);
    if let Some(key) = file.says.as_deref().filter(|key| !is_text_key(key)) {
        checks.refuse(format!(
            "`says`: `{key}`, expected the key of a text, `pack.path`"
        ));
    }
    let files = file
        .files
        .iter()
        .filter_map(|name| checks.name("files", name));
    let sound = Sound {
        name: name.to_owned(),
        files: files.collect(),
        volume: checks.span("volume", file.volume, 0.0..=4.0),
        pitch: checks.span("pitch", file.pitch, 0.25..=4.0),
        heard_from: checks.within("heard_from", file.heard_from, 1.0..=128.0),
        category: file.category,
        at_once: file.at_once,
        warns: file.warns,
        echoes: checks.within("echoes", file.echoes, 0.0..=2.0),
        muffled: checks.within("muffled", file.muffled, 0.0..=2.0),
        says: file.says,
    };
    (sound, file.replaces)
}

fn set(file: SetFile, _: &str, checks: &mut Checks<'_>) -> (SoundSet, Option<String>) {
    let set = SoundSet {
        muffles: checks.within("muffles", file.muffles, 0.0..=MOST_MUFFLES),
        echoes: checks.within("echoes", file.echoes, 0.0..=1.0),
        events: checked_events(events_of!(file), checks),
    };
    (set, file.replaces)
}

fn ambience(file: AmbienceFile, _: &str, checks: &mut Checks<'_>) -> (Ambience, Option<String>) {
    if file.around.is_some() && file.every_s.is_none() {
        checks.refuse("`around` needs `every_s`: what goes on is all around".to_owned());
    }
    let now_and_then = file.every_s.map(|every_s| NowAndThen {
        every_s: checks.span("every_s", every_s, 0.2..=3600.0),
        around: checks.span(
            "around",
            file.around.unwrap_or(Between::new(8.0, 24.0)),
            1.0..=96.0,
        ),
    });
    if let Some((from, to)) = file.hours {
        for hour in [from, to] {
            checks.within("hours", hour, 0.0..=24.0);
        }
    }
    checks.count("near", file.near.len(), 0..=MAX_NEAR);
    let near = (file.near.into_iter().enumerate()).map(|(i, near)| {
        let of = checks.names(&format!("near[{i}].of"), near.of);
        if of.is_empty() {
            checks.refuse(format!("`near[{i}].of`: expected names of blocks"));
        }
        // Not `<=`: no number is refused too.
        if !(near.least >= 0.0 && near.whole > near.least && near.whole <= 1e6) {
            checks.refuse(format!(
                "`near[{i}]`: `least` is {} and `whole` {}, expected 0 or more, then more than it",
                near.least, near.whole
            ));
        }
        Near { of, ..near }
    });
    let near = near.collect();
    let fluid: Vec<String> = file.in_fluid.into_iter().collect();
    let ambience = Ambience {
        sound: checks.name("sound", &file.sound).unwrap_or_default(),
        volume: checks.within("volume", file.volume, 0.0..=4.0),
        now_and_then,
        biomes: checks.names("biomes", file.biomes),
        not_biomes: checks.names("not_biomes", file.not_biomes),
        weathers: checks.names("weathers", file.weathers),
        falls: file.falls,
        hours: file.hours,
        hours_fade: checks.within("hours_fade", file.hours_fade, 0.0..=6.0),
        open: file.open.map(|span| place(checks, "open", span)),
        room: file.room.map(|span| place(checks, "room", span)),
        height: file.height.map(|span| place(checks, "height", span)),
        under: file.under.map(|span| place(checks, "under", span)),
        sky_light: file.sky_light.map(|span| place(checks, "sky_light", span)),
        near,
        in_fluid: checks.names("in_fluid", fluid).pop(),
        quiets: checks.within("quiets", file.quiets, 0.0..=1.0),
        fade_s: checks.within("fade_s", file.fade_s, 0.05..=60.0),
    };
    (ambience, file.replaces)
}

fn place(checks: &mut Checks<'_>, name: &str, span: Band) -> Band {
    for (field, value) in [("least", span.least), ("most", span.most)] {
        if let Some(value) = value {
            checks.within(&format!("{name}.{field}"), value, -100_000.0..=100_000.0);
        }
    }
    checks.within(&format!("{name}.fade"), span.fade, 0.0..=100_000.0);
    if let (Some(least), Some(most)) = (span.least, span.most)
        && least > most
    {
        checks.refuse(format!("`{name}`: `least` {least} is above `most` {most}"));
    }
    span
}

impl Load {
    fn blocks<S: AsRef<str>>(&mut self, pack: &SoundPack<'_, S>, needs: &BTreeSet<String>) {
        for (file_name, text) in pack.block_looks {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            // Its name is the business of the looks' own reader.
            let Some(stem) = file_stem(file_name, "ron") else {
                continue;
            };
            let file = format!("{}/assets/blocks/{file_name}", pack.dir);
            let entry = match parse_ron_with::<AppearanceEntry>(&options(), text) {
                Ok(entry) => entry,
                Err(error) => {
                    self.errors.push(ContentError::Parse { file, error });
                    continue;
                }
            };
            let Some(sounds) = entry.sounds else {
                continue;
            };
            let at = match line_of(text, "sounds:") {
                Some(line) => format!("{file}:{line}: sounds"),
                None => format!("{file}: sounds"),
            };
            let own = sounds.checked(&mut Checks {
                at: at.clone(),
                pack: &pack.manifest.id,
                needs,
                errors: &mut self.errors,
                problem,
            });
            let named = own.named();
            self.sounds_named
                .extend(named.map(|(field, name)| (format!("{at}.{field}"), name.to_owned())));
            let set = own.set.iter();
            self.sets_named
                .extend(set.map(|name| (format!("{at}.set"), name.clone())));
            self.blocks
                .insert(format!("{}:{stem}", pack.manifest.id), own);
        }
    }

    fn whole(mut self) -> Result<Sounds, LoadError> {
        let errors = &mut self.errors;
        for (folder, count, most) in [
            ("assets/sounds", self.sounds.read.len(), MAX_SOUNDS),
            ("assets/sound_sets", self.sets.read.len(), MAX_SETS),
            ("assets/ambiences", self.ambiences.read.len(), MAX_AMBIENCES),
        ] {
            if count > most {
                errors.push(problem(folder, format!("{count} files, at most {most}")));
            }
        }
        let mut named_sounds = std::mem::take(&mut self.sounds_named);
        for read in self.sets.read.values() {
            let named = named(&read.what.events);
            named_sounds.extend(
                named.map(|(event, name)| (format!("{}: {event}", read.file), name.to_owned())),
            );
        }
        for read in self.ambiences.read.values() {
            // One that could not be read is told already.
            if !read.what.sound.is_empty() {
                named_sounds.push((format!("{}: sound", read.file), read.what.sound.clone()));
            }
        }
        self.sounds.check("sound", &named_sounds, errors);
        self.sets.check("set of sounds", &self.sets_named, errors);
        self.ambiences.check("ambience", &[], errors);
        let sounds_taken = self.sounds.taken(errors);
        let sets_taken = self.sets.taken(errors);
        let ambiences_taken = self.ambiences.taken(errors);
        if !errors.is_empty() {
            return Err(LoadError::Invalid(self.errors));
        }
        let sound = |name: &String| Some(Arc::new(self.sounds.read.get(name)?.what.clone()));
        let replaced = (sounds_taken.iter())
            .filter_map(|(old, new)| Some((sound(old)?, sound(new)?)))
            .collect();
        let mut ambiences = self.ambiences.by_name(&BTreeMap::new());
        ambiences.retain(|name, _| !ambiences_taken.contains_key(name));
        Ok(Sounds {
            sounds: self.sounds.by_name(&sounds_taken),
            sets: self.sets.by_name(&sets_taken),
            ambiences,
            blocks: self.blocks,
            replaced,
        })
    }
}
