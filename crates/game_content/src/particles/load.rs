//! Reads and checks the particles of a set of packs, every error collected.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::sync::Arc;

use game_voxel::registry::is_valid_name;

use super::blocks::whole_name;
use super::file::{AppearsFile, EmitterFile, ParticleFile};
use super::{
    Appears, AtBlocks, AtFluids, Between, Blending, Effect, EffectPlace, Emitter, FramesPlayed,
    MAX_APPEARS, MAX_EFFECT_NAME_BYTES, MAX_EFFECTS, MAX_EMITTERS, MAX_LIFE_KEYS,
    MAX_PARTICLE_FILE_BYTES, MAX_PICTURE_IMAGES, MAX_STARTED, OverLife, ParticleLook, Particles,
    Rgb,
};
use crate::appearance::AppearanceEntry;
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, LoadError, file_stem, line_of, parse_hex_color, parse_ron_with};

/// One pack's files: its folder as messages show it, those of its `assets/particles/` and of its
/// `assets/blocks/`, `(file name, contents)`.
#[derive(Clone, Copy, Debug)]
pub struct ParticlePack<'a, S> {
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    pub effects: &'a [(S, S)],
    pub block_looks: &'a [(S, S)],
}

/// The effects of `packs` and what their blocks say of them.
pub fn load_particles<S: AsRef<str>>(
    packs: &[ParticlePack<'_, S>],
) -> Result<Particles, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut load = Load::default();
    for pack in packs {
        let needs = pack_set(&manifests, [pack.manifest.id.as_str()]);
        load.effects(pack, &needs);
        load.blocks(pack, &needs);
    }
    load.whole()
}

/// An effect read, and who wrote it.
struct Read {
    file: String,
    effect: Effect,
    replaces: Option<String>,
}

#[derive(Default)]
struct Load {
    effects: BTreeMap<String, Read>,
    /// The effects whose file could not be read: what names them is not at fault.
    broken: BTreeSet<String>,
    blocks: BTreeMap<String, super::BlockParticles>,
    /// Each effect a block names: where, and which.
    named: Vec<(String, String)>,
    errors: Vec<ContentError>,
}

fn problem(at: &str, message: impl Into<String>) -> ContentError {
    ContentError::Particles {
        at: at.to_owned(),
        message: message.into(),
    }
}

impl Load {
    fn effects<S: AsRef<str>>(&mut self, pack: &ParticlePack<'_, S>, needs: &BTreeSet<String>) {
        for (file_name, text) in pack.effects {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/assets/particles/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                self.errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            if let Some(read) = self.effect(&file, text, &name, needs) {
                self.effects.insert(name, read);
            } else {
                self.broken.insert(name);
            }
        }
    }

    fn effect(
        &mut self,
        file: &str,
        text: &str,
        name: &str,
        needs: &BTreeSet<String>,
    ) -> Option<Read> {
        if text.len() > MAX_PARTICLE_FILE_BYTES {
            let message = format!("{} bytes, at most {MAX_PARTICLE_FILE_BYTES}", text.len());
            self.errors.push(problem(file, message));
            return None;
        }
        if name.len() > MAX_EFFECT_NAME_BYTES {
            let message = format!("`{name}` is past {MAX_EFFECT_NAME_BYTES} bytes");
            self.errors.push(problem(file, message));
            return None;
        }
        // `implicit_some`: a file writes `count: 3`, not `Some(3)`.
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        let read: ParticleFile = match parse_ron_with(&options, text) {
            Ok(read) => read,
            Err(error) => {
                let file = file.to_owned();
                self.errors.push(ContentError::Parse { file, error });
                return None;
            }
        };
        let pack = name.split(':').next().unwrap_or_default();
        let checks = &mut Checks {
            at: file.to_owned(),
            pack,
            needs,
            errors: &mut self.errors,
        };
        let seen_from = checks.within("seen_from", read.seen_from, 4.0..=128.0);
        checks.count("emitters", read.emitters.len(), 1..=MAX_EMITTERS);
        checks.count("appears", read.appears.len(), 0..=MAX_APPEARS);
        let replaces = read.replaces.and_then(|other| {
            let whole = checks.name("replaces", &other)?;
            if whole.split(':').next() == Some(pack) {
                checks.refuse(format!(
                    "`replaces: \"{other}\"`: an effect of this pack itself"
                ));
            }
            Some(whole)
        });
        let emitters = (read.emitters.into_iter().enumerate())
            .map(|(i, emitter)| {
                checks.at = format!("{file}: emitters[{i}]");
                checks.emitter(emitter)
            })
            .collect();
        let appears = (read.appears.into_iter().enumerate())
            .map(|(i, appears)| {
                checks.at = format!("{file}: appears[{i}]");
                checks.appears(appears)
            })
            .collect();
        Some(Read {
            file: file.to_owned(),
            effect: Effect {
                seen_from,
                emitters,
                appears,
            },
            replaces,
        })
    }

