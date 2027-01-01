//! What is given at random (ADR 0092). `crafting/loot/<name>.ron` ([`LootTable`]) is the table `pack:name`: a list
//! of entries that several blocks, a rule or another table give from. A block's own list is in its file
//! (`drops`, [`BlockDrops`]). A file may instead say what the tables of other packs give (the module `changes`): what is
//! loaded is the tables once changed. `tags/loot/<name>.ron` ([`LootTagFile`]) declares a group of tables, for these files to
//! aim at (the module `groups`).
//!
//! The server's alone: neither in the content hash nor sent, since it tells what a client is not to
//! know. Read after the packs are loaded, so that every name is checked in one place ([`load_loot`]): the
//! items, tables, tags and states of the tables and of the blocks, and the tables that rules give from.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::blocks::{
    BlockDrops, Drops, Gives, LoadedPacks, LootEntry, LootTool, LootWhen, MAX_LOOT_ENTRIES,
    MAX_LOOT_ITEMS, loot_problems,
};
use crate::gauges::may_name;
use crate::items::ItemTags;
use crate::pack::{PackManifest, pack_set};
use crate::worldgen::{WorldgenSettings, biomes_of};
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

mod changes;
mod groups;
#[cfg(test)]
mod tests;

use changes::{Made, Needs};

/// The most tables a set of packs may have.
pub const MAX_LOOT_TABLES: usize = 4_096;
/// The most bytes one table's file may have, checked before it is parsed.
pub const MAX_LOOT_FILE_BYTES: usize = 64 * 1024;
/// How deep tables name tables, the first one counted.
pub const MAX_LOOT_DEPTH: usize = 4;
/// The most bytes the name of an entry may have.
pub const MAX_LOOT_NAME_BYTES: usize = 32;
/// The most files that change one table.
pub const MAX_LOOT_CHANGES: usize = 64;
/// The most entries one table has once it is changed.
pub const MAX_LOOT_CHANGED_ENTRIES: usize = 256;

/// Contents of a `crafting/loot/<name>.ron` file: a table that blocks, rules and other tables give from.
///
/// ```ron
/// // content/mymod/crafting/loot/pods.ron: a seed one time in twenty, and the block itself to who cuts it
/// (entries: [
///     (itself: true, when: (tool: "#mymod:cutters"), last: true),
///     (name: "seed", item: "mymod:seed", chance: 50),
/// ])
/// ```
///
/// or what it changes of the tables of the packs that this one depends on, and then it is no table itself:
///
/// ```ron
/// // content/other/crafting/loot/more_pods.ron: a gem now and then, and seeds twice as often
/// (
///     changes: ["mymod:pods"],
///     entries: [(item: "other:gem", chance: 10)],
///     instead: [(name: "seed", item: "mymod:seed", chance: 100)],
/// )
/// ```
///
/// or of every table of a group, those of packs that it knows nothing of too:
///
/// ```ron
/// // content/other/crafting/loot/teeth.ron: a tooth now and then of any animal
/// (changes: ["#mymod:animals"], entries: [(item: "other:tooth", chance: 50)])
/// ```
///
/// Several files may add to one table, and all of it holds. Two that say one thing of it otherwise (an entry of the
/// same name, or the whole table for one of them), or that both add an entry with a `last`, are refused, unless the
/// pack of one depends on the pack of the other, which then comes first. The order in which packs load decides
/// nothing. At most 64 files change one table, and it has at most 256 entries once they have.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootFile {
    /// What it gives: each entry is read in this order, and gives or not by itself. A table has one at least. With
    /// `changes`, what is added to each of the tables, read before their own entries, so that none of their `last`
    /// hides it: a `name` that one of them has already is refused, unless `without` takes that one away. In a table of
    /// a pack that this one does not depend on, reached by its group, it is added all the same, without its `name`.
    /// With `replaces`, all that the tables give from then on.
    #[serde(default)]
    pub entries: Vec<LootEntry>,
    /// Tables whose entries this file changes, `pack:name`, of packs that this one depends on directly, 64 at most:
    /// `without` goes first, then `instead`, then `entries`. Or `"#pack:name"`, every table of that group, whatever pack
    /// it is of, this one's own too. When a file adds an entry with a `last`, all that it adds
    /// is read after what the files without one add: that `last` stops the table's own entries, and never these.
    #[serde(default)]
    pub changes: Vec<String>,
    /// With `changes`, entries that take the place of the one of their `name`, which each must have, in those of the
    /// tables that have it. One that none of them has is refused.
    #[serde(default)]
    pub instead: Vec<LootEntry>,
    /// With `changes`, the names of the entries it takes away, from those of the tables that have them. One that none
    /// of them has is refused. An entry without a `name` is only taken away by `replaces`, with all the others.
    #[serde(default)]
    pub without: Vec<String>,
    /// Tables that give what this file says in place of what they gave, `pack:name`, of packs that this one depends
    /// on directly, 64 at most, or `"#pack:name"` for every table of a group. Without `entries`, they give nothing.
    /// What gives from them needs no change. A file has `changes` or `replaces`, not both.
    #[serde(default)]
    pub replaces: Vec<String>,
    /// The groups that this table is of, `pack:name`, files of `tags/loot/` of this pack or of one it depends on: what
    /// changes a group then changes it. With `changes`, the groups that the tables named there join; those are then
    /// named one by one. A file that `replaces` has none.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Contents of a `tags/loot/<name>.ron` file: the group `pack:name` of loot tables, which each joins from its own file,
