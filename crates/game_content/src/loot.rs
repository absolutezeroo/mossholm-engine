//! What is given at random (ADR 0092). `loot/<name>.ron` ([`LootTable`]) is the table `pack:name`: a list
//! of entries that several blocks, a rule or another table give from. A block's own list is in its file
//! (`drops`, [`BlockDrops`]).
//!
//! The server's alone: neither in the content hash nor sent, since it tells what a client is not to
//! know. Read after the packs are loaded, so that every name is checked in one place ([`load_loot`]): the
//! items, tables, tags and states of the tables and of the blocks, and the tables that rules give from.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::blocks::{
    BlockDrops, Drops, Gives, LoadedPacks, LootEntry, LootTool, LootWhen, MAX_LOOT_ITEMS,
    loot_problems,
};
use crate::gauges::may_name;
use crate::items::ItemTags;
use crate::worldgen::WorldgenSettings;
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

#[cfg(test)]
mod tests;

/// The most tables a set of packs may have.
pub const MAX_LOOT_TABLES: usize = 4_096;
/// The most bytes one table's file may have, checked before it is parsed.
pub const MAX_LOOT_FILE_BYTES: usize = 64 * 1024;
/// How deep tables name tables, the first one counted.
pub const MAX_LOOT_DEPTH: usize = 4;

/// Contents of a `loot/<name>.ron` file: a table that blocks, rules and other tables give from.
///
/// ```ron
/// // content/mymod/loot/pods.ron: a seed one time in twenty, and the block itself to who cuts it
/// (entries: [
///     (itself: true, when: (tool: "#mymod:cutters"), last: true),
///     (item: "mymod:seed", chance: 50),
/// ])
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootTable {
    /// What it gives: each entry is read in this order, and gives or not by itself.
    pub entries: Vec<LootEntry>,
}

/// What the blocks of a set of packs give, and the tables they share.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackLoot {
    /// The blocks whose file has a `drops`, by type name; any other gives itself.
    pub blocks: BTreeMap<String, Drops>,
    /// By name, `pack:name`.
    pub tables: BTreeMap<String, LootTable>,
    /// The tags that the entries name.
    pub tags: ItemTags,
}

/// One pack's `loot/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct LootSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Every table of `packs`, whose other files are `loaded` and whose tags of items are `tags`, with what
/// their blocks give. Every error is collected.
pub fn load_loot<S: AsRef<str>>(
    packs: &[LootSource<'_, S>],
    loaded: &LoadedPacks,
    tags: ItemTags,
) -> Result<PackLoot, LoadError> {
    let mut errors = Vec::new();
    let mut tables: BTreeMap<String, LootTable> = BTreeMap::new();
    let mut files: BTreeMap<String, (String, &PackManifest)> = BTreeMap::new();
    // Tables whose file is there but is not read: what names them is not at fault.
    let mut broken: BTreeSet<String> = BTreeSet::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/loot/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match read(&file, text) {
                Ok(table) => {
                    let found = loot_problems(&table.entries).into_iter();
                    errors.extend(found.map(|message| problem(&file, message)));
                    files.insert(name.clone(), (file, pack.manifest));
                    tables.insert(name, table);
                }
                Err(error) => {
                    errors.push(error);
                    broken.insert(name);
                }
            }
        }
    }
    if tables.len() + broken.len() > MAX_LOOT_TABLES {
        let count = tables.len() + broken.len();
        let message = format!("{count} tables, at most {MAX_LOOT_TABLES}");
        return Err(LoadError::Invalid(vec![problem("loot", message)]));
    }

    let names = Names {
        loaded,
        tags: &tags,
        tables: &tables,
        broken: &broken,
        states: states_of(loaded),
    };
    for (name, (file, pack)) in &files {
        let entries = tables.get(name).map_or(&[][..], |table| &table.entries);
        let found = names.entry_problems(pack, entries, None).into_iter();
        errors.extend(found.map(|message| problem(file, message)));
    }
    let most = most_of_tables(&tables);
    for (name, (file, _)) in &files {
        let message = match most.get(name.as_str()) {
            None => format!(
                "it names tables more than {MAX_LOOT_DEPTH} deep, or one that leads back to it"
            ),
            Some(&most) if most > MAX_LOOT_ITEMS => too_many(most),
            Some(_) => continue,
        };
        errors.push(problem(file, message));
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
            tags,
        })
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The biomes that entries of `loot` name and that none of `lands` has: `lands` are the generation of the
/// game and what the packs make of it, since a pack may take a biome out.
pub fn unknown_biomes(loot: &PackLoot, lands: &[&WorldgenSettings]) -> Vec<ContentError> {
    let mut known: BTreeSet<&str> = BTreeSet::new();
    for land in lands {
        known.extend(land.biomes.iter().map(|biome| biome.name.as_str()));
        let caves = land.caves.iter().flat_map(|caves| &caves.biomes);
        known.extend(caves.map(|biome| biome.name.as_str()));
    }
    let of_tables = (loot.tables.iter()).map(|(name, table)| ("table", name, &table.entries));
    let of_blocks = loot.blocks.iter().filter_map(|(name, drops)| match drops {
        Drops::Entries(entries) => Some(("block", name, entries)),
        Drops::Itself | Drops::Nothing | Drops::Table(_) => None,
    });
    let named = of_tables
        .chain(of_blocks)
        .flat_map(|(what, name, entries)| {
            let whens = entries.iter().flat_map(LootEntry::whens);
            let biomes = whens.flat_map(|when| &when.biomes);
            biomes.map(move |biome| (format!("{what} `{name}`"), biome))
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
    tables: &'a BTreeMap<String, LootTable>,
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
                found.extend(most.filter(|&most| most > MAX_LOOT_ITEMS).map(too_many));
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
        let known = self.tables.contains_key(table) || self.broken.contains(table);
        (!known).then(|| format!("no loaded pack has the table `{table}`"))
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
                let mut tools =
                    (self.loaded.items.iter()).filter_map(|(_, item)| item.tool.as_ref());
                let known = tools.any(|tool| tool.class == of.class && tool.tier >= of.tier);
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
            Some(table) => *most.get(table)?,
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

fn read(file: &str, text: &str) -> Result<LootTable, ContentError> {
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
