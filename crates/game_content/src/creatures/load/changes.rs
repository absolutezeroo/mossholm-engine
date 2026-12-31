//! What packs change of the creatures of others (`creature_changes/<name>.ron`): whom each file changes, and which two
//! may not both. [`super::based`] puts them together with the creatures.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use super::based::{all_whole, every_name, said_twice, whole_names, whole_part};
use super::{Known, Written, named_files, parsed, problem};
use crate::ContentError;
use crate::checks::{Checks, whole_name};
use crate::creatures::{
    CreatureChangeFile, CreatureFile, CreatureSource, MAX_CREATURE_CHANGES, MAX_CREATURE_NAMES,
};

type Needs<'a> = BTreeMap<&'a str, BTreeSet<String>>;

/// The changes of every pack, one that depends on another after it, whatever order the packs are loaded in.
#[derive(Default)]
pub(super) struct Changes<'a> {
    /// What each file says, with its names whole.
    all: Vec<Written<'a>>,
    /// Those of each creature that a file names, by their places in `all`, in order.
    of: BTreeMap<String, Vec<usize>>,
}

/// A file of changes as it was read.
struct ReadChange<'a> {
    file: String,
    pack: &'a str,
    says: CreatureChangeFile,
}

/// The creatures there are to change: every one with a file, and those of each group as their own files say it.
struct There<'a> {
    kinds: &'a BTreeSet<String>,
    groups: BTreeMap<String, BTreeSet<String>>,
}

/// What the packs change of the creatures `written`.
pub(super) fn all_changes<'a, S: AsRef<str>>(
    packs: &[CreatureSource<'a, S>],
    written: &BTreeMap<String, Written<'a>>,
    known: &Known<'_>,
    needs: &Needs<'_>,
    errors: &mut Vec<ContentError>,
) -> Changes<'a> {
    let mut read = Vec::new();
    for source in packs {
        let pack = source.manifest.id.as_str();
        let folder = format!("{}/creature_changes", source.dir);
        for (_, file, text) in named_files(&folder, source.changes, errors) {
            match parsed(&file, text) {
                Ok(says) => read.push(ReadChange { file, pack, says }),
                Err(error) => errors.push(error),
            }
        }
    }
    let mut names = read.iter().flat_map(|change| &change.says.creatures);
    let groups = if names.any(|name| name.starts_with('#')) {
        groups(written, known, needs)
    } else {
        BTreeMap::new()
    };
    let there = There {
        kinds: &known.kinds,
        groups,
    };
    Changes::of_packs(read, &there, needs, errors)
}

/// Who is in each group before anything is changed, so that no change decides whom another is for.
fn groups(
    written: &BTreeMap<String, Written<'_>>,
    known: &Known<'_>,
    needs: &Needs<'_>,
) -> BTreeMap<String, BTreeSet<String>> {
    let declared = known.tags.keys().cloned();
    let mut groups: BTreeMap<String, BTreeSet<String>> =
        declared.map(|group| (group, BTreeSet::new())).collect();
    // What is wrong of them is told once they are changed.
    let mut told = Vec::new();
    let plain = (written, &known.kinds);
    let whole = all_whole(plain, needs, &Changes::default(), &mut told);
    for (name, one) in &whole {
        let needs = one.needs(needs);
        let joined = one.says.tags.iter();
        for group in joined.filter_map(|tag| whole_name(tag, one.pack, &needs).ok()) {
            if let Some(members) = groups.get_mut(&group) {
                members.insert(name.clone());
            }
        }
    }
    groups
}