    fn blocks<S: AsRef<str>>(&mut self, pack: &ParticlePack<'_, S>, needs: &BTreeSet<String>) {
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        for (file_name, text) in pack.block_looks {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            // Its name is the business of the looks' own reader.
            let Some(stem) = file_stem(file_name, "ron") else {
                continue;
            };
            let file = format!("{}/assets/blocks/{file_name}", pack.dir);
            let entry = match parse_ron_with::<AppearanceEntry>(&options, text) {
                Ok(entry) => entry,
                Err(error) => {
                    self.errors.push(ContentError::Parse { file, error });
                    continue;
                }
            };
            let Some(particles) = entry.particles else {
                continue;
            };
            let at = |field: &str| match line_of(text, "particles:") {
                Some(line) => format!("{file}:{line}: particles.{field}"),
                None => format!("{file}: particles.{field}"),
            };
            let mut wrong = Vec::new();
            let read = particles.checked(&pack.manifest.id, needs, &mut wrong);
            let wrong = wrong.into_iter();
            self.errors
                .extend(wrong.map(|(field, message)| problem(&at(&field), message)));
            let named = read.named();
            self.named
                .extend(named.map(|(field, name)| (at(&field), name.to_owned())));
            self.blocks
                .insert(format!("{}:{stem}", pack.manifest.id), read);
        }
    }

    fn whole(mut self) -> Result<Particles, LoadError> {
        if self.effects.len() > MAX_EFFECTS {
            let message = format!("{} effects, at most {MAX_EFFECTS}", self.effects.len());
            self.errors.push(problem("assets/particles", message));
            return Err(LoadError::Invalid(self.errors));
        }
        self.check_names();
        let taken = self.replaced();
        self.check_cycles(&taken);
        let effects: BTreeMap<String, Arc<Effect>> = (self.effects.into_iter())
            .map(|(name, read)| (name, Arc::new(read.effect)))
            .collect();
        let by_name = effects.keys().filter_map(|name| {
            let shown = taken.get(name).unwrap_or(name);
            Some((name.clone(), Arc::clone(effects.get(shown)?)))
        });
        let particles = Particles {
            effects: by_name.collect(),
            blocks: self.blocks,
        };
        let images: usize = particles
            .pictures()
            .values()
            .copied()
            .map(usize::from)
            .sum();
        if images > MAX_PICTURE_IMAGES {
            let message = format!("{images} images in all, at most {MAX_PICTURE_IMAGES}");
            self.errors.push(problem(super::PICTURES, message));
        }
        if self.errors.is_empty() {
            Ok(particles)
        } else {
            Err(LoadError::Invalid(self.errors))
        }
    }

    /// Every effect named is there.
    fn check_names(&mut self) {
        let mut named = std::mem::take(&mut self.named);
        for read in self.effects.values() {
            for (i, emitter) in read.effect.emitters.iter().enumerate() {
                let started = [
                    ("at_contact", &emitter.at_contact),
                    ("at_end", &emitter.at_end),
                ];
                for (field, names) in started {
                    let at = format!("{}: emitters[{i}].{field}", read.file);
                    named.extend(names.iter().map(|name| (at.clone(), name.clone())));
                }
            }
            let replaces = read.replaces.iter();
            let at = format!("{}: replaces", read.file);
            named.extend(replaces.map(|name| (at.clone(), name.clone())));
        }
        for (at, name) in named {
            if !self.effects.contains_key(&name) && !self.broken.contains(&name) {
                let message = format!("no loaded pack has the effect `{name}`");
                self.errors.push(problem(&at, message));
            }
        }
    }