/// `tags: ["pack:name"]`, or by the `tags` of a file that `changes` it. A file that changes or replaces tables names the
/// group `"#pack:name"`, and a script lists them with `loot.in_group`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootTagFile {
    /// What its tables have in common, for whoever reads the pack.
    #[serde(default)]
    pub description: String,
}

impl LootFile {
    /// Whether it says what the tables of other packs give, and is none itself.
    fn is_of_others(&self) -> bool {
        !self.changes.is_empty() || !self.replaces.is_empty()
    }
}

/// A table as blocks give from it, once every pack has changed it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LootTable {
    /// Each is read in this order, and gives or not by itself.
    pub entries: Vec<LootEntry>,
}

/// What the blocks of a set of packs give, and the tables they share.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackLoot {
    /// The blocks whose file has a `drops`, by type name; any other gives itself.
    pub blocks: BTreeMap<String, Drops>,
    /// By name, `pack:name`.
    pub tables: BTreeMap<String, LootTable>,
    /// The files that changed each table, for those that other packs changed.
    pub changed: BTreeMap<String, Vec<String>>,
    /// The tables of each group, both by name.
    pub groups: BTreeMap<String, BTreeSet<String>>,
    /// The tags that the entries name.
    pub tags: ItemTags,
}

/// One pack's `crafting/loot/` and `tags/loot/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct LootSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
    /// Those of `tags/loot/`.
    pub tags: &'a [(S, S)],
}

/// One file as it was read.
struct Written<'a> {
    file: String,
    pack: &'a PackManifest,
    says: LootFile,
}