impl<'a> Changes<'a> {
    /// `read`, each held against the creatures `there` are and against the others.
    fn of_packs(
        mut read: Vec<ReadChange<'a>>,
        there: &There<'_>,
        needs: &Needs<'_>,
        errors: &mut Vec<ContentError>,
    ) -> Self {
        if read.len() > MAX_CREATURE_CHANGES {
            let message = format!("{} files, at most {MAX_CREATURE_CHANGES}", read.len());
            errors.push(problem("creature_changes", message));
            return Self::default();
        }
        let none = BTreeSet::new();
        let needs_of = |pack: &str| needs.get(pack).unwrap_or(&none);
        // A pack needs all that those it depends on need, and them: it needs more than each.
        read.sort_by(|a, b| {
            let place = |one: &ReadChange<'_>| (needs_of(one.pack).len(), one.pack.to_owned());
            (place(a), &a.file).cmp(&(place(b), &b.file))
        });
        let mut changes = Self::default();
        for ReadChange { file, pack, says } in read {
            let mut checks = Checks {
                at: file.clone(),
                pack,
                needs: needs_of(pack),
                errors: &mut *errors,
                problem,
            };
            let CreatureChangeFile {
                creatures,
                changes: mut says,
            } = says;
            if says == CreatureFile::default() {
                checks.refuse("`changes`: it says nothing".to_owned());
            }
            if says.based_on.take().is_some() {
                checks.refuse(
                    "`changes.based_on`: what a creature is based on is its own file's to say"
                        .to_owned(),
                );
            }
            for part in std::mem::take(&mut says.without) {
                says.without.push(whole_part(&part, pack));
            }
            let mut one = Written {
                file,
                pack,
                says,
                changed_by: BTreeSet::new(),
            };
            said_twice(&mut checks, &one);
            whole_names(&mut one.says, pack);
            // Held against what this pack needs here: the creature may also name what other packs that change it need.
            let mut strangers = BTreeSet::new();
            every_name(&mut one.says, &mut |name| {
                let plain = name.strip_prefix('#').unwrap_or(name.as_str());
                if let Err(message) = whole_name(plain, pack, needs_of(pack)) {
                    strangers.insert(message);
                }
            });
            for message in strangers {
                checks.refuse(format!("`changes`: {message}"));
            }
            for creature in checks.whom(&creatures, there) {
                let its = changes.of.entry(creature).or_default();
                its.push(changes.all.len());
            }
            changes.all.push(one);
        }
        changes.refuse_clashes(needs, errors);
        changes
    }

    /// Those of the creature `name`, each with its place, in the order they are made.
    pub(super) fn of(&self, name: &str) -> impl Iterator<Item = (usize, &Written<'a>)> {
        let places = self.of.get(name).into_iter().flatten();
        places.filter_map(move |&at| Some((at, self.all.get(at)?)))
    }

