//! What packs change of the looks of others' creatures (`assets/creature_changes/<name>.ron`): whose each file changes,
//! and which two may not both. [`super::based`] puts them together with the looks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use super::based::{Done, PARTS, Written};
use super::{CreatureLookChangeFile, CreatureLookFile, CreatureLookPack, parsed, problem};
use crate::ContentError;
use crate::changes::{Needs, Parts, Said, clashes, depends, pack_of, place};
use crate::checks::{Checks, named_files, whole_name};
use crate::creatures::{MAX_CREATURE_CHANGES, MAX_CREATURE_NAMES};

/// The changes of every pack, one that depends on another after it, whatever order the packs are loaded in.
#[derive(Default)]
pub(super) struct Changes<'a> {
    all: Vec<Change<'a>>,
    /// Those of the look of each creature that a file names, by their places in `all`, in order.
    of: BTreeMap<String, Vec<usize>>,
}

/// A file of changes, the files it names from the content folder.
pub(super) struct Change<'a> {
    pub file: String,
    pub pack: &'a str,
    pub says: CreatureLookFile,
}

impl<'a> Changes<'a> {
    /// What `packs` change of the looks `there` are, by the names of their creatures.
    pub(super) fn of_packs<S: AsRef<str>>(
        packs: &[CreatureLookPack<'a, S>],
        there: &BTreeSet<String>,
        needs: &Needs<'_>,
        errors: &mut Vec<ContentError>,
    ) -> Self {
        let mut read = Vec::new();
        for source in packs {
            let pack = source.manifest.id.as_str();
            let folder = format!("{}/assets/creature_changes", source.dir);
            for (_, file, text) in named_files(&folder, source.changes, errors) {
                match parsed::<CreatureLookChangeFile>(&file, text) {
                    Ok(says) => read.push((file, pack, says)),
                    Err(error) => errors.push(error),
                }
            }
        }
        let mut changes = Self::default();
        if read.len() > MAX_CREATURE_CHANGES {
            let message = format!("{} files, at most {MAX_CREATURE_CHANGES}", read.len());
            errors.push(problem("assets/creature_changes", message));
            return changes;
        }
        read.sort_by_cached_key(|(file, pack, _)| (place(pack, needs), file.clone()));
        let none = BTreeSet::new();
        for (file, pack, says) in read {
            let mut checks = Checks {
                at: file.clone(),
                pack,
                needs: needs.get(pack).unwrap_or(&none),
                errors: &mut *errors,
                problem,
            };
            let CreatureLookChangeFile {
                creatures,
                changes: mut says,
            } = says;
            checks.look_change(&mut says);
            for creature in checks.whose(&creatures, there) {
                let its = changes.of.entry(creature).or_default();
                its.push(changes.all.len());
            }
            changes.all.push(Change { file, pack, says });
        }
        changes.refuse_clashes(needs, errors);
        changes
    }

    /// Those of the look `one`, each with its place, in the order they are made. One that takes the place of the
    /// creature's own is changed as well, but by no pack that its own depends on: it was written knowing of them, and has
    /// the last word.
    pub(super) fn of(
        &self,
        one: &Written<'_>,
        needs: &Needs<'_>,
    ) -> impl Iterator<Item = (usize, &Change<'a>)> {
        let places = one.of.as_ref().and_then(|name| self.of.get(name));
        let instead = one.says.replaces.is_some();
        (places.into_iter().flatten())
            .filter_map(move |&at| Some((at, self.all.get(at)?)))
            .filter(move |(_, change)| !(instead && depends(one.pack, change.pack, needs)))
    }

    /// Refuses two files that say one thing of one look otherwise.
    fn refuse_clashes(&self, needs: &Needs<'_>, errors: &mut Vec<ContentError>) {
        let said: Vec<Said<'_>> = (self.all.iter())
            .map(|one| Said {
                file: &one.file,
                pack: one.pack,
                parts: parts(&one.says),
            })
            .collect();
        for (file, message) in clashes(&said, &self.of, needs) {
            errors.push(problem(&file, message));
        }
    }

    /// Refuses what a file takes away and that none of the looks it changes has.
    pub(super) fn refuse_not_there(&self, done: &Done, errors: &mut Vec<ContentError>) {
        let all = self.all.iter().enumerate();
        for (at, one) in all.filter(|(at, _)| done.made.contains(at)) {
            for part in &one.says.without {
                if !done.found.contains(&(at, part.clone())) {
                    let message =
                        format!("`changes.without`: no look it changes has `{part}` ({PARTS})");
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }
}

impl Checks<'_> {
    /// What a file of changes says by itself: something, that is a change's to say, and of its own packs.
    fn look_change(&mut self, says: &mut CreatureLookFile) {
        if *says == CreatureLookFile::default() {
            self.refuse("`changes`: it says nothing".to_owned());
        }
        for (field, said) in [
            ("based_on", says.based_on.take()),
            ("replaces", says.replaces.take()),
        ] {
            if said.is_some() {
                self.refuse(format!(
                    "`changes.{field}`: it is for the look's own file to say"
                ));
            }
        }
        self.whole_paths(says);
        let acts = says.acts.values().map(|act| (&act.sounds, &act.particles));
        let gives = (says.gives.values()).map(|gives| (&gives.sounds, &gives.particles));
        let given = || acts.clone().chain(gives.clone());
        let sounds = (given().flat_map(|(sounds, _)| sounds))
            .chain(says.calls.values().flatten())
            .map(|sound| &sound.sound);
        let effects = (given().flat_map(|(_, particles)| particles)).map(|one| &one.effect);
        // Without a pack, it is no name of a sound nor of an effect: that is told with the look it comes to.
        let names = sounds.chain(effects).filter(|name| name.contains(':'));
        let strangers: BTreeSet<String> = names
            .filter_map(|name| whole_name(name, self.pack, self.needs).err())
            .collect();
        for message in strangers {
            self.refuse(format!("`changes`: {message}"));
        }
    }

    /// The creatures that `names` are, whose looks `there` are.
    fn whose(&mut self, names: &[String], there: &BTreeSet<String>) -> BTreeSet<String> {
        self.count("creatures", names.len(), 1..=MAX_CREATURE_NAMES);
        let mut whose = BTreeSet::new();
        for name in names {
            if name.starts_with('#') {
                self.refuse(format!(
                    "`creatures`: `{name}`, but looks know of no groups: name each creature"
                ));
                continue;
            }
            let Some(whole) = self.name("creatures", name) else {
                continue;
            };
            if pack_of(&whole) == self.pack {
                self.refuse(format!(
                    "`creatures`: `{whole}` is of this pack itself, whose own file says it"
                ));
            } else if there.contains(&whole) {
                whose.insert(whole);
            } else {
                self.refuse(format!("`creatures`: no pack has a look for `{whole}`"));
            }
        }
        whose
    }
}

/// The parts of `says`. Each coat is a thing of its own, so that two files may add some.
fn parts(says: &CreatureLookFile) -> Parts {
    fn text(value: &impl Debug) -> String {
        format!("{value:?}")
    }
    let CreatureLookFile {
        based_on: _,
        without,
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
    } = says;
    let mut parts: Parts = without.iter().map(|part| (part.clone(), None)).collect();
    if model.is_some() {
        // The coats there were go with the model they were drawn for.
        parts.insert("coats".to_owned(), None);
    }
    let whole = [
        ("model", model.as_ref().map(text)),
        ("head", head.as_ref().map(text)),
        ("steps", steps.as_ref().map(text)),
        ("sizes", sizes.as_ref().map(text)),
        ("glides", glides.as_ref().map(text)),
        ("leans", leans.as_ref().map(text)),
        ("swarm", swarm.as_ref().map(text)),
    ];
    let whole = whole.into_iter().filter(|(_, says)| says.is_some());
    parts.extend(whole.map(|(field, says)| (field.to_owned(), says)));
    let named = (plays
        .iter()
        .map(|(slot, clip)| ("plays", slot.name(), text(clip))))
    .chain(
        acts.iter()
            .map(|(name, act)| ("acts", name.as_str(), text(act))),
    )
    .chain((gives.iter()).map(|(slot, gives)| ("gives", slot.name(), text(gives))))
    .chain((calls.iter()).map(|(name, sounds)| ("calls", name.as_str(), text(sounds))));
    parts.extend(named.map(|(field, name, says)| (format!("{field}.{name}"), Some(says))));
    let coats = coats.iter().map(text);
    parts.extend(coats.map(|coat| (format!("coats.{coat}"), Some(coat))));
    parts
}
