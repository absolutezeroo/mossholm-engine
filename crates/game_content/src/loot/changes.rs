//! What the files of a pack say of the loot tables of others (`changes` and `replaces` of [`LootFile`]): which tables
//! each may change, which two files may not both, and what the tables come to. That hangs on the packs and their files
//! alone, never on the order they are loaded in.

use std::collections::{BTreeMap, BTreeSet};

use super::groups::{self, Groups};
use super::{
    LootFile, LootTable, MAX_LOOT_CHANGED_ENTRIES, MAX_LOOT_CHANGES, Written, pack_of, problem,
};
use crate::ContentError;
use crate::blocks::{LootEntry, MAX_LOOT_ENTRIES};
use crate::gauges::may_name;

/// All that each pack depends on, directly or not, by its id.
pub(super) type Needs<'a> = BTreeMap<&'a str, BTreeSet<String>>;

/// The tables once changed, and the files that changed each.
#[derive(Default)]
pub(super) struct Made {
    pub tables: BTreeMap<String, LootTable>,
    pub changed: BTreeMap<String, Vec<String>>,
}

/// The files that say something of the tables of other packs.
struct Changes<'a> {
    /// One of a pack that depends on another after it, whatever order the packs are loaded in.
    all: Vec<&'a Written<'a>>,
    /// Those of each table, by their places in `all`, in order.
    of: BTreeMap<&'a str, Vec<usize>>,
    /// Those that name a table that cannot be changed, or that clash with another: which names they speak of is not
    /// held against the tables, which are not what they would be.
    unsure: BTreeSet<usize>,
}

/// The tables of `written`, with what the other files say of them; `broken`: the names of the files that are not read.
pub(super) fn all_made<'a>(
    written: &'a BTreeMap<String, Written<'a>>,
    broken: &BTreeSet<String>,
    groups: &'a Groups,
    needs: &Needs<'_>,
    errors: &mut Vec<ContentError>,
) -> Made {
    let mut changes = Changes::of_files(written, broken, groups, needs, errors);
    changes.refuse_clashes(needs, errors);
    changes.made(written, needs, errors)
}

impl<'a> Changes<'a> {
    fn of_files(
        written: &'a BTreeMap<String, Written<'a>>,
        broken: &BTreeSet<String>,
        groups: &'a Groups,
        needs: &Needs<'_>,
        errors: &mut Vec<ContentError>,
    ) -> Self {
        let all = written.values().filter(|one| one.says.is_of_others());
        let mut all: Vec<&'a Written<'a>> = all.collect();
        // A pack needs all that those it depends on need, and them: it needs more than each.
        let needed = |pack: &str| needs.get(pack).map_or(0, BTreeSet::len);
        all.sort_by(|a, b| {
            let (one, other) = (a.pack.id.as_str(), b.pack.id.as_str());
            (needed(one), one, &a.file).cmp(&(needed(other), other, &b.file))
        });
        let mut of: BTreeMap<&'a str, Vec<usize>> = BTreeMap::new();
        let mut unsure = BTreeSet::new();
        for (at, &one) in all.iter().enumerate() {
            let changes = one.says.changes.iter().map(|table| ("changes", table));
            let replaces = one.says.replaces.iter().map(|table| ("replaces", table));
            // Once each, one that is named and in a group too.
            let mut tables: BTreeSet<&'a str> = BTreeSet::new();
            // More are refused with the file.
            for (field, table) in changes.chain(replaces).take(MAX_LOOT_ENTRIES) {
                let may = match table.strip_prefix('#') {
                    Some(group) => members(one, group, groups).map(|members| {
                        tables.extend(members.iter().map(String::as_str));
                        // A file that is not read may be of the group, and have what this one speaks of.
                        broken.is_empty()
                    }),
                    None => may_change(one, table, written, broken).inspect(|&may| {
                        if may {
                            tables.insert(table);
                        }
                    }),
                };
                match may {
                    Ok(true) => {}
                    Ok(false) => {
                        unsure.insert(at);
                    }
                    Err(message) => {
                        errors.push(problem(&one.file, format!("`{field}`: {message}")));
                        unsure.insert(at);
                    }
                }
            }
            for table in tables {
                of.entry(table).or_default().push(at);
            }
        }
        for (table, places) in &mut of {
            if places.len() > MAX_LOOT_CHANGES {
                let count = places.len();
                let file = written.get(*table).map_or("loot", |one| one.file.as_str());
                let message = format!("{count} files change it, at most {MAX_LOOT_CHANGES}");
                errors.push(problem(file, message));
                unsure.extend(places.drain(MAX_LOOT_CHANGES..));
            }
        }
        Self { all, of, unsure }
    }