/// Every table of `packs`, whose other files are `loaded` and whose tags of items are `tags`, with what
/// their blocks give. Every error is collected.
pub fn load_loot<S: AsRef<str>>(
    packs: &[LootSource<'_, S>],
    loaded: &LoadedPacks,
    tags: ItemTags,
) -> Result<PackLoot, LoadError> {
    let mut errors = Vec::new();
    let (written, broken) = read_files(packs, &mut errors);
    if written.len() + broken.len() > MAX_LOOT_TABLES {
        let count = written.len() + broken.len();
        let message = format!("{count} tables, at most {MAX_LOOT_TABLES}");
        return Err(LoadError::Invalid(vec![problem("loot", message)]));
    }
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let needs: Needs<'_> = (manifests.iter())
        .map(|manifest| manifest.id.as_str())
        .map(|id| (id, pack_set(&manifests, [id])))
        .collect();
    let groups = groups::read(packs, &written, &broken, &mut errors);
    let Made { tables, changed } =
        changes::all_made(&written, &broken, &groups, &needs, &mut errors);

    let names = Names {
        loaded,
        tags: &tags,
        written: &written,
        tables: &tables,
        changed: &changed,
        broken: &broken,
        states: states_of(loaded),
    };
    // Each file by itself: what it names is held against what its own pack needs.
    for one in written.values() {
        let found = names
            .entry_problems(one.pack, &one.says.entries, None)
            .into_iter();
        errors.extend(found.map(|message| problem(&one.file, message)));
        let found = names
            .entry_problems(one.pack, &one.says.instead, None)
            .into_iter();
        errors.extend(found.map(|message| problem(&one.file, format!("`instead`: {message}"))));
    }
    // The tables as they are once changed: a file that is sound alone may close a circle.
    let most = most_of_tables(&tables);
    for name in tables.keys() {
        let message = match most.get(name.as_str()) {
            None => format!(
                "it names tables more than {MAX_LOOT_DEPTH} deep, or one that leads back to it"
            ),
            Some(&most) if most > MAX_LOOT_ITEMS => too_many(most),
            Some(_) => continue,
        };
        let Some(one) = written.get(name) else {
            continue;
        };
        let by = names.changed_by([name.as_str()]);
        errors.push(problem(&one.file, message + &by));
    }
    for (block, drops) in &loaded.drops {
        let found = names.block_problems(block, drops, &most).into_iter();
        errors.extend(found.map(|message| problem(&drops.at, message)));
    }
    let of_worked = loaded.rules.worked.iter().flat_map(|(block, rules)| {
        let tables = rules.iter().filter_map(|rule| rule.gives.as_ref());
        tables.map(move |table| (block, table))
    });
    for (block, table) in loaded.rules.responds.tables().chain(of_worked) {
        let at = format!("block `{block}`");
        let found = loaded
            .manifest(pack_of(block))
            .map(|pack| names.table_problem(pack, table));
        errors.extend(found.flatten().map(|message| problem(&at, message)));
    }
    if errors.is_empty() {
        let blocks = loaded.drops.iter();
        let blocks = blocks.map(|(block, drops)| (block.clone(), drops.gives.clone()));
        Ok(PackLoot {
            blocks: blocks.collect(),
            tables,
            changed,
            groups,
            tags,
        })
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The files of `packs` by `pack:name`, and the names of those that are not read: what names one is not at fault.
fn read_files<'a, S: AsRef<str>>(
    packs: &[LootSource<'a, S>],
    errors: &mut Vec<ContentError>,
) -> (BTreeMap<String, Written<'a>>, BTreeSet<String>) {
    let mut written = BTreeMap::new();
    let mut broken = BTreeSet::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/crafting/loot/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match read(&file, text) {
                Ok(says) => {
                    let found = file_problems(&says).into_iter();
                    errors.extend(found.map(|message| problem(&file, message)));
                    let pack = pack.manifest;
                    written.insert(name, Written { file, pack, says });
                }
                Err(error) => {
                    errors.push(error);
                    broken.insert(name);
                }
            }
        }
    }
    (written, broken)
}

/// The biomes that entries of `loot` name and that none of `lands` has: `lands` are the generation of the
/// game and what the packs make of it, since a pack may take a biome out.
pub fn unknown_biomes(loot: &PackLoot, lands: &[&WorldgenSettings]) -> Vec<ContentError> {
    let known = biomes_of(lands);
    let of_tables = loot.tables.iter().map(|(name, table)| {
        let by = (loot.changed.get(name)).map_or(String::new(), |files| {
            format!(", changed by {}", files.join(", "))
        });
        (format!("table `{name}`{by}"), &table.entries)
    });
    let of_blocks = loot.blocks.iter().filter_map(|(name, drops)| match drops {
        Drops::Entries(entries) => Some((format!("block `{name}`"), entries)),
        Drops::Itself | Drops::Nothing | Drops::Table(_) => None,
    });
    let named = of_tables.chain(of_blocks).flat_map(|(at, entries)| {
        let whens = entries.iter().flat_map(LootEntry::whens);
        let biomes = whens.flat_map(|when| &when.biomes);
        biomes.map(move |biome| (at.clone(), biome))
    });
    named
        .filter(|(_, biome)| !known.contains(biome.as_str()))
        .map(|(at, biome)| {
            let message = format!("biome `{biome}`: the land has none of this name");
            problem(&at, message)
        })
        .collect()
}

/// What the names of entries are looked for in.
struct Names<'a> {
    loaded: &'a LoadedPacks,
    tags: &'a ItemTags,
    written: &'a BTreeMap<String, Written<'a>>,
    /// Once changed, and the files that changed them.
    tables: &'a BTreeMap<String, LootTable>,
    changed: &'a BTreeMap<String, Vec<String>>,
    broken: &'a BTreeSet<String>,
    /// The values that the blocks have, by property.
    states: BTreeMap<String, BTreeSet<String>>,
}