    /// Which effect is shown in place of each one replaced, the last of those that replace each other.
    fn replaced(&mut self) -> BTreeMap<String, String> {
        let mut by: BTreeMap<&str, &str> = BTreeMap::new();
        for (name, read) in &self.effects {
            let Some(replaced) = &read.replaces else {
                continue;
            };
            if let Some(other) = by.insert(replaced, name) {
                let other = self.effects.get(other).map_or("", |read| &read.file);
                let message = format!("{other} replaces it too: only one effect may");
                let at = format!("{}: replaces `{replaced}`", read.file);
                self.errors.push(problem(&at, message));
            }
        }
        // A pack only replaces an effect of one it depends on, so that the way always ends.
        let last = |name: &str| {
            let mut shown = name;
            for _ in 0..by.len() {
                let Some(next) = by.get(shown) else {
                    break;
                };
                shown = next;
            }
            shown.to_owned()
        };
        by.keys()
            .map(|name| ((*name).to_owned(), last(name)))
            .collect()
    }

    /// No effect starts itself, by itself or through others.
    fn check_cycles(&mut self, taken: &BTreeMap<String, String>) {
        let shown = |name: &str| taken.get(name).cloned().unwrap_or_else(|| name.to_owned());
        let starts: BTreeMap<&str, BTreeSet<String>> = (self.effects.iter())
            .map(|(name, read)| {
                let emitters = read.effect.emitters.iter();
                let names = emitters.flat_map(|one| one.at_contact.iter().chain(&one.at_end));
                (name.as_str(), names.map(|name| shown(name)).collect())
            })
            .collect();
        // Those that start none, then those that start only them, until nothing more is taken out.
        let mut left: BTreeSet<&str> = starts.keys().copied().collect();
        loop {
            let ends: Vec<&str> = (left.iter().copied())
                .filter(|name| {
                    starts[name]
                        .iter()
                        .all(|next| !left.contains(next.as_str()))
                })
                .collect();
            if ends.is_empty() {
                break;
            }
            for name in ends {
                left.remove(name);
            }
        }
        if !left.is_empty() {
            let names: Vec<&str> = left.into_iter().collect();
            let message = format!(
                "effects that start each other without end: {}",
                names.join(", ")
            );
            self.errors.push(problem("assets/particles", message));
        }
    }
}

/// Where an entry is, and the errors found so far.
struct Checks<'a> {
    at: String,
    pack: &'a str,
    needs: &'a BTreeSet<String>,
    errors: &'a mut Vec<ContentError>,
}

