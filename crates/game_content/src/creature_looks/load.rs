//! Reads the looks of the creatures of a set of packs and what packs change of those of others, and puts them together. A
//! file of changes that is at fault may cost itself alone, where nobody could mend it: two packs may each be right, and not
//! go together.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::based::{Done, PackLooks, Written, put_together};
use super::changes::{Change, Changes, Fault, leave_out_unusable};
use super::{
    CreatureLook, CreatureLookFile, CreatureLookPack, CreatureLooks, MAX_CREATURE_LOOKS, parsed,
    problem,
};
use crate::changes::Needs;
use crate::checks::{Checks, named_files};
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, LoadError};

/// What a look does with a model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelUse {
    /// It is drawn.
    Drawn,
    /// It only gives clips.
    Clips,
}

/// Whether the model at a path from the content folder may be used so, or why not.
pub(super) type Usable<'u> = &'u dyn Fn(&str, ModelUse) -> Result<(), String>;

static NONE: BTreeSet<String> = BTreeSet::new();

/// The looks of the creatures of `packs`, with what packs change of those of others, every error collected. That a model
/// is there and has the clips named is seen as it loads.
pub fn load_creature_looks<S: AsRef<str>>(
    packs: &[CreatureLookPack<'_, S>],
) -> Result<CreatureLooks, LoadError> {
    let (mut errors, mut faults) = (Vec::new(), Vec::new());
    let read = Read::of_packs(packs, &|_, _| Ok(()), &mut errors, &mut faults);
    let looks = read.together(&mut errors, &mut faults);
    errors.extend(faults.into_iter().flat_map(|fault| fault.errors));
    if errors.is_empty() {
        Ok(shared(looks))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// As [`load_creature_looks`], without the files of changes that are at fault, and what is wrong with each: both of two
/// that may not both hold, and nothing else. What a change draws, and any clip, of a model that `usable` refuses, by its path
/// from the content folder, is left out too, and what it would take the place of stays. An error is one of a look's own file.
pub fn load_creature_looks_that_hold<S: AsRef<str>>(
    packs: &[CreatureLookPack<'_, S>],
    usable: impl Fn(&str, ModelUse) -> Result<(), String>,
) -> Result<(CreatureLooks, Vec<ContentError>), LoadError> {
    let (mut errors, mut faults) = (Vec::new(), Vec::new());
    let mut read = Read::of_packs(packs, &usable, &mut errors, &mut faults);
    let mut told = Vec::new();
    // Each turn but the last leaves out one more file at least: what another file was made of may go with it.
    loop {
        for Fault { files, errors } in faults.drain(..) {
            // One of a file that is out already says nothing new.
            if read.changes.leave_out(&files) || files.is_empty() {
                told.extend(errors);
            }
        }
        let looks = read.together(&mut errors, &mut faults);
        if !errors.is_empty() {
            return Err(LoadError::Invalid(errors));
        }
        if faults.is_empty() {
            return Ok((shared(looks), told));
        }
    }
}

fn shared(looks: BTreeMap<String, CreatureLook>) -> CreatureLooks {
    (looks.into_iter())
        .map(|(name, look)| (name, Arc::new(look)))
        .collect()
}

/// The files of a set of packs as they were read.
struct Read<'a> {
    packs: Vec<PackLooks<'a>>,
    changes: Changes<'a>,
    needs: Needs<'a>,
}

impl<'a> Read<'a> {
    /// What is wrong with the looks' own files goes in `errors`, and with those of changes in `faults`.
    fn of_packs<S: AsRef<str>>(
        packs: &[CreatureLookPack<'a, S>],
        usable: Usable<'_>,
        errors: &mut Vec<ContentError>,
        faults: &mut Vec<Fault>,
    ) -> Self {
        let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
        let needs: Needs<'a> = (packs.iter())
            .map(|pack| pack.manifest.id.as_str())
            .map(|id| (id, pack_set(&manifests, [id])))
            .collect();
        // Every one with a file, one that is not read too: what changes it is not at fault.
        let mut there = BTreeSet::new();
        let mut unusable = Vec::new();
        let mut read = Vec::with_capacity(packs.len());
        for pack in packs {
            let id = pack.manifest.id.as_str();
            let mut looks = PackLooks::default();
            let folder = format!("{}/assets/creatures", pack.dir);
            for (stem, file, text) in named_files(&folder, pack.files, errors) {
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
                    needs: needs.get(id).unwrap_or(&NONE),
                    errors: &mut *errors,
                    problem,
                };
                checks.whole_paths(&mut says);
                let of = match &says.replaces {
                    Some(other) => checks.replaces(other),
                    None => Some(format!("{id}:{stem}")),
                };
                there.extend(of.clone());
                unusable.extend(leave_out_unusable(&mut says, &file, usable));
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
        // Once each is known: a file may name any other.
        for one in read.iter_mut().flat_map(|looks| looks.written.values_mut()) {
            let mut checks = Checks {
                at: one.file.clone(),
                pack: one.pack,
                needs: needs.get(one.pack).unwrap_or(&NONE),
                errors: &mut *errors,
                problem,
            };
            checks.whole_shown(&mut one.says, &there);
        }
        if !unusable.is_empty() {
            faults.push(Fault {
                files: Vec::new(),
                errors: unusable,
            });
        }
        Self {
            packs: read,
            changes: Changes::of_packs(packs, &there, &needs, usable, faults),
            needs,
        }
    }

    /// Every look, with the changes that are not left out.
    fn together(
        &self,
        errors: &mut Vec<ContentError>,
        faults: &mut Vec<Fault>,
    ) -> BTreeMap<String, CreatureLook> {
        let mut done = Done::default();
        let mut looks = BTreeMap::new();
        // Those that take the place of one of another pack, each with its file.
        let mut instead: BTreeMap<&str, (&str, CreatureLook)> = BTreeMap::new();
        for pack in &self.packs {
            for (&stem, one) in &pack.written {
                let look = self.look((stem, pack), &mut done, errors, faults);
                // Refused, and said.
                let Some((name, look)) = one.of.as_ref().zip(look) else {
                    continue;
                };
                if one.says.replaces.is_none() {
                    looks.insert(name.clone(), look);
                } else if let Some((before, _)) =
                    instead.insert(name.as_str(), (one.file.as_str(), look))
                {
                    let at = format!("{}: replaces `{name}`", one.file);
                    let message = format!("{before} replaces it too: only one may");
                    errors.push(problem(&at, message));
                }
            }
        }
        faults.extend(self.changes.not_there(&done));
        looks.extend((instead.into_iter()).map(|(name, (_, look))| (name.to_owned(), look)));
        if looks.len() > MAX_CREATURE_LOOKS {
            let message = format!("{} looks, at most {MAX_CREATURE_LOOKS}", looks.len());
            errors.push(problem("assets/creatures", message));
        }
        looks
    }

    /// What the look `stem` of `pack` comes to.
    fn look(
        &self,
        (stem, pack): (&str, &PackLooks<'a>),
        done: &mut Done,
        errors: &mut Vec<ContentError>,
        faults: &mut Vec<Fault>,
    ) -> Option<CreatureLook> {
        let one = pack.written.get(stem)?;
        let made_of = (&self.changes, &self.needs);
        // As its own pack has it first: what is wrong of it then is no change's fault.
        let mut own = Vec::new();
        let mut checks = self.checks(one.file.clone(), one.pack, &mut own);
        let plain = checks.look_chain(stem, pack).and_then(|chain| {
            let plain = put_together(&chain, made_of, &[], &mut Done::default());
            checks.not_there(one, &plain.missing);
            Some((checks.creature_look(plain.says)?, chain))
        });
        if !own.is_empty() {
            errors.append(&mut own);
            return None;
        }
        let (plain, chain) = plain?;
        let changes: Vec<(usize, &Change<'_>)> = (chain.iter())
            .flat_map(|one| self.changes.of(one, &self.needs))
            .collect();
        if changes.is_empty() {
            return Some(plain);
        }
        // The look with those of `files`, and what is wrong of it: which may be of any of them.
        let judged = |files: &[usize], done: &mut Done| {
            let by = changes.iter().filter(|(at, _)| files.contains(at));
            let by: Vec<&str> = by.map(|(_, change)| change.file.as_str()).collect();
            let at = format!("{}, changed by {}", one.file, by.join(", "));
            let mut wrong = Vec::new();
            let says = put_together(&chain, made_of, files, done).says;
            let look = (self.checks(at, one.pack, &mut wrong)).creature_look(says);
            (look, wrong)
        };
        let files: Vec<usize> = changes.iter().map(|(at, _)| *at).collect();
        let (look, wrong) = judged(&files, done);
        if wrong.is_empty() {
            return look;
        }
        let before = faults.len();
        for file in &files {
            let files = vec![*file];
            let (_, errors) = judged(&files, &mut Done::default());
            if !errors.is_empty() {
                faults.push(Fault { files, errors });
            }
        }
        if faults.len() == before {
            // Each is right alone, and none is more at fault than another.
            faults.push(Fault {
                files,
                errors: wrong,
            });
        }
        None
    }

    fn checks<'c>(
        &'c self,
        at: String,
        pack: &'c str,
        errors: &'c mut Vec<ContentError>,
    ) -> Checks<'c> {
        Checks {
            at,
            pack,
            needs: self.needs.get(pack).unwrap_or(&NONE),
            errors,
            problem,
        }
    }
}