impl Names<'_> {
    /// What is wrong with the `drops` of `block`; `most`: how many items each table gives at most.
    fn block_problems(
        &self,
        block: &str,
        drops: &BlockDrops,
        most: &BTreeMap<&str, u32>,
    ) -> Vec<String> {
        let Some(pack) = self.loaded.manifest(pack_of(block)) else {
            return Vec::new();
        };
        match &drops.gives {
            Drops::Nothing => Vec::new(),
            Drops::Itself => self.itself_problem(block).into_iter().collect(),
            Drops::Table(table) => self.table_problem(pack, table).into_iter().collect(),
            Drops::Entries(entries) => {
                let mut found = self.entry_problems(pack, entries, Some(block));
                let most = most_items(entries, self.tables, most);
                let most = most.filter(|&most| most > MAX_LOOT_ITEMS);
                found
                    .extend(most.map(|most| too_many(most) + &self.changed_by(tables_of(entries))));
                found
            }
        }
    }

    /// What is wrong with the names of `entries`, of `pack`: those of `block`'s own list, or a table's.
    fn entry_problems(
        &self,
        pack: &PackManifest,
        entries: &[LootEntry],
        block: Option<&str>,
    ) -> Vec<String> {
        let mut found = Vec::new();
        for (at, entry) in entries.iter().enumerate() {
            let wrong = self.given_problems(pack, entry.gives(), block).into_iter();
            found.extend(wrong.map(|message| format!("entry {}: {message}", at + 1)));
            for (choice, one) in entry.one_of.iter().enumerate() {
                let wrong = self.given_problems(pack, one.gives(), block).into_iter();
                found.extend(
                    wrong.map(|message| {
                        format!("entry {}: choice {}: {message}", at + 1, choice + 1)
                    }),
                );
            }
        }
        found
    }

    /// What is wrong with the names of one thing given, an entry or a choice.
    fn given_problems(
        &self,
        pack: &PackManifest,
        gives: Gives<'_>,
        block: Option<&str>,
    ) -> Vec<String> {
        let mut wrong: Vec<String> = Vec::new();
        let item = gives.item;
        wrong.extend(item.and_then(|item| self.item_problem(pack, item)));
        let table = gives.table;
        wrong.extend(table.and_then(|table| self.table_problem(pack, table)));
        let own = block.filter(|_| gives.itself);
        wrong.extend(own.and_then(|block| self.itself_problem(block)));
        for when in gives.when.into_iter().flat_map(LootWhen::every) {
            let tool = when.tool.as_ref();
            wrong.extend(tool.and_then(|tool| self.tool_problem(pack, tool)));
            for (property, accepted) in &when.state {
                let values = accepted.0.iter();
                wrong.extend(values.filter_map(|value| self.state_problem(block, property, value)));
            }
        }
        wrong
    }

    fn itself_problem(&self, block: &str) -> Option<String> {
        let item = self.loaded.items.of_block(block);
        item.is_none()
            .then(|| "`itself`: no item places this block".to_owned())
    }

    fn item_problem(&self, pack: &PackManifest, item: &str) -> Option<String> {
        if let Err(message) = may_name(pack, "item", item) {
            return Some(message);
        }
        let known = self.loaded.items.id_of(item).is_some();
        (!known).then(|| format!("no loaded pack has the item `{item}`"))
    }

    fn table_problem(&self, pack: &PackManifest, table: &str) -> Option<String> {
        if let Err(message) = may_name(pack, "table", table) {
            return Some(message);
        }
        if self.tables.contains_key(table) || self.broken.contains(table) {
            None
        } else if self.written.contains_key(table) {
            Some(format!(
                "`{table}` is no table: its file says what those of other packs give"
            ))
        } else {
            Some(format!("no loaded pack has the table `{table}`"))
        }
    }

    /// The files that changed the tables `first`, or those they give from: what is wrong of them may be of any of
    /// these. Empty when no pack did.
    fn changed_by<'t>(&'t self, first: impl IntoIterator<Item = &'t str>) -> String {
        if self.changed.is_empty() {
            return String::new();
        }
        let mut todo: Vec<&str> = first.into_iter().collect();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut files: BTreeSet<&str> = BTreeSet::new();
        while let Some(name) = todo.pop() {
            if !seen.insert(name) {
                continue;
            }
            let by = self.changed.get(name).into_iter().flatten();
            files.extend(by.map(String::as_str));
            if let Some(table) = self.tables.get(name) {
                todo.extend(tables_of(&table.entries));
            }
        }
        if files.is_empty() {
            return String::new();
        }
        let files: Vec<&str> = files.into_iter().collect();
        format!(" (what it gives is changed by {})", files.join(", "))
    }

    fn tool_problem(&self, pack: &PackManifest, tool: &LootTool) -> Option<String> {
        match tool {
            LootTool::Item(item) => self.item_problem(pack, item),
            LootTool::Tag(tag) => may_name(pack, "tag", tag).err().or_else(|| {
                let known = self.tags.items(tag).is_some();
                (!known).then(|| format!("no loaded pack has the tag `{tag}` of items"))
            }),
            LootTool::Class(of) => {
                if let Err(message) = may_name(pack, "class of tools", &of.class) {
                    return Some(message);
                }
                let mut items = self.loaded.items.iter();
                let known = items.any(|(_, item)| item.is_tool(&of.class, of.tier));
                (!known).then(|| {
                    let (class, tier) = (&of.class, of.tier);
                    format!("no item is a tool `{class}` of tier {tier} or more")
                })
            }
        }
    }

    /// Of `block`, or of any block for a table.
    fn state_problem(&self, block: Option<&str>, property: &str, value: &str) -> Option<String> {
        let Some(block) = block else {
            let known = (self.states.get(property)).is_some_and(|values| values.contains(value));
            return (!known).then(|| format!("no block has a property `{property}` of `{value}`"));
        };
        let registry = &self.loaded.registry;
        let of = registry.type_of(block)?;
        let mut properties = registry.properties(of).iter();
        let Some(known) = properties.find(|known| known.name == property) else {
            return Some(format!("the block has no property `{property}`"));
        };
        (!known.values.iter().any(|known| known == value))
            .then(|| format!("`{value}` is not a value of `{property}`"))
    }
}

