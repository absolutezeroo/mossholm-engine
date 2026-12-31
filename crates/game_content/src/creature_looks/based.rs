//! The look of a creature that says only what differs from another's (`based_on`), and what other packs change of it
//! ([`super::changes`]): all of them put together, before anything but its paths is checked.

use std::collections::{BTreeMap, BTreeSet};

use super::CreatureLookFile;
use super::changes::Changes;
use crate::animations::BodySlot;
use crate::changes::{Needs, holds};
use crate::checks::Checks;
use crate::creatures::MAX_BASED_ON;
use crate::is_pack_path;

/// What a `without` may name, as messages say it.
pub(super) const PARTS: &str = "a field, or `plays.name`, `acts.name`, `gives.name`, `calls.name`";

/// A look as its file says it, the files it names from the content folder.
pub(super) struct Written<'a> {
    pub file: String,
    pub pack: &'a str,
    pub says: CreatureLookFile,
    /// The creature it is the look of, by its whole name; none when it cannot be the one it `replaces`.
    pub of: Option<String>,
}

/// The looks of a pack, by the names of their files.
#[derive(Default)]
pub(super) struct PackLooks<'a> {
    pub written: BTreeMap<&'a str, Written<'a>>,
    /// Of every file, one that cannot be read too: what is based on it is not at fault.
    pub stems: BTreeSet<&'a str>,
}

/// What came of the changes: the files that some look was made with, and what each took away that was there.
#[derive(Default)]
pub(super) struct Done {
    pub made: BTreeSet<usize>,
    pub found: BTreeSet<(usize, String)>,
}

impl Checks<'_> {
    /// Has every file that `says` names from the content folder, each refused that is none of this pack's.
    pub(super) fn whole_paths(&mut self, says: &mut CreatureLookFile) {
        let pack = self.pack;
        let model = (says.model.iter_mut()).map(|path| ("model".to_owned(), path, "glb"));
        let plays = says.plays.iter_mut().filter_map(|(slot, played)| {
            let path = played.model.as_mut()?;
            Some((format!("plays.{}.model", slot.name()), path, "glb"))
        });
        let acts = says.acts.iter_mut().filter_map(|(name, act)| {
            let path = act.model.as_mut()?;
            Some((format!("acts.{name}.model"), path, "glb"))
        });
        let coats = (says.coats.iter_mut().enumerate()).filter_map(|(at, coat)| {
            let path = coat.skin.as_mut()?;
            Some((format!("coats[{at}].skin"), path, "png"))
        });
        for (at, path, extension) in model.chain(plays).chain(acts).chain(coats) {
            if !is_pack_path(path, extension) {
                self.refuse(format!(
                    "`{at}` is `{path}`, expected a `.{extension}` file from the pack's folder"
                ));
            }
            *path = format!("{pack}/{path}");
        }
    }

    /// The look `stem` of `looks`, those of this pack, then the one it is based on, and so on to one that is based on none.
    /// `None` when that chain is not sound, and why is among the errors, unless the file it is based on is what is wrong.
    pub(super) fn look_chain<'w, 'a>(
        &mut self,
        stem: &str,
        looks: &'w PackLooks<'a>,
    ) -> Option<Vec<&'w Written<'a>>> {
        let mut last = looks.written.get(stem)?;
        let mut chain = vec![last];
        let mut names = BTreeSet::from([stem.to_owned()]);
        while let Some(base) = last.says.based_on.as_deref() {
            let own = chain.len() == 1;
            if !names.insert(base.to_owned()) {
                self.refuse(format!("`based_on`: it comes round to `{base}` again"));
                return None;
            }
            if chain.len() > MAX_BASED_ON {
                self.refuse(format!(
                    "`based_on`: more than {MAX_BASED_ON} files one on the other"
                ));
                return None;
            }
            let Some(next) = looks.written.get(base) else {
                if own && !looks.stems.contains(base) {
                    self.refuse(format!("`based_on`: this pack has no look `{base}`"));
                }
                return None;
            };
            chain.push(next);
            last = next;
        }
        Some(chain)
    }

    /// What the first of `chain` comes to, each saying what differs from the next with its `changes`.
    pub(super) fn look_whole(
        &mut self,
        chain: &[&Written<'_>],
        (changes, needs): (&Changes<'_>, &Needs<'_>),
        done: &mut Done,
    ) -> CreatureLookFile {
        let mut all = CreatureLookFile::default();
        // What the changes took away: a file that leaves it out as well is not at fault.
        let mut gone: Vec<String> = Vec::new();
        for (at, one) in chain.iter().enumerate().rev() {
            for part in &one.says.without {
                let there = leave_out(&mut all, part) || gone.iter().any(|gone| holds(gone, part));
                // What another file leaves out is told with that file.
                if there || at != 0 {
                    continue;
                }
                self.refuse(if one.says.based_on.is_some() {
                    format!("`without`: what it is based on has no `{part}` ({PARTS})")
                } else {
                    format!("`without`: `{part}`, but it is `based_on` nothing")
                });
            }
            lay_over(&mut all, one.says.clone(), Coats::Whole);
            for (place, change) in changes.of(one, needs) {
                done.made.insert(place);
                for part in &change.says.without {
                    // What another change took away first is no mistake of this one.
                    if leave_out(&mut all, part) || gone.iter().any(|gone| holds(gone, part)) {
                        done.found.insert((place, part.clone()));
                        gone.push(part.clone());
                    }
                }
                let mut says = change.says.clone();
                // A picture is laid out for one model: this pack drew it for none it does not know.
                let model = says.model.as_ref().or(all.model.as_ref());
                let known = needs.get(change.pack);
                let unknown = |model: &String| {
                    let pack = model.split('/').next().unwrap_or_default();
                    !known.is_some_and(|known| known.contains(pack))
                };
                if model.is_some_and(unknown) {
                    says.coats.retain(|coat| coat.skin.is_none());
                }
                lay_over(&mut all, says, Coats::Added);
            }
        }
        all
    }
}

