//! What packs change of the looks of others' creatures (`assets/creature_changes/<name>.ron`): whose each file changes,
//! and which two may not both. [`super::based`] puts them together with the looks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use super::based::{Done, PARTS, Written};
use super::load::{ModelUse, Usable};
use super::{CreatureLookChangeFile, CreatureLookFile, CreatureLookPack, parsed, problem};
use crate::ContentError;
use crate::changes::{Clash, FileParts, Needs, Parts, clashes, depends, pack_of, place};
use crate::checks::{Checks, named_files, whole_name};
use crate::creatures::{MAX_CREATURE_CHANGES, MAX_CREATURE_NAMES};

/// What is wrong with files of changes: they alone need be left out for the rest to hold.
pub(super) struct Fault {
    /// Their places among the changes; none when nothing of them is there.
    pub files: Vec<usize>,
    pub errors: Vec<ContentError>,
}

/// The changes of every pack, one that depends on another after it, whatever order the packs are loaded in.
#[derive(Default)]
pub(super) struct Changes<'a> {
    all: Vec<Change<'a>>,
    /// Those of the look of each creature that a file names, by their places in `all`, in order.
    of: BTreeMap<String, Vec<usize>>,
    /// Those that are made of no look, as if their files were not there.
    left_out: BTreeSet<usize>,
}

/// A file of changes, the files it names from the content folder.
pub(super) struct Change<'a> {
    pub file: String,
    pub pack: &'a str,
    pub says: CreatureLookFile,
}

