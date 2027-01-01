//! What packs change of the gauges of others (`rules/gauge_changes/<name>.ron`, ADR 0086): whom each file changes, which
//! two may not both, and what the gauges come to. That hangs on the packs and their files alone, never on the order they
//! are loaded in.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use serde::Deserialize;

use super::load::{Written, entry_problems, may_name, named, parsed, problem, reachable};
use super::{
    AfterDeath, AtMin, GaugeChange, GaugeRules, GaugeSource, GaugeStatus, MAX_GAUGE_CHANGES,
    MAX_GAUGE_STATUSES, MaxMoves, ShownTo, thousandths_or_none,
};
use crate::ContentError;
use crate::changes::{Clash, FileParts, Needs, Parts, clashes, depends, holds, pack_of, place};
use crate::checks::named_files;
use crate::pack::{PackManifest, pack_set};

/// The most files of `rules/gauge_changes/` a set of packs may have, all together.
pub const MAX_GAUGE_CHANGE_FILES: usize = 256;
/// The most gauges one of them may name.
pub const MAX_GAUGES_CHANGED: usize = 64;

/// Contents of a `rules/gauge_changes/<name>.ron` file: what this pack changes of the gauges of the packs it depends on.
///
/// ```ron
/// // content/mymod/rules/gauge_changes/deep_breath.ron
/// (
///     gauges: ["other:breath"],
///     changes: (
///         max: 30,
///         instead: [(name: "back", each_s: 8, when: not(breathless))],
///         changes: [(name: "asleep", each_s: 1, when: still)],
///     ),
/// )
/// ```
///
/// Two files may change one gauge, as long as they do not say one thing of it otherwise (the same field, the change of the
/// same name, the same status): that is refused, unless the pack of one depends on the pack of the other, and then has the
/// last word.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaugeChangeFile {
    /// Which it changes, 1 to 64 names: a gauge of a pack that this one depends on, `pack:name`. One of this pack says it in
    /// its own file, and one of a creature is changed in `creature_changes/`.
    pub gauges: Vec<String>,
    /// What changes, in the words of a gauge's own file; what is left out stays as it is.
    pub changes: GaugeSays,
}

/// What a file changes of a gauge.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaugeSays {
    /// What it takes away, before anything else: `start`, `at_min`, `changes` or `gives` for all of it, `changes.name` for
    /// the change of this name, `gives.pack:name` for this status. One of the gauges it changes has it at least.
    #[serde(default)]
    pub without: Vec<String>,
    /// Its lowest value.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub min: Option<i32>,
    /// Its highest value.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub max: Option<i32>,
    /// What a new player has of it.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub start: Option<i32>,
    /// What makes it go up or down too, beside what does already. One whose `name` the gauge has already is refused: it
    /// goes in `instead`.
    #[serde(default)]
    pub changes: Vec<GaugeChange>,
    /// Changes that take the place of those of the same `name`, which one of the gauges it changes has at least.
    #[serde(default)]
    pub instead: Vec<GaugeChange>,
    /// The statuses it gives too; one that it gives already is given when this says, and no longer when its own file does.
    #[serde(default)]
    pub gives: Vec<GaugeStatus>,
    /// Whether it goes down and gives its statuses whatever the mode of its player says.
    #[serde(default)]
    pub in_every_mode: Option<bool>,
    /// What happens at its lowest value.
    #[serde(default)]
    pub at_min: Option<AtMin>,
    /// What a player has of it as it comes back from death.
    #[serde(default)]
    pub after_death: Option<AfterDeath>,
    /// What becomes of what a player has of it as a status moves its highest value.
    #[serde(default)]
    pub when_max_moves: Option<MaxMoves>,
    /// Which players are told of it.
    #[serde(default)]
    pub shown_to: Option<ShownTo>,
}

/// A file of changes.
struct Change<'a> {
    file: String,
    pack: &'a str,
    says: GaugeSays,
}