    /// Two files that say one thing of one table otherwise, neither of a pack that depends on the other's: which holds
    /// would be a matter of order, and nobody would be told.
    fn refuse_clashes(&mut self, needs: &Needs<'_>, errors: &mut Vec<ContentError>) {
        // What two files say otherwise does not hang on the table: once for each two is enough.
        let mut held = BTreeSet::new();
        for (table, places) in &self.of {
            for (nth, &later) in places.iter().enumerate() {
                for &first in places.iter().take(nth) {
                    if !held.insert((first, later)) {
                        continue;
                    }
                    let (Some(one), Some(other)) = (self.all.get(later), self.all.get(first))
                    else {
                        continue;
                    };
                    let (pack, others) = (&one.pack.id, &other.pack.id);
                    let depends = pack != others
                        && (needs.get(pack.as_str())).is_some_and(|needs| needs.contains(others));
                    if depends {
                        continue;
                    }
                    let file = &other.file;
                    let message = if let Some(what) = clash(&one.says, &other.says, table) {
                        format!("{what} is changed by {file} too, otherwise")
                    } else if order_tells(&one.says, &other.says) {
                        format!(
                            "what it adds to `{table}` and what {file} adds have a `last`, which would hide one or the other by how the packs are named"
                        )
                    } else {
                        continue;
                    };
                    let message =
                        format!("{message}: one must leave it, or its pack depend on the other's");
                    errors.push(problem(&one.file, message));
                    self.unsure.extend([first, later]);
                }
            }
        }
    }

    /// Every table of `written`, changed.
    fn made(
        &self,
        written: &'a BTreeMap<String, Written<'a>>,
        needs: &Needs<'_>,
        errors: &mut Vec<ContentError>,
    ) -> Made {
        let mut made = Made::default();
        let mut found = Found::default();
        let mut cut = false;
        for (name, one) in written {
            if one.says.is_of_others() {
                continue;
            }
            let mut table = Changing::new(name, &one.says);
            let mut files = Vec::new();
            for &at in self.of.get(name.as_str()).into_iter().flatten() {
                let Some(&change) = self.all.get(at) else {
                    continue;
                };
                let pack = change.pack.id.as_str();
                let is_known = pack == pack_of(name)
                    || (needs.get(pack)).is_some_and(|needs| needs.contains(pack_of(name)));
                table.change((at, is_known), &change.says, &mut found);
                files.push(change.file.clone());
                let count = table.len();
                if count > MAX_LOOT_CHANGED_ENTRIES {
                    let message = format!(
                        "`{name}` has {count} entries with these, at most {MAX_LOOT_CHANGED_ENTRIES}"
                    );
                    errors.push(problem(&change.file, message));
                    cut = true;
                    break;
                }
            }
            if !files.is_empty() {
                made.changed.insert(name.clone(), files);
            }
            made.tables.insert(name.clone(), table.done());
        }
        if !cut {
            self.refuse_wrong_names(&found, errors);
        }
        made
    }