impl<'a> Changes<'a> {
    /// What `packs` change of the looks `there` are, by the names of their creatures. What is of a model that is
    /// not `usable` is left out, so that what it would take the place of stays.
    pub(super) fn of_packs<S: AsRef<str>>(
        packs: &[CreatureLookPack<'a, S>],
        there: &BTreeSet<String>,
        needs: &Needs<'_>,
        usable: Usable<'_>,
        faults: &mut Vec<Fault>,
    ) -> Self {
        let mut unread = Vec::new();
        let mut read = Vec::new();
        for source in packs {
            let pack = source.manifest.id.as_str();
            let folder = format!("{}/assets/creature_changes", source.dir);
            for (_, file, text) in named_files(&folder, source.changes, &mut unread) {
                match parsed::<CreatureLookChangeFile>(&file, text) {
                    Ok(says) => read.push((file, pack, says)),
                    Err(error) => unread.push(error),
                }
            }
        }
        if read.len() > MAX_CREATURE_CHANGES {
            let message = format!("{} files, at most {MAX_CREATURE_CHANGES}", read.len());
            unread.push(problem("assets/creature_changes", message));
            read.clear();
        }
        read.sort_by_cached_key(|(file, pack, _)| (place(pack, needs), file.clone()));
        let mut changes = Self::default();
        let mut alone = BTreeSet::new();
        let none = BTreeSet::new();
        for (file, pack, says) in read {
            let at = changes.all.len();
            let mut wrong = Vec::new();
            let mut checks = Checks {
                at: file.clone(),
                pack,
                needs: needs.get(pack).unwrap_or(&none),
                errors: &mut wrong,
                problem,
            };
            let CreatureLookChangeFile {
                creatures,
                changes: mut says,
            } = says;
            checks.look_change(&mut says, there);
            for creature in checks.whose(&creatures, there) {
                changes.of.entry(creature).or_default().push(at);
            }
            if !wrong.is_empty() {
                alone.insert(at);
                faults.push(Fault {
                    files: vec![at],
                    errors: wrong,
                });
            }
            unread.extend(leave_out_unusable(&mut says, &file, usable));
            let model = says.model.as_deref();
            if let Some(Err(why)) = model.map(|model| usable(model, ModelUse::Drawn)) {
                unread.push(problem(&file, format!("`model` is left out: {why}")));
                says.model = None;
                // They were painted for it.
                says.coats.retain(|coat| coat.skin.is_none());
            }
            changes.all.push(Change { file, pack, says });
        }
        if !unread.is_empty() {
            faults.push(Fault {
                files: Vec::new(),
                errors: unread,
            });
        }
        // One that is wrong by itself takes no other with it: what they disagree on is told once it is mended.
        for Clash { files, at, message } in changes.clashes(needs) {
            if files.iter().all(|file| !alone.contains(file)) {
                faults.push(Fault {
                    files: files.into(),
                    errors: vec![problem(&at, message)],
                });
            }
        }
        changes
    }

    /// Makes the files at these places of no look; whether one of them was not left out yet.
    pub(super) fn leave_out(&mut self, files: &[usize]) -> bool {
        let before = self.left_out.len();
        self.left_out.extend(files);
        self.left_out.len() > before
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
            .filter(move |at| !self.left_out.contains(*at))
            .filter_map(move |&at| Some((at, self.all.get(at)?)))
            .filter(move |(_, change)| !(instead && depends(one.pack, change.pack, needs)))
    }

    /// Each two files that say one thing of one look otherwise.
    fn clashes(&self, needs: &Needs<'_>) -> Vec<Clash> {
        let said: Vec<FileParts<'_>> = (self.all.iter())
            .map(|one| FileParts {
                file: &one.file,
                pack: one.pack,
                parts: parts(&one.says),
            })
            .collect();
        clashes(&said, &self.of, needs)
    }

    /// The files that take away what none of the looks they change has.
    pub(super) fn not_there(&self, done: &Done) -> Vec<Fault> {
        let made = done
            .made
            .iter()
            .filter_map(|&at| Some((at, self.all.get(at)?)));
        let faults = made.map(|(at, one)| {
            let missing = (one.says.without.iter())
                .filter(|part| !done.found.contains(&(at, String::clone(part))));
            let errors = missing.map(|part| {
                let message =
                    format!("`changes.without`: no look it changes has `{part}` ({PARTS})");
                problem(&one.file, message)
            });
            Fault {
                files: vec![at],
                errors: errors.collect(),
            }
        });
        faults.filter(|fault| !fault.errors.is_empty()).collect()
    }
}

/// Takes out of `says`, which is in `file`, each entry whose clip is of a model that is not `usable`, and says why.
pub(super) fn leave_out_unusable(
    says: &mut CreatureLookFile,
    file: &str,
    usable: Usable<'_>,
) -> Vec<ContentError> {
    let mut wrong = Vec::new();
    let mut keeps = |at: String, model: Option<&str>| {
        let Some(Err(why)) = model.map(|model| usable(model, ModelUse::Clips)) else {
            return true;
        };
        wrong.push(problem(file, format!("`{at}` is left out: {why}")));
        false
    };
    says.plays
        .retain(|slot, played| keeps(format!("plays.{}", slot.name()), played.model.as_deref()));
    says.acts
        .retain(|name, act| keeps(format!("acts.{name}"), act.model.as_deref()));
    says.fidgets
        .retain(|name, fidget| keeps(format!("fidgets.{name}"), fidget.model.as_deref()));
    wrong
}

impl Checks<'_> {
    /// What a file of changes says by itself: something, that is a change's to say, and of its own packs.
    fn look_change(&mut self, says: &mut CreatureLookFile, there: &BTreeSet<String>) {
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
        self.whole_shown(says, there);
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
        fidgets,
        head,
        gives,
        calls,
        steps,
        coats,
        sizes,
        glides,
        leans,
        swarm,
        shown,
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
    .chain((fidgets.iter()).map(|(name, fidget)| ("fidgets", name.as_str(), text(fidget))))
    .chain((gives.iter()).map(|(slot, gives)| ("gives", slot.name(), text(gives))))
    .chain((calls.iter()).map(|(name, sounds)| ("calls", name.as_str(), text(sounds))))
    .chain((shown.iter()).map(|(name, look)| ("shown", name.as_str(), text(look))));
    parts.extend(named.map(|(field, name, says)| (format!("{field}.{name}"), Some(says))));
    let coats = coats.iter().map(text);
    parts.extend(coats.map(|coat| (format!("coats.{coat}"), Some(coat))));
    parts
}