/// What becomes of the coats laid over others.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Coats {
    /// They take the place of the others.
    Whole,
    /// They come after the others, but for those that are there.
    Added,
}

/// `over` says what differs from `all`.
fn lay_over(all: &mut CreatureLookFile, over: CreatureLookFile, lists: Coats) {
    let CreatureLookFile {
        based_on: _,
        without: _,
        // It is the look of its own creature, whichever this one is of.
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
    } = over;
    fn one<T>(all: &mut Option<T>, over: Option<T>) {
        if over.is_some() {
            *all = over;
        }
    }
    if model.is_some() || (lists == Coats::Whole && !coats.is_empty()) {
        all.coats.clear();
    }
    one(&mut all.model, model);
    for coat in coats {
        // A file that says one twice means it.
        if lists == Coats::Whole || !all.coats.contains(&coat) {
            all.coats.push(coat);
        }
    }
    all.plays.extend(plays);
    all.acts.extend(acts);
    all.gives.extend(gives);
    all.calls.extend(calls);
    one(&mut all.head, head);
    one(&mut all.steps, steps);
    one(&mut all.sizes, sizes);
    one(&mut all.glides, glides);
    one(&mut all.leans, leans);
    one(&mut all.swarm, swarm);
}

/// Takes `part` out of `all`; whether it was there.
fn leave_out(all: &mut CreatureLookFile, part: &str) -> bool {
    fn map<K, V>(all: &mut BTreeMap<K, V>) -> bool {
        !std::mem::take(all).is_empty()
    }
    fn slot<T>(all: &mut BTreeMap<BodySlot, T>, name: &str) -> bool {
        let before = all.len();
        all.retain(|slot, _| slot.name() != name);
        all.len() < before
    }
    match part.split_once('.') {
        Some(("plays", name)) => slot(&mut all.plays, name),
        Some(("acts", name)) => all.acts.remove(name).is_some(),
        Some(("gives", name)) => slot(&mut all.gives, name),
        Some(("calls", name)) => all.calls.remove(name).is_some(),
        Some(_) => false,
        None => match part {
            "plays" => map(&mut all.plays),
            "acts" => map(&mut all.acts),
            "gives" => map(&mut all.gives),
            "calls" => map(&mut all.calls),
            "coats" => !std::mem::take(&mut all.coats).is_empty(),
            "head" => all.head.take().is_some(),
            "steps" => all.steps.take().is_some(),
            "sizes" => all.sizes.take().is_some(),
            "glides" => all.glides.take().is_some(),
            "leans" => all.leans.take().is_some(),
            "swarm" => all.swarm.take().is_some(),
            // Not `model`: there is no look without one.
            _ => false,
        },
    }
}