/// The changes of every pack.
#[derive(Default)]
pub(super) struct Changes<'a> {
    /// One of a pack that depends on another after it, whatever order the packs are loaded in.
    all: Vec<Change<'a>>,
    /// Those of each gauge, by their places in `all`, in order.
    of: BTreeMap<String, Vec<usize>>,
    /// Those that are wrong by themselves, that name a gauge whose file is not read, or that clash with another: which
    /// parts they speak of is not held against the gauges, which are not what they would be.
    unsure: BTreeSet<usize>,
    /// The packs with a file that is not read at all.
    unread: BTreeSet<&'a str>,
    needs: Needs<'a>,
}

/// A gauge once changed.
pub(super) struct Made {
    pub rules: GaugeRules,
    /// The files that changed it, in order.
    pub changed_by: Vec<String>,
    /// The file that each status it gives is said by last, where that is not its own.
    pub gives: BTreeMap<String, String>,
}

/// What came of the parts that the files speak of, each with the place of its file.
#[derive(Default)]
struct Found {
    /// Those taken away, or whose place was taken, that a gauge had.
    there: BTreeSet<(usize, String)>,
    /// The names of what is added that a gauge has already, with one such gauge.
    twice: BTreeMap<(usize, String), String>,
}

impl<'a> Changes<'a> {
    /// What `packs` change of the gauges `written`; `broken`: the names of those whose file is not read.
    pub(super) fn read<S: AsRef<str>>(
        packs: &[GaugeSource<'a, S>],
        written: &BTreeMap<String, Written<'_>>,
        broken: &BTreeSet<String>,
        errors: &mut Vec<ContentError>,
    ) -> Self {
        let mut changes = Self::default();
        let count: usize = packs.iter().map(|pack| pack.changes.len()).sum();
        if count == 0 {
            return changes;
        }
        if count > MAX_GAUGE_CHANGE_FILES {
            let message = format!("{count} files, at most {MAX_GAUGE_CHANGE_FILES}");
            errors.push(problem("rules/gauge_changes", message));
            return changes;
        }
        let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
        let needs: Needs<'a> = (packs.iter())
            .map(|pack| pack.manifest.id.as_str())
            .map(|id| (id, pack_set(&manifests, [id])))
            .collect();
        let mut files = Vec::with_capacity(count);
        for pack in packs {
            let folder = format!("{}/rules/gauge_changes", pack.dir);
            let there = named_files(&folder, pack.changes, errors);
            files.extend((there.into_iter()).map(|(_, file, text)| (pack.manifest, file, text)));
        }
        files.sort_by_cached_key(|(pack, file, _)| (place(&pack.id, &needs), file.clone()));
        for (pack, file, text) in files {
            let GaugeChangeFile {
                gauges,
                changes: says,
            } = match parsed(&file, text) {
                Ok(read) => read,
                Err(error) => {
                    errors.push(error);
                    changes.unread.insert(pack.id.as_str());
                    continue;
                }
            };
            // Before it is held against the others, thing by thing.
            if let Some(message) = too_many(&says) {
                errors.push(problem(&file, message));
                changes.unread.insert(pack.id.as_str());
                continue;
            }
            let at = changes.all.len();
            let mut wrong = wrong_by_itself(pack, &says, written, broken);
            if !(1..=MAX_GAUGES_CHANGED).contains(&gauges.len()) {
                let count = gauges.len();
                wrong.push(format!(
                    "`gauges`: {count} entries, expected 1 to {MAX_GAUGES_CHANGED}"
                ));
            }
            // More are refused just above.
            let whom: BTreeSet<&String> = gauges.iter().take(MAX_GAUGES_CHANGED).collect();
            for gauge in whom {
                match may_change(pack, gauge, written, broken) {
                    Ok(true) => changes.of.entry(gauge.clone()).or_default().push(at),
                    Ok(false) => {
                        changes.unsure.insert(at);
                    }
                    Err(message) => {
                        wrong.push(format!("`gauges`: {message}"));
                    }
                }
            }
            if !wrong.is_empty() {
                changes.unsure.insert(at);
            }
            errors.extend((wrong.into_iter()).map(|message| problem(&file, message)));
            let pack = pack.id.as_str();
            changes.all.push(Change { file, pack, says });
        }
        changes.needs = needs;
        changes.refuse_clashes(errors);
        changes
    }

    /// Refuses two files that say one thing of one gauge otherwise.
    fn refuse_clashes(&mut self, errors: &mut Vec<ContentError>) {
        let said: Vec<FileParts<'_>> = (self.all.iter())
            .map(|one| FileParts {
                file: &one.file,
                pack: one.pack,
                parts: parts(&one.says),
            })
            .collect();
        for Clash { files, at, message } in clashes(&said, &self.of, &self.needs) {
            errors.push(problem(&at, message));
            self.unsure.extend(files);
        }
    }

    /// Every gauge of `written`, changed.
    pub(super) fn made(
        &self,
        written: &BTreeMap<String, Written<'_>>,
        errors: &mut Vec<ContentError>,
    ) -> BTreeMap<String, Made> {
        let mut found = Found::default();
        let made = (written.iter())
            .map(|(name, one)| (name.clone(), self.changed(name, &one.rules, &mut found)))
            .collect();
        self.refuse_wrong_parts(&found, errors);
        made
    }

    /// The gauge `name`, whose own file says `rules`, once changed.
    fn changed(&self, name: &str, rules: &GaugeRules, found: &mut Found) -> Made {
        let mut made = Made {
            rules: rules.clone(),
            changed_by: Vec::new(),
            gives: BTreeMap::new(),
        };
        let Some(places) = self.of.get(name) else {
            return made;
        };
        // What it has or had: what another file took away first is no mistake of a later one.
        let mut had = parts_of(rules);
        // The names of the changes that files added.
        let mut added = BTreeSet::new();
        for &at in places {
            let Some(change) = self.all.get(at) else {
                continue;
            };
            let says = &change.says;
            for part in &says.without {
                if had.contains(part) {
                    found.there.insert((at, part.clone()));
                }
                take_away(&mut made.rules, part);
            }
            for new in &says.instead {
                let Some(name) = &new.name else {
                    continue;
                };
                let mut there = made.rules.changes.iter_mut();
                // Unlike one taken away, one that is gone already leaves this one no place: it would be lost unsaid.
                if let Some(old) = there.find(|old| old.name.as_ref() == Some(name)) {
                    *old = new.clone();
                    found.there.insert((at, format!("changes.{name}")));
                }
            }
            for new in &says.changes {
                let same = |old: &&GaugeChange| new.name.is_some() && old.name == new.name;
                match (made.rules.changes.iter().find(same), &new.name) {
                    // Another file added the very same: it is there once.
                    (Some(old), Some(name)) if old == new && added.contains(name) => {}
                    (Some(_), Some(there)) => {
                        let gauge = name.to_owned();
                        found.twice.insert((at, there.clone()), gauge);
                    }
                    _ => {
                        added.extend(new.name.clone());
                        made.rules.changes.push(new.clone());
                    }
                }
            }
            for new in &says.gives {
                let gives = &mut made.rules.gives;
                match gives.iter_mut().find(|old| old.status == new.status) {
                    Some(old) => old.clone_from(new),
                    None => gives.push(new.clone()),
                }
                made.gives.insert(new.status.clone(), change.file.clone());
            }
            set_fields(&mut made.rules, says);
            had.extend(parts_of(&made.rules));
            made.changed_by.push(change.file.clone());
        }
        made
    }

    /// Refuses what a file takes away, or takes the place of, and that none of the gauges it changes has, and the names of
    /// what it adds that one of them has.
    fn refuse_wrong_parts(&self, found: &Found, errors: &mut Vec<ContentError>) {
        let unsure = self.unsure.iter().filter_map(|&at| self.all.get(at));
        let faulty: BTreeSet<&str> = (unsure.map(|one| one.pack))
            .chain(self.unread.iter().copied())
            .collect();
        for (at, one) in self.all.iter().enumerate() {
            // What it speaks of may be what a file at fault would have made: that one is told alone.
            let builds_on = |pack: &&str| *pack == one.pack || depends(one.pack, pack, &self.needs);
            if faulty.iter().any(builds_on) {
                continue;
            }
            for part in one.says.without.iter().filter(|part| is_part(part)) {
                if !found.there.contains(&(at, part.clone())) {
                    let message = format!("`changes.without`: no gauge it changes has `{part}`");
                    errors.push(problem(&one.file, message));
                }
            }
            for name in one.says.instead.iter().filter_map(|new| new.name.as_ref()) {
                if !found.there.contains(&(at, format!("changes.{name}"))) {
                    let message = format!(
                        "`changes.instead`: no gauge it changes has a change named `{name}`"
                    );
                    errors.push(problem(&one.file, message));
                }
            }
            for name in one.says.changes.iter().filter_map(|new| new.name.as_ref()) {
                if let Some(gauge) = found.twice.get(&(at, name.clone())) {
                    let message = format!(
                        "`changes.changes`: `{gauge}` has a change named `{name}` already: what takes its place goes in `instead`"
                    );
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }
}

/// Whether a file of `pack` may change `gauge`: not when that one's file is not read, which is told with it. Else why it
/// may not.
fn may_change(
    pack: &PackManifest,
    gauge: &str,
    written: &BTreeMap<String, Written<'_>>,
    broken: &BTreeSet<String>,
) -> Result<bool, String> {
    reachable(pack, gauge)?;
    if pack_of(gauge) == pack.id {
        return Err(format!(
            "`{gauge}` is of this pack itself, whose own file says it"
        ));
    }
    if written.contains_key(gauge) {
        Ok(true)
    } else if broken.contains(gauge) {
        Ok(false)
    } else {
        Err(format!("no loaded pack has the gauge `{gauge}`"))
    }
}

/// Why `says` has more than any gauge may come to, or than there is to take away.
fn too_many(says: &GaugeSays) -> Option<String> {
    let lists = [
        (
            "`changes` and `instead`",
            says.changes.len() + says.instead.len(),
            MAX_GAUGE_CHANGES,
        ),
        ("`gives`", says.gives.len(), MAX_GAUGE_STATUSES),
        (
            "`without`",
            says.without.len(),
            MAX_GAUGE_CHANGES + MAX_GAUGE_STATUSES,
        ),
    ];
    let (list, count, most) = lists.into_iter().find(|(_, count, most)| count > most)?;
    Some(format!("{list}: {count} entries, at most {most}"))
}

/// What a file of `pack` says that cannot be, whatever it changes.
fn wrong_by_itself(
    pack: &PackManifest,
    says: &GaugeSays,
    written: &BTreeMap<String, Written<'_>>,
    broken: &BTreeSet<String>,
) -> Vec<String> {
    if *says == GaugeSays::default() {
        return vec!["`changes`: it says nothing".to_owned()];
    }
    let entries: Vec<&GaugeChange> = says.changes.iter().chain(&says.instead).collect();
    let mut wrong = entry_problems(&entries, &says.gives);
    if says.instead.iter().any(|new| new.name.is_none()) {
        wrong.push(
            "`changes.instead`: each has a `name`, that of the change whose place it takes"
                .to_owned(),
        );
    }
    let mut given = BTreeSet::new();
    for new in &says.gives {
        let status = &new.status;
        wrong.extend(may_name(pack, "status", status).err());
        if !given.insert(status) {
            wrong.push(format!("`changes.gives`: `{status}` is there twice"));
        }
    }
    for harm in entries.iter().filter_map(|new| new.harm.as_ref()) {
        wrong.extend(may_name(pack, "harm", harm).err());
    }
    let tests = entries.iter().filter_map(|new| new.when.as_ref());
    for gauge in named(tests.chain(says.gives.iter().flat_map(GaugeStatus::tests))) {
        if let Err(message) = reachable(pack, gauge) {
            wrong.push(message);
        } else if !written.contains_key(gauge) && !broken.contains(gauge) {
            wrong.push(format!("no loaded pack has the gauge `{gauge}`"));
        }
    }
    let said = said(says);
    let mut gone = BTreeSet::new();
    for part in &says.without {
        if !is_part(part) {
            wrong.push(format!(
                "`changes.without`: `{part}` is not `start`, `at_min`, `changes`, `changes.name`, `gives` or `gives.pack:name`"
            ));
        } else if !gone.insert(part) {
            wrong.push(format!("`changes.without`: `{part}` is there twice"));
        } else if said.contains_key(part) {
            wrong.push(format!(
                "`changes.without`: it takes `{part}` away and says it too"
            ));
        }
    }
    wrong
}

/// Whether `part` is how something that can be taken away is said.
fn is_part(part: &str) -> bool {
    matches!(part, "start" | "at_min" | "changes" | "gives")
        || (part
            .strip_prefix("changes.")
            .or(part.strip_prefix("gives.")))
        .is_some_and(|name| !name.is_empty())
}

/// What `rules` have that can be taken away.
fn parts_of(rules: &GaugeRules) -> BTreeSet<String> {
    let fields = [
        ("start", rules.start.is_some()),
        ("at_min", rules.at_min.is_some()),
        ("changes", !rules.changes.is_empty()),
        ("gives", !rules.gives.is_empty()),
    ];
    let fields = fields.into_iter().filter(|(_, is)| *is);
    let names = rules.changes.iter().filter_map(|one| one.name.as_ref());
    let names = names.map(|name| format!("changes.{name}"));
    let given = (rules.gives.iter()).map(|one| format!("gives.{}", one.status));
    (fields.map(|(field, _)| field.to_owned()))
        .chain(names)
        .chain(given)
        .collect()
}

fn take_away(rules: &mut GaugeRules, part: &str) {
    match part {
        "start" => rules.start = None,
        "at_min" => rules.at_min = None,
        _ => {}
    }
    // `changes` is all of them, those without a name too.
    let stays = |one: &GaugeChange| {
        let name = one.name.as_deref().unwrap_or_default();
        !holds(part, &format!("changes.{name}"))
    };
    rules.changes.retain(stays);
    (rules.gives).retain(|one| !holds(part, &format!("gives.{}", one.status)));
}

/// Makes of `rules` what `says` of each field that is no list.
fn set_fields(rules: &mut GaugeRules, says: &GaugeSays) {
    fn set<T: Copy>(field: &mut T, says: Option<T>) {
        if let Some(says) = says {
            *field = says;
        }
    }
    set(&mut rules.min, says.min);
    set(&mut rules.max, says.max);
    rules.start = says.start.or(rules.start);
    set(&mut rules.in_every_mode, says.in_every_mode);
    rules.at_min = says.at_min.or(rules.at_min);
    set(&mut rules.after_death, says.after_death);
    set(&mut rules.when_max_moves, says.when_max_moves);
    set(&mut rules.shown_to, says.shown_to);
}

/// What `says` comes to, part by part.
fn parts(says: &GaugeSays) -> Parts {
    let gone = says.without.iter().map(|part| (part.clone(), None));
    gone.chain(said(says)).collect()
}

/// What `says` gives a value. What is added without a name is a thing of its own, so that any number of files may.
fn said(says: &GaugeSays) -> Parts {
    fn text(value: &impl Debug) -> String {
        format!("{value:?}")
    }
    let GaugeSays {
        without: _,
        min,
        max,
        start,
        changes,
        instead,
        gives,
        in_every_mode,
        at_min,
        after_death,
        when_max_moves,
        shown_to,
    } = says;
    let fields = [
        ("min", min.as_ref().map(text)),
        ("max", max.as_ref().map(text)),
        ("start", start.as_ref().map(text)),
        ("in_every_mode", in_every_mode.as_ref().map(text)),
        ("at_min", at_min.as_ref().map(text)),
        ("after_death", after_death.as_ref().map(text)),
        ("when_max_moves", when_max_moves.as_ref().map(text)),
        ("shown_to", shown_to.as_ref().map(text)),
    ];
    let fields = fields.into_iter().filter(|(_, says)| says.is_some());
    let mut parts: Parts = (fields.map(|(field, says)| (field.to_owned(), says))).collect();
    parts.extend(changes.iter().map(|new| {
        let name = new.name.clone().unwrap_or_else(|| text(new));
        (format!("changes.{name}"), Some(text(new)))
    }));
    parts.extend(instead.iter().map(|new| {
        let name = new.name.clone().unwrap_or_else(|| text(new));
        // Not the same as one that is added, though it be written alike.
        (
            format!("changes.{name}"),
            Some(format!("instead {}", text(new))),
        )
    }));
    let given = gives.iter();
    parts.extend(given.map(|new| (format!("gives.{}", new.status), Some(text(&new.when)))));
    parts
}
