//! Reads and checks the looks of the statuses and harms of a set of packs, every error collected.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::de::DeserializeOwned;

use super::{
    BurstFile, BurstParticles, BurstSound, Flash, FlashFile, HarmLook, HarmLookFile, LastingFile,
    MAX_GIVEN, MAX_STATUS_LOOK_BYTES, MAX_STATUS_LOOKS, Shake, StatusLook, StatusLookFile,
    StatusLooks, Tint, TintFile,
};
use crate::checks::Checks;
use crate::lang::is_text_key;
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

/// One pack's files: its folder as messages show it, those of its `assets/statuses/` and of its
/// `assets/harms/`, `(file name, contents)`.
#[derive(Clone, Copy, Debug)]
pub struct StatusLookPack<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    pub statuses: &'a [(S, S)],
    pub harms: &'a [(S, S)],
}

/// The looks of the statuses and harms of `packs`. That the effects, sounds and pictures they name are
/// there is seen as they are shown.
pub fn load_status_looks<S: AsRef<str>>(
    packs: &[StatusLookPack<'_, S>],
) -> Result<StatusLooks, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut errors = Vec::new();
    let mut statuses = All::default();
    let mut harms = All::default();
    for pack in packs {
        let needs = pack_set(&manifests, [pack.manifest.id.as_str()]);
        let of = Of {
            dir: pack.dir,
            pack: &pack.manifest.id,
            needs: &needs,
        };
        statuses.files(&of, "statuses", pack.statuses, &mut errors, status);
        harms.files(&of, "harms", pack.harms, &mut errors, harm);
    }
    let looks = StatusLooks {
        statuses: statuses.whole("statuses", &mut errors),
        harms: harms.whole("harms", &mut errors),
    };
    if errors.is_empty() {
        Ok(looks)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The pack being read: its folder as messages show it, its id and those it needs.
struct Of<'a> {
    dir: &'a str,
    pack: &'a str,
    needs: &'a BTreeSet<String>,
}

/// The looks of one folder, by what they show.
struct All<T> {
    own: BTreeMap<String, T>,
    /// Those that take the place of one of another pack, each with its file.
    instead: BTreeMap<String, (String, T)>,
}

impl<T> Default for All<T> {
    fn default() -> Self {
        Self {
            own: BTreeMap::new(),
            instead: BTreeMap::new(),
        }
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::StatusLook {
        at: at.to_owned(),
        message,
    }
}

fn parsed<F: DeserializeOwned>(file: &str, text: &str) -> Result<F, ContentError> {
    if text.len() > MAX_STATUS_LOOK_BYTES {
        let message = format!("{} bytes, at most {MAX_STATUS_LOOK_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `icon: "poison"`, not `Some("poison")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

impl<T> All<T> {
    /// Reads `files`, those of `assets/<folder>/` of `of`, each into what `read` makes of it.
    fn files<S: AsRef<str>, F: DeserializeOwned>(
        &mut self,
        of: &Of<'_>,
        folder: &str,
        files: &[(S, S)],
        errors: &mut Vec<ContentError>,
        read: fn(F, &mut Checks<'_>) -> (T, Option<String>),
    ) {
        for (file_name, text) in files {
            let file_name = file_name.as_ref();
            let file = format!("{}/assets/{folder}/{file_name}", of.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let written = match parsed(&file, text.as_ref()) {
                Ok(written) => written,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let checks = &mut Checks {
                at: file.clone(),
                pack: of.pack,
                needs: of.needs,
                errors: &mut *errors,
                problem,
            };
            let (look, replaces) = read(written, checks);
            let Some(other) = replaces else {
                self.own.insert(format!("{}:{stem}", of.pack), look);
                continue;
            };
            let at = format!("{file}: replaces `{other}`");
            if let Some((before, _)) = self.instead.insert(other, (file, look)) {
                errors.push(problem(
                    &at,
                    format!("{before} replaces it too: only one may"),
                ));
            }
        }
    }

    fn whole(self, folder: &str, errors: &mut Vec<ContentError>) -> BTreeMap<String, Arc<T>> {
        let mut all = self.own;
        let instead = self.instead.into_iter();
        all.extend(instead.map(|(name, (_, look))| (name, look)));
        if all.len() > MAX_STATUS_LOOKS {
            let message = format!("{} looks, at most {MAX_STATUS_LOOKS}", all.len());
            errors.push(problem(&format!("assets/{folder}"), message));
        }
        (all.into_iter())
            .map(|(name, look)| (name, Arc::new(look)))
            .collect()
    }
}

fn status(file: StatusLookFile, checks: &mut Checks<'_>) -> (StatusLook, Option<String>) {
    if let Some(name) = file.name.as_deref().filter(|name| !is_text_key(name)) {
        checks.refuse(format!("`name`: `{name}` is no key of a text, `pack.path`"));
    }
    let replaces = file.replaces.and_then(|other| checks.replaces(&other));
    let look = StatusLook {
        name: file.name,
        icon: file.icon.and_then(|icon| checks.name("icon", &icon)),
        harmful: file.harmful,
        hidden: file.hidden,
        tint: file.tint.map(|tint| checks.tint("tint", &tint)),
        veil: file.veil.map(|veil| checks.tint("veil", &veil)),
        starts: checks.burst("starts.", file.starts),
        lasts: checks.lasting(file.lasts),
        ends: checks.burst("ends.", file.ends),
    };
    (look, replaces)
}

fn harm(file: HarmLookFile, checks: &mut Checks<'_>) -> (HarmLook, Option<String>) {
    let replaces = file.replaces.and_then(|other| checks.replaces(&other));
    let given = BurstFile {
        particles: file.particles,
        sounds: file.sounds,
    };
    let look = HarmLook {
        flash: file.flash.map(|flash| checks.flash("flash", &flash)),
        veil: file.veil.map(|veil| checks.flash("veil", &veil)),
        shake: file.shake.map(|shake| Shake {
            degrees: checks.within("shake.degrees", shake.degrees, 0.0..=15.0),
            for_s: checks.within("shake.for_s", shake.for_s, 0.05..=5.0),
        }),
        given: checks.burst("", given),
    };
    (look, replaces)
}

impl Checks<'_> {
    fn tint(&mut self, field: &str, file: &TintFile) -> Tint {
        Tint {
            color: self.color(&format!("{field}.color"), &file.color),
            strength: self.within(&format!("{field}.strength"), file.strength, 0.0..=1.0),
            every_s: (file.every_s)
                .map(|every| self.within(&format!("{field}.every_s"), every, 0.2..=60.0)),
        }
    }

    fn flash(&mut self, field: &str, file: &FlashFile) -> Flash {
        Flash {
            color: self.color(&format!("{field}.color"), &file.color),
            strength: self.within(&format!("{field}.strength"), file.strength, 0.0..=1.0),
            for_s: self.within(&format!("{field}.for_s"), file.for_s, 0.05..=5.0),
        }
    }

    /// `name` whole; as it was, and refused, when it is none.
    fn whole_name(&mut self, field: &str, name: String) -> String {
        self.name(field, &name).unwrap_or(name)
    }

    /// `of` is what holds them in the file, with its dot.
    fn burst(&mut self, of: &str, file: BurstFile) -> BurstFile {
        let (particles, sounds) = (format!("{of}particles"), format!("{of}sounds"));
        self.count(&particles, file.particles.len(), 0..=MAX_GIVEN);
        self.count(&sounds, file.sounds.len(), 0..=MAX_GIVEN);
        BurstFile {
            particles: (file.particles.into_iter())
                .map(|one| {
                    self.vector(&format!("{particles}.offset"), one.offset, 8.0);
                    BurstParticles {
                        effect: self.whole_name(&format!("{particles}.effect"), one.effect),
                        ..one
                    }
                })
                .collect(),
            sounds: (file.sounds.into_iter())
                .map(|one| BurstSound {
                    sound: self.whole_name(&format!("{sounds}.sound"), one.sound),
                    ..one
                })
                .collect(),
        }
    }

    fn lasting(&mut self, mut file: LastingFile) -> LastingFile {
        self.count("lasts.particles", file.particles.len(), 0..=MAX_GIVEN);
        self.count("lasts.sounds", file.sounds.len(), 0..=MAX_GIVEN);
        for one in &mut file.particles {
            self.vector("lasts.particles.offset", one.offset, 8.0);
            self.rate("lasts.particles.per_s", one.per_s);
            let effect = std::mem::take(&mut one.effect);
            one.effect = self.whole_name("lasts.particles.effect", effect);
        }
        for one in &mut file.sounds {
            self.rate("lasts.sounds.per_s", one.per_s);
            let sound = std::mem::take(&mut one.sound);
            one.sound = self.whole_name("lasts.sounds.sound", sound);
        }
        file
    }

    fn rate(&mut self, field: &str, per_s: f32) {
        // Not `<=`: no number is refused too.
        if !(per_s > 0.0 && per_s <= 20.0) {
            self.refuse(format!("`{field}` is {per_s}, expected above 0, to 20"));
        }
    }
}