    /// Refuses the names that a file takes away, or takes the place of, and that none of the tables it changes has, and
    /// those of what it adds that one of them has.
    fn refuse_wrong_names(&self, found: &Found<'a>, errors: &mut Vec<ContentError>) {
        for (at, &one) in self.all.iter().enumerate() {
            if self.unsure.contains(&at) || one.says.changes.is_empty() {
                continue;
            }
            let without = one
                .says
                .without
                .iter()
                .map(|name| ("without", name.as_str()));
            let instead = names(&one.says.instead).map(|name| ("instead", name));
            for (field, name) in without.chain(instead) {
                if !found.there.contains(&(at, name)) {
                    let message =
                        format!("`{field}`: no table it changes has an entry named `{name}`");
                    errors.push(problem(&one.file, message));
                }
            }
            for name in names(&one.says.entries) {
                if let Some(table) = found.twice.get(&(at, name)) {
                    let message = format!(
                        "`entries`: `{table}` has an entry named `{name}` already: what takes its place goes in `instead`"
                    );
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }
}

/// What came of the names that the files say, each with the place of its file.
#[derive(Default)]
struct Found<'a> {
    /// Those taken away, or whose place was taken, that a table had.
    there: BTreeSet<(usize, &'a str)>,
    /// Those of what is added that a table has already, with one such table.
    twice: BTreeMap<(usize, &'a str), &'a str>,
}

/// The tables of the group `group`, which the file `one` names; else why it may not.
fn members<'a>(
    one: &Written<'_>,
    group: &str,
    groups: &'a Groups,
) -> Result<&'a BTreeSet<String>, String> {
    may_name(one.pack, "group of tables", group)?;
    groups.get(group).ok_or_else(|| groups::unknown(group))
}

/// Whether the file `one` changes the table `table`: not when that one's file is not read, which is told with it.
/// Else why it may not.
pub(super) fn may_change(
    one: &Written<'_>,
    table: &str,
    written: &BTreeMap<String, Written<'_>>,
    broken: &BTreeSet<String>,
) -> Result<bool, String> {
    may_name(one.pack, "table", table)?;
    if pack_of(table) == one.pack.id {
        return Err(format!(
            "`{table}` is of this pack itself, whose own file says it"
        ));
    }
    match written.get(table) {
        Some(other) if other.says.is_of_others() => Err(format!(
            "`{table}` is no table: its file says what those of other packs give"
        )),
        Some(_) => Ok(true),
        None if broken.contains(table) => Ok(false),
        None => Err(format!("no loaded pack has the table `{table}`")),
    }
}

/// What two files both say of `table`, and not alike: an entry of one name, or all of it when one replaces it.
fn clash(one: &LootFile, other: &LootFile, table: &str) -> Option<String> {
    let whole = [one, other].map(|says| !says.replaces.is_empty());
    if whole.contains(&true) {
        let alike = !whole.contains(&false) && one.entries == other.entries;
        return (!alike).then(|| format!("`{table}`"));
    }
    let (says, said) = (parts(one), parts(other));
    let mut names = says.keys();
    let name = names.find(|&name| said.contains_key(name) && said.get(name) != says.get(name))?;
    Some(format!("the entry `{name}` of `{table}`"))
}

/// Whether what two files add to one table would be read or not by which comes first. Of the files whose entries have a
/// `last`, one hides what the other adds; and an entry that both add alike is there once, before such a `last` or after.
fn order_tells(one: &LootFile, other: &LootFile) -> bool {
    if one.entries == other.entries {
        return false;
    }
    let stops = [one, other].map(|says| says.entries.iter().any(|entry| entry.last));
    let shared = || names(&one.entries).any(|name| names(&other.entries).any(|said| said == name));
    !stops.contains(&false) || (stops.contains(&true) && shared())
}

/// What a file says of an entry of some name.
#[derive(PartialEq)]
enum Part<'a> {
    Gone,
    Instead(&'a LootEntry),
    Added(&'a LootEntry),
}

/// What a file says of each entry it names. What is only added without a name is not here, so that any number of files
/// may.
fn parts(says: &LootFile) -> BTreeMap<&str, Part<'_>> {
    let gone = says.without.iter().map(|name| (name.as_str(), Part::Gone));
    let instead = says.instead.iter();
    let instead = instead.filter_map(|entry| Some((entry.name.as_deref()?, Part::Instead(entry))));
    let added = says.entries.iter();
    let added = added.filter_map(|entry| Some((entry.name.as_deref()?, Part::Added(entry))));
    // One that is taken away and added again is what is added: the last of a name is kept.
    gone.chain(instead).chain(added).collect()
}

fn names(entries: &[LootEntry]) -> impl Iterator<Item = &str> {
    entries.iter().filter_map(|entry| entry.name.as_deref())
}

/// A table that is being changed.
struct Changing<'a> {
    name: &'a str,
    own: Vec<LootEntry>,
    /// What each file added, in the order they are made.
    added: Vec<Vec<LootEntry>>,
    /// The names that its entries have or had: what another file took away first is no mistake of a later one.
    names: BTreeSet<&'a str>,
}

impl<'a> Changing<'a> {
    fn new(name: &'a str, says: &'a LootFile) -> Self {
        Self {
            name,
            own: says.entries.clone(),
            added: Vec::new(),
            names: names(&says.entries).collect(),
        }
    }

