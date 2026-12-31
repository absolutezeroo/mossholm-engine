//! What the files of a pack say of the loot tables of others (`changes` and `replaces` of [`LootFile`]): which tables
//! each may change, which two files may not both, and what the tables come to. That hangs on the packs and their files
//! alone, never on the order they are loaded in.

use std::collections::{BTreeMap, BTreeSet};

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
    /// Those that name a table that cannot be changed: what else they say is not held against the tables.
    unsure: BTreeSet<usize>,
}

/// The tables of `written`, with what the other files say of them; `broken`: the names of the files that are not read.
pub(super) fn all_made<'a>(
    written: &'a BTreeMap<String, Written<'a>>,
    broken: &BTreeSet<String>,
    needs: &Needs<'_>,
    errors: &mut Vec<ContentError>,
) -> Made {
    let changes = Changes::of_files(written, broken, needs, errors);
    changes.refuse_clashes(needs, errors);
    changes.made(written, errors)
}

impl<'a> Changes<'a> {
    fn of_files(
        written: &'a BTreeMap<String, Written<'a>>,
        broken: &BTreeSet<String>,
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
            // More are refused with the file.
            for (field, table) in changes.chain(replaces).take(MAX_LOOT_ENTRIES) {
                match may_change(one, table, written, broken) {
                    Ok(true) => of.entry(table.as_str()).or_default().push(at),
                    Ok(false) => {
                        unsure.insert(at);
                    }
                    Err(message) => {
                        errors.push(problem(&one.file, format!("`{field}`: {message}")));
                        unsure.insert(at);
                    }
                }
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
    fn refuse_clashes(&self, needs: &Needs<'_>, errors: &mut Vec<ContentError>) {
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
                    if let Some(what) = clash(&one.says, &other.says, table) {
                        let message = format!(
                            "{what} is changed by {} too, otherwise: one must leave it, or its pack depend on the other's",
                            other.file
                        );
                        errors.push(problem(&one.file, message));
                    }
                }
            }
        }
    }

    /// Every table of `written`, changed.
    fn made(
        &self,
        written: &'a BTreeMap<String, Written<'a>>,
        errors: &mut Vec<ContentError>,
    ) -> Made {
        let mut made = Made::default();
        // What each file takes away that was there.
        let mut found: BTreeSet<(usize, &'a str)> = BTreeSet::new();
        let mut cut = false;
        for (name, one) in written {
            if one.says.is_of_others() {
                continue;
            }
            let mut table = Changing::new(&one.says);
            let mut files = Vec::new();
            for &at in self.of.get(name.as_str()).into_iter().flatten() {
                let Some(&change) = self.all.get(at) else {
                    continue;
                };
                table.change(at, &change.says, &mut found);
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
            self.refuse_not_there(&found, errors);
        }
        made
    }

    /// Refuses what a file takes away and that none of the tables it changes has, `found` being what was there.
    fn refuse_not_there(&self, found: &BTreeSet<(usize, &'a str)>, errors: &mut Vec<ContentError>) {
        for (at, &one) in self.all.iter().enumerate() {
            if self.unsure.contains(&at) || one.says.changes.is_empty() {
                continue;
            }
            for name in &one.says.without {
                if !found.contains(&(at, name.as_str())) {
                    let message =
                        format!("`without`: no table it changes has an entry named `{name}`");
                    errors.push(problem(&one.file, message));
                }
            }
        }
    }
}

/// Whether the file `one` changes the table `table`: not when that one's file is not read, which is told with it.
/// Else why it may not.
fn may_change(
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

/// What a file says of each entry it names; `None`: it is taken away. What is only added has no name, so that any
/// number of files may.
fn parts(says: &LootFile) -> BTreeMap<&str, Option<&LootEntry>> {
    let gone = says.without.iter().map(|name| (name.as_str(), None));
    let entries = says.entries.iter();
    let named = entries.filter_map(|entry| Some((entry.name.as_deref()?, Some(entry))));
    // One that is taken away and said again is what is said: the last of a name is kept.
    gone.chain(named).collect()
}

fn names(entries: &[LootEntry]) -> impl Iterator<Item = &str> {
    entries.iter().filter_map(|entry| entry.name.as_deref())
}

/// A table that is being changed.
struct Changing<'a> {
    own: Vec<LootEntry>,
    /// What each file added, in the order they are made.
    added: Vec<Vec<LootEntry>>,
    /// The names that its entries have or had: what another file took away first is no mistake of a later one.
    names: BTreeSet<&'a str>,
}

impl<'a> Changing<'a> {
    fn new(says: &'a LootFile) -> Self {
        Self {
            own: says.entries.clone(),
            added: Vec::new(),
            names: names(&says.entries).collect(),
        }
    }

    /// Makes of it what the file `says`, the one at `at`: what it takes away that was there goes in `found`.
    fn change(&mut self, at: usize, says: &'a LootFile, found: &mut BTreeSet<(usize, &'a str)>) {
        if says.replaces.is_empty() {
            for name in &says.without {
                if self.names.contains(name.as_str()) {
                    found.insert((at, name.as_str()));
                }
                let stays = |entry: &LootEntry| entry.name.as_ref() != Some(name);
                self.own.retain(stays);
                for list in &mut self.added {
                    list.retain(stays);
                }
            }
            let mut new = Vec::new();
            for entry in &says.entries {
                match self.named(entry.name.as_deref()) {
                    Some(there) => *there = entry.clone(),
                    None => new.push(entry.clone()),
                }
            }
            self.added.push(new);
        } else {
            self.own.clone_from(&says.entries);
            self.added.clear();
        }
        self.names.extend(names(&says.entries));
    }

    /// The entry of this name, if there is one.
    fn named(&mut self, name: Option<&str>) -> Option<&mut LootEntry> {
        let name = name?;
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