/// What is wrong with a file on its own.
fn file_problems(says: &LootFile) -> Vec<String> {
    let LootFile {
        entries,
        changes,
        instead,
        without,
        replaces,
        tags,
    } = says;
    let mut found = Vec::new();
    if !entries.is_empty() {
        found.extend(loot_problems(entries));
    } else if !says.is_of_others() {
        found.push("no `entries`: it gives nothing".to_owned());
    } else if replaces.is_empty() && instead.is_empty() && without.is_empty() && tags.is_empty() {
        found.push(
            "`changes`: it says nothing, neither `entries`, `instead`, `without` nor `tags`"
                .to_owned(),
        );
    }
    if !instead.is_empty() {
        let wrong = loot_problems(instead).into_iter();
        found.extend(wrong.map(|message| format!("`instead`: {message}")));
        if changes.is_empty() {
            found.push(
                "`instead` is for the tables that it `changes`, and it names none".to_owned(),
            );
        }
    }
    if !changes.is_empty() && !replaces.is_empty() {
        found.push("it `changes` tables or `replaces` some: one of the two".to_owned());
    }
    if !without.is_empty() && changes.is_empty() {
        found.push("`without` is for the tables that it `changes`, and it names none".to_owned());
    }
    if !tags.is_empty() {
        if !replaces.is_empty() {
            found.push("`tags` is for a table, or for those that it `changes`".to_owned());
        } else if changes.iter().any(|name| name.starts_with('#')) {
            found.push("`tags`: the tables that join a group are named one by one".to_owned());
        }
    }
    for (field, names) in [
        ("changes", changes),
        ("without", without),
        ("replaces", replaces),
        ("tags", tags),
    ] {
        if names.len() > MAX_LOOT_ENTRIES {
            let count = names.len();
            found.push(format!(
                "`{field}`: {count} names, at most {MAX_LOOT_ENTRIES}"
            ));
        }
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for name in names {
            if !seen.insert(name) {
                found.push(format!("`{field}` names `{name}` twice"));
            }
        }
    }
    let added = (1..).zip(entries).map(|(at, entry)| ("", at, entry));
    let instead = (1..).zip(instead);
    let instead = instead.map(|(at, entry)| ("`instead`: ", at, entry));
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (field, at, entry) in added.chain(instead) {
        let Some(name) = entry.name.as_deref() else {
            if !field.is_empty() {
                found.push(format!(
                    "{field}entry {at}: it has no `name`, that of the entry whose place it takes"
                ));
            }
            continue;
        };
        let letters = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
        if !(1..=MAX_LOOT_NAME_BYTES).contains(&name.len()) || !name.bytes().all(letters) {
            found.push(format!(
                "{field}entry {at}: the name `{name}` is not 1 to {MAX_LOOT_NAME_BYTES} of `[a-z0-9_]`"
            ));
        }
        if !seen.insert(name) {
            found.push(format!("{field}entry {at}: another is named `{name}` too"));
        }
        if !field.is_empty() && without.iter().any(|gone| gone == name) {
            found.push(format!("{field}entry {at}: `without` takes `{name}` away"));
        }
    }
    found
}