impl Checks<'_> {
    fn refuse(&mut self, message: String) {
        self.errors.push(problem(&self.at, message));
    }

    /// `value` if it is in `range`, else an error and the range's start.
    fn within(&mut self, name: &str, value: f32, range: RangeInclusive<f32>) -> f32 {
        // `contains` is false for NaN.
        if range.contains(&value) {
            return value;
        }
        let (least, most) = range.into_inner();
        self.refuse(format!("`{name}` is {value}, expected {least} to {most}"));
        least
    }

    fn span(&mut self, name: &str, span: Between, range: RangeInclusive<f32>) -> Between {
        let least = self.within(name, span.least, range.clone());
        let most = self.within(name, span.most, range);
        if least > most {
            self.refuse(format!(
                "`{name}` is ({least}, {most}), expected the least first"
            ));
        }
        Between::new(least, most)
    }

    fn vector(&mut self, name: &str, (x, y, z): (f32, f32, f32), most: f32) -> [f32; 3] {
        [x, y, z].map(|part| self.within(name, part, -most..=most))
    }

    fn count(&mut self, name: &str, count: usize, range: RangeInclusive<usize>) {
        if !range.contains(&count) {
            let (least, most) = range.into_inner();
            self.refuse(format!(
                "`{name}`: {count} entries, expected {least} to {most}"
            ));
        }
    }

    fn color(&mut self, name: &str, text: &str) -> Rgb {
        parse_hex_color(text).unwrap_or_else(|| {
            self.refuse(format!(
                "`{name}` is `{text}`, expected a colour `#rrggbb` (lowercase)"
            ));
            Rgb::default()
        })
    }

    fn name(&mut self, field: &str, name: &str) -> Option<String> {
        whole_name(name, self.pack, self.needs)
            .map_err(|message| self.refuse(format!("`{field}`: {message}")))
            .ok()
    }

    fn effects(&mut self, field: &str, names: &[String]) -> Vec<String> {
        self.count(field, names.len(), 0..=MAX_STARTED);
        (names.iter())
            .filter_map(|name| self.name(field, name))
            .collect()
    }

    /// Names of blocks, biomes or weathers: whatever packs have them.
    fn names(&mut self, field: &str, names: Vec<String>) -> Vec<String> {
        self.count(field, names.len(), 0..=64);
        for name in names.iter().filter(|name| !is_valid_name(name)) {
            self.refuse(format!("`{field}`: `{name}`, expected `pack:name`"));
        }
        names
    }

    fn over_life<T, U: Copy>(
        &mut self,
        name: &str,
        keys: Option<Vec<(f32, T)>>,
        mut value: impl FnMut(&mut Self, T) -> U,
    ) -> Option<OverLife<U>> {
        let keys = keys?;
        self.count(name, keys.len(), 1..=MAX_LIFE_KEYS);
        let mut before = f32::NEG_INFINITY;
        let mut read = Vec::new();
        for (when, written) in keys {
            let when = self.within(name, when, 0.0..=1.0);
            if when <= before {
                self.refuse(format!("`{name}`: {when} is not after {before}"));
            }
            before = when;
            read.push((when, value(self, written)));
        }
        OverLife::new(read)
    }

    fn look(&mut self, look: ParticleLook) -> ParticleLook {
        match look {
            ParticleLook::Square => ParticleLook::Square,
            ParticleLook::Block { pixels } => {
                self.within("pixels", f32::from(pixels), 1.0..=32.0);
                ParticleLook::Block { pixels }
            }
            ParticleLook::Picture {
                texture,
                frames,
                plays,
            } => {
                self.within("frames", f32::from(frames), 1.0..=64.0);
                if let FramesPlayed::PerSecond(rate) = plays {
                    self.within("per_second", rate, 0.1..=60.0);
                }
                let texture = self.name("texture", &texture).unwrap_or(texture);
                ParticleLook::Picture {
                    texture,
                    frames,
                    plays,
                }
            }
        }
    }

    fn place(&mut self, place: EffectPlace) -> EffectPlace {
        match place {
            EffectPlace::Place | EffectPlace::Middle => {}
            EffectPlace::Ball { radius, .. } | EffectPlace::Ring { radius } => {
                self.within("radius", radius, 0.0..=16.0);
            }
            EffectPlace::Box { size: (x, y, z) } => {
                for side in [x, y, z] {
                    self.within("size", side, 0.0..=32.0);
                }
            }
        }
        place
    }

    fn emitter(&mut self, file: EmitterFile) -> Emitter {
        if file.opacity_over_life.is_some() && file.drawn == Blending::Cut {
            self.refuse("`opacity_over_life` is for `drawn: soft` or `drawn: add`".to_owned());
        }
        if let AtBlocks::Bounces(share) = file.at_blocks {
            self.within("bounces", share, 0.0..=1.0);
        }
        let meets = file.at_blocks != AtBlocks::Through || file.at_fluids != AtFluids::Through;
        if !file.at_contact.is_empty() && !meets {
            self.refuse("`at_contact`: with `at_blocks: through` it meets none".to_owned());
        }
        self.count("color", file.color.len(), 0..=16);
        let toward = file.toward.and_then(|toward| {
            let [x, y, z] = self.vector("toward", toward, 1000.0);
            let long = x.hypot(y).hypot(z);
            if long < 1e-3 {
                self.refuse("`toward` goes nowhere".to_owned());
                return None;
            }
            Some([x / long, y / long, z / long])
        });
        let count = file.count.unwrap_or(if file.per_s > 0.0 {
            Between::default()
        } else {
            Between::one(1.0)
        });
        if file.per_s > 0.0 && file.lasts_s.most <= 0.0 {
            self.refuse("`per_s` needs `lasts_s`: how long it goes on".to_owned());
        }
        let sway = file.sway.map(|sway| super::Sway {
            blocks: self.within("sway.blocks", sway.blocks, 0.0..=4.0),
            every_s: self.within("sway.every_s", sway.every_s, 0.1..=60.0),
        });
        Emitter {
            look: self.look(file.look),
            colored_by: file.colored_by,
            colors: (file.color.iter())
                .map(|color| self.color("color", color))
                .collect(),
            color_over_life: self.over_life(
                "color_over_life",
                file.color_over_life,
                |checks, color| checks.color("color_over_life", &color),
            ),
            opacity_over_life: self.over_life(
                "opacity_over_life",
                file.opacity_over_life,
                |checks, share| checks.within("opacity_over_life", share, 0.0..=1.0),
            ),
            glow: self.within("glow", file.glow, 0.0..=1.0),
            drawn: file.drawn,
            facing: file.facing,
            delay_s: self.span("delay_s", file.delay_s, 0.0..=60.0),
            count: self.span("count", count, 0.0..=256.0),
            per_s: self.within("per_s", file.per_s, 0.0..=200.0),
            lasts_s: self.span("lasts_s", file.lasts_s, 0.0..=60.0),
            from: self.place(file.from),
            offset: self.vector("offset", file.offset, 16.0),
            toward,
            spread_degrees: self.within("spread_degrees", file.spread_degrees, 0.0..=180.0),
            speed: self.span("speed", file.speed, 0.0..=64.0),
            outward: self.span("outward", file.outward, -64.0..=64.0),
            keeps: self.within("keeps", file.keeps, 0.0..=1.0),
            gravity: self.within("gravity", file.gravity, -64.0..=64.0),
            drag: self.within("drag", file.drag, 0.0..=20.0),
            sway,
            life_s: self.span("life_s", file.life_s, 0.05..=60.0),
            size: self.span("size", file.size, 0.01..=4.0),
            size_over_life: self.over_life(
                "size_over_life",
                file.size_over_life,
                |checks, times| checks.within("size_over_life", times, 0.0..=16.0),
            ),
            turn_degrees: self.span("turn_degrees", file.turn_degrees, -360.0..=360.0),
            spin_degrees: self.span("spin_degrees", file.spin_degrees, -3600.0..=3600.0),
            at_blocks: file.at_blocks,
            at_fluids: file.at_fluids,
            at_contact: self.effects("at_contact", &file.at_contact),
            at_end: self.effects("at_end", &file.at_end),
        }
    }

    fn appears(&mut self, file: AppearsFile) -> Appears {
        // Not `<=`: no number is refused too.
        if !(file.per_s > 0.0 && file.per_s <= 200.0) {
            self.refuse(format!(
                "`per_s` is {}, expected above 0, to 200",
                file.per_s
            ));
        }
        if let Some((from, to)) = file.hours {
            for hour in [from, to] {
                self.within("hours", hour, 0.0..=24.0);
            }
        }
        let (least, most) = file.light;
        if least > most || most > 15 {
            self.refuse(format!(
                "`light` is ({least}, {most}), expected (least, most), 0 to 15"
            ));
        }
        let fluid: Vec<String> = file.in_fluid.into_iter().collect();
        Appears {
            per_s: file.per_s,
            within: self.within("within", file.within, 2.0..=48.0),
            biomes: self.names("biomes", file.biomes),
            weathers: self.names("weathers", file.weathers),
            hours: file.hours,
            sky: file.sky,
            light: file.light,
            over: self.names("over", file.over),
            under: self.names("under", file.under),
            in_fluid: self.names("in_fluid", fluid).pop(),
        }
    }
}