    /// Makes of it what the file `says`, the one at `at`; what came of the names it speaks of goes in `found`. `is_known`:
    /// whether who wrote that file may know this table, whose pack its own needs.
    fn change(&mut self, (at, is_known): (usize, bool), says: &'a LootFile, found: &mut Found<'a>) {
        if !says.replaces.is_empty() {
            self.own.clone_from(&says.entries);
            self.added.clear();
            self.names.extend(names(&says.entries));
            return;
        }
        for name in &says.without {
            if self.names.contains(name.as_str()) {
                found.there.insert((at, name.as_str()));
            }
            let stays = |entry: &LootEntry| entry.name.as_ref() != Some(name);
            self.own.retain(stays);
            for list in &mut self.added {
                list.retain(stays);
            }
        }
        for entry in &says.instead {
            let Some(name) = entry.name.as_deref() else {
                continue;
            };
            // Unlike one taken away, one that is gone already leaves this one no place: it would be lost unsaid.
            if let Some(there) = self.named(name) {
                *there = entry.clone();
                found.there.insert((at, name));
            }
        }
        let mut new = Vec::new();
        for entry in &says.entries {
            let Some(name) = entry.name.as_deref() else {
                new.push(entry.clone());
                continue;
            };
            // Another file added the very same: it is there once.
            if self.adds(entry) {
                continue;
            }
            if self.named(name).is_none() {
                new.push(entry.clone());
            } else if is_known {
                found.twice.insert((at, name), self.name);
            } else {
                // Two packs that know nothing of each other chose one name: nobody's mistake, and both give. The name
                // stays that of the table's own.
                let nameless = LootEntry {
                    name: None,
                    ..entry.clone()
                };
                if !self.adds(&nameless) {
                    new.push(nameless);
                }
            }
        }
        self.added.push(new);
        self.names.extend(names(&says.entries));
    }

    /// Whether another file added the very same.
    fn adds(&self, entry: &LootEntry) -> bool {
        self.added.iter().flatten().any(|other| other == entry)
    }

    /// The entry of this name, if there is one.
    fn named(&mut self, name: &str) -> Option<&mut LootEntry> {
        let added = self.added.iter_mut().flatten();
        let mut all = self.own.iter_mut().chain(added);
        all.find(|entry| entry.name.as_deref() == Some(name))
    }

    fn len(&self) -> usize {
        self.own.len() + self.added.iter().map(Vec::len).sum::<usize>()
    }

    /// What was added first, that no `last` of the table's own hides it. A file whose entries have a `last` comes after
    /// those that have none, or what these add would hang on how the packs are named.
    fn done(mut self) -> LootTable {
        self.added.reverse();
        self.added
            .sort_by_key(|list| list.iter().any(|entry| entry.last));
        let entries = self.added.into_iter().flatten().chain(self.own);
        LootTable {
            entries: entries.collect(),
        }
    }
}