/// The tables that `entries` give from, those of their choices too.
fn tables_of(entries: &[LootEntry]) -> impl Iterator<Item = &str> {
    entries.iter().flat_map(|entry| {
        let choices = entry.one_of.iter();
        let choices = choices.filter_map(|choice| choice.table.as_deref());
        entry.table.as_deref().into_iter().chain(choices)
    })
}

/// The values that the blocks of `loaded` have, by property.
fn states_of(loaded: &LoadedPacks) -> BTreeMap<String, BTreeSet<String>> {
    let mut states: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for def in loaded.registry.type_defs() {
        for property in &def.properties {
            let values = states.entry(property.name.clone()).or_default();
            values.extend(property.values.iter().cloned());
        }
    }
    states
}

/// How many items each table gives at most. One that is not here names tables too deep, or one that leads
/// back to it.
fn most_of_tables(tables: &BTreeMap<String, LootTable>) -> BTreeMap<&str, u32> {
    // One round for each level: a table is known once those it names are.
    let mut most: BTreeMap<&str, u32> = BTreeMap::new();
    for _ in 0..MAX_LOOT_DEPTH {
        let known = tables.iter().filter_map(|(name, table)| {
            Some((name.as_str(), most_items(&table.entries, tables, &most)?))
        });
        most = known.collect();
    }
    most
}

/// How many items `entries` give at most, `most` being what the tables do; `None` when one of `tables` it
/// names is not in it.
fn most_items(
    entries: &[LootEntry],
    tables: &BTreeMap<String, LootTable>,
    most: &BTreeMap<&str, u32>,
) -> Option<u32> {
    let of = |gives: Gives<'_>| {
        let each = match gives.table {
            // One that is not there is told where it is named.
            Some(table) if !tables.contains_key(table) => 0,
            // Reading one that gives nothing is work all the same: as if it gave one.
            Some(table) => (*most.get(table)?).max(1),
            None => 1,
        };
        Some(each.saturating_mul(u32::from(gives.count.most)))
    };
    let mut all = 0u32;
    for entry in entries {
        let each = if entry.one_of.is_empty() {
            of(entry.gives())?
        } else {
            // Of the choices, the one that gives the most, as often as they are drawn.
            let mut each = 0u32;
            for choice in &entry.one_of {
                each = each.max(of(choice.gives())?);
            }
            each.saturating_mul(u32::from(entry.count.most))
        };
        all = all.saturating_add(each);
    }
    Some(all)
}

fn too_many(most: u32) -> String {
    format!("it may give {most} items, at most {MAX_LOOT_ITEMS}")
}

/// The pack of `name`, `pack:name`.
fn pack_of(name: &str) -> &str {
    name.split_once(':').map_or("", |(pack, _)| pack)
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Loot {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str) -> Result<LootFile, ContentError> {
    if text.len() > MAX_LOOT_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_LOOT_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: the file writes `item: "ns:a"`, not `Some("ns:a")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}