    /// Two files that say one thing of one creature otherwise, neither of a pack that depends on the other's: which holds
    /// would be a matter of order, and nobody would be told.
    fn refuse_clashes(&self, needs: &Needs<'_>, errors: &mut Vec<ContentError>) {
        let parts: Vec<Parts> = self.all.iter().map(|one| parts(&one.says)).collect();
        // What two files say otherwise does not hang on the creature: once for each two is enough.
        let mut held = BTreeSet::new();
        for (creature, places) in &self.of {
            for (nth, &later) in places.iter().enumerate() {
                for &first in places.iter().take(nth) {
                    if !held.insert((first, later)) {
                        continue;
                    }
                    let (Some(one), Some(other)) = (self.all.get(later), self.all.get(first))
                    else {
                        continue;
                    };
                    let depends = one.pack != other.pack
                        && (needs.get(one.pack)).is_some_and(|needs| needs.contains(other.pack));
                    let (Some(its), Some(others)) = (parts.get(later), parts.get(first)) else {
                        continue;
                    };
                    let Some(part) = clash(its, others).filter(|_| !depends) else {
                        continue;
                    };
                    let message = format!(
                        "`{part}` of `{creature}` is changed by {} too, otherwise: one must leave it, or its pack depend on the other's",
                        other.file
                    );
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }

    /// Refuses what a file takes away and that none of the creatures it changes has, `found` being what was there and
    /// `made` the files that were made of a creature at all.
    pub(super) fn refuse_not_there(
        &self,
        made: &BTreeSet<usize>,
        found: &BTreeSet<(usize, String)>,
        errors: &mut Vec<ContentError>,
    ) {
        let all = self.all.iter().enumerate();
        for (at, one) in all.filter(|(at, _)| made.contains(at)) {
            for part in &one.says.without {
                if !found.contains(&(at, part.clone())) {
                    let message = format!(
                        "`changes.without`: no creature it changes has `{part}` (a field, or `does.name`, `takes.name`, `gauges.pack:name`, `calls.name`, `strikes.name`)"
                    );
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }
}

impl Checks<'_> {
    /// The creatures that `names` are, those of a group for `#group`.
    fn whom(&mut self, names: &[String], there: &There<'_>) -> BTreeSet<String> {
        self.count("creatures", names.len(), 1..=MAX_CREATURE_NAMES);
        let mut whom = BTreeSet::new();
        for name in names {
            let Some(group) = name.strip_prefix('#') else {
                let Some(whole) = self.name("creatures", name) else {
                    continue;
                };
                if pack_of(&whole) == self.pack {
                    self.refuse(format!(
                        "`creatures`: `{whole}` is of this pack itself, whose own file says it"
                    ));
                } else if there.kinds.contains(&whole) {
                    whom.insert(whole);
                } else {
                    self.refuse(format!("`creatures`: no pack has the creature `{whole}`"));
                }
                continue;
            };
            let Some(whole) = self.name("creatures", group) else {
                continue;
            };
            let Some(members) = there.groups.get(&whole) else {
                self.refuse(format!(
                    "`creatures`: no pack has the group `{whole}` (a `tags/creatures/` file)"
                ));
                continue;
            };
            // Those that whoever wrote this knew of: a creature that a third pack puts in the group may lack what the
            // change speaks of, and neither pack would be at fault.
            let known = (members.iter())
                .filter(|name| pack_of(name) != self.pack && self.needs.contains(pack_of(name)));
            let known: Vec<String> = known.cloned().collect();
            if known.is_empty() {
                self.refuse(format!(
                    "`creatures`: the group `{whole}` has no creature of a pack that this one depends on"
                ));
            }
            whom.extend(known);
        }
        whom
    }
}

fn pack_of(name: &str) -> &str {
    name.split(':').next().unwrap_or_default()
}

/// What two files both say, and not alike: a part that each says otherwise, or that one takes away whole while the other
/// says something in it that the first does not say as well.
fn clash<'p>(one: &'p Parts, other: &'p Parts) -> Option<&'p str> {
    let within = |part: &str, whole: &str| {
        (part.strip_prefix(whole)).is_some_and(|rest| rest.starts_with('.'))
    };
    one.iter().find_map(|(part, says)| {
        let clashes = |(others, said): (&String, &Option<String>)| {
            if part == others {
                says != said
            } else {
                let both = one.contains_key(others) && other.contains_key(part);
                // Both only take away: what is left is the same, whichever comes first.
                let says = says.is_some() || said.is_some();
                says && !both && (within(part, others) || within(others, part))
            }
        };
        other.iter().any(clashes).then_some(part.as_str())
    })
}

/// Each thing that a change says, and how, as text: enough to tell whether two say the same. `None` is taken away.
type Parts = BTreeMap<String, Option<String>>;

/// The parts of `says`. What is added to a list without names is a thing of its own, so that two files may add to one list.
fn parts(says: &CreatureFile) -> Parts {
    fn text(value: &impl Debug) -> String {
        format!("{value:?}")
    }
    let CreatureFile {
        based_on: _,
        without,
        body,
        tags,
        gauges,
        senses,
        feels,
        group,
        calls,
        voice,
        heeds,
        does,
        takes,
        ways,
        gives,
        resists_push,
        strikes,
        struck,
        home,
        grows,
    } = says;
    let mut parts: Parts = without.iter().map(|part| (part.clone(), None)).collect();
    let whole = [
        ("body", body.as_ref().map(text)),
        ("senses", senses.as_ref().map(text)),
        ("group", group.as_ref().map(text)),
        ("ways", ways.as_ref().map(text)),
        ("gives", gives.as_ref().map(text)),
        ("resists_push", resists_push.as_ref().map(text)),
        ("struck", struck.as_ref().map(text)),
        ("home", home.as_ref().map(text)),
        ("grows", grows.as_ref().map(text)),
    ];
    let whole = whole.into_iter();
    parts.extend(
        (whole.filter(|(_, says)| says.is_some())).map(|(field, says)| (field.to_owned(), says)),
    );
    let named = (gauges
        .iter()
        .map(|(name, rules)| ("gauges", name, text(rules))))
    .chain(calls.iter().map(|(name, call)| ("calls", name, text(call))))
    .chain((strikes.iter()).map(|(name, strike)| ("strikes", name, text(strike))))
    .chain(does.iter().map(|deed| ("does", &deed.name, text(deed))))
    .chain(takes.iter().map(|rule| ("takes", &rule.name, text(rule))));
    parts.extend(named.map(|(field, name, says)| (format!("{field}.{name}"), Some(says))));
    let added = (tags.iter().map(|tag| ("tags", text(tag))))
        .chain(feels.iter().map(|one| ("feels", text(one))))
        .chain(voice.iter().map(|one| ("voice", text(one))))
        .chain(heeds.iter().map(|one| ("heeds", text(one))));
    parts.extend(added.map(|(field, says)| (format!("{field}.{says}"), Some(says))));
    parts
}
