//! Every way the packs give to have something ([`Making`]), and what an update takes out of reach: a block lies in the
//! land, is broken for what it gives, makes recipes once it is placed, and so on from nothing to the last tool. Kept in
//! the report, so that an old one tells what could be had before ([`lost`]).
//!
//! Conditions are passed over (how often, where, with what in hand but for the tool a block requires): what can be had
//! once can be had. What scripts give is not known.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::BlockRegistry;
use serde::{Deserialize, Serialize};

use crate::blocks::{Drops, LoadedPacks, LootEntry, LootTool};
use crate::loot::PackLoot;
use crate::recipes::{Recipe, RecipeTable};
use crate::screens::SlotHolder;

/// How one has the things of the packs.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Making {
    /// Every item, by name.
    pub items: Vec<String>,
    pub ways: Vec<WayReport>,
    /// Whether a pack has scripts, which may give anything.
    pub scripted: bool,
}

/// One way to have something. What it takes and gives are items by their names, blocks that stand in the world
/// (`block pack:name`) and places that make recipes (`screen pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WayReport {
    /// In words, as it is told: ``recipe `mymod:tool` ``.
    pub by: String,
    /// One thing of each of these lists.
    pub takes: Vec<Vec<String>>,
    pub gives: Vec<String>,
}

/// Something that could be had and no longer can.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Lost {
    pub name: String,
    pub because: String,
    /// The items that are lost with it.
    pub with: Vec<String>,
}

fn block(name: &str) -> String {
    format!("block {name}")
}

fn screen(name: &str) -> String {
    format!("screen {name}")
}

/// The blocks of `registry` that the files of the land name, comments aside: `texts` are the game's `worldgen.ron` and
/// the packs' fragments. A block that only a disabled fragment lays counts too.
#[must_use]
pub fn land_blocks(texts: &[&str], registry: &BlockRegistry) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in texts.iter().flat_map(|text| text.lines()) {
        let line = line.split("//").next().unwrap_or_default();
        // A name alone, with its state, or among the words of a program.
        let of_name = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | ':');
        let words = line.split(|letter: char| !of_name(letter));
        found.extend(
            words
                .filter(|word| registry.type_of(word).is_some())
                .map(str::to_owned),
        );
    }
    found
}

impl Making {
    /// The ways of `loaded`, whose `recipes` and `loot` are read, where the land is made of `land`.
    #[must_use]
    pub fn of(
        loaded: &LoadedPacks,
        recipes: &RecipeTable,
        loot: &PackLoot,
        land: &BTreeSet<String>,
        scripted: bool,
    ) -> Self {
        let packs = Packs {
            loaded,
            recipes,
            loot,
        };
        let mut ways = Vec::new();
        ways.extend(land.iter().map(|name| WayReport {
            by: "the land".to_owned(),
            takes: Vec::new(),
            gives: vec![block(name)],
        }));
        packs.blocks(&mut ways);
        packs.fluids(&mut ways);
        packs.screens(&mut ways);
        packs.recipes(&mut ways);
        packs.tables(&mut ways);
        let items = loaded.items.iter().map(|(_, item)| item.name.clone());
        Self {
            items: items.collect(),
            ways,
            scripted,
        }
    }

    /// What can be had, each with its place in the order it comes in and the way it first comes by.
    fn had(&self) -> BTreeMap<&str, (usize, &WayReport)> {
        let mut had: BTreeMap<&str, (usize, &WayReport)> = BTreeMap::new();
        loop {
            let before = had.len();
            for way in &self.ways {
                if missing(way, &had).is_some() {
                    continue;
                }
                for name in &way.gives {
                    let order = had.len();
                    had.entry(name).or_insert((order, way));
                }
            }
            if had.len() == before {
                return had;
            }
        }
    }

    /// The items that no way gives, by name.
    #[must_use]
    pub fn not_had(&self) -> Vec<&str> {
        let had = self.had();
        let items = self.items.iter().map(String::as_str);
        items.filter(|item| !had.contains_key(item)).collect()
    }
}

/// The first thing that `way` asks of which nothing is `had`.
fn missing<'w, V>(way: &'w WayReport, had: &BTreeMap<&str, V>) -> Option<&'w [String]> {
    let mut takes = way.takes.iter();
    let none = |any: &&Vec<String>| !any.iter().any(|name| had.contains_key(name.as_str()));
    takes.find(none).map(Vec::as_slice)
}

/// What could be had of `old` and no longer can of `new`: the first thing of each chain, and the items that went with
/// it. Nothing where the ways of one are not known.
#[must_use]
pub fn lost(old: &Making, new: &Making) -> Vec<Lost> {
    if old.ways.is_empty() || new.ways.is_empty() {
        return Vec::new();
    }
    let (before, now) = (old.had(), new.had());
    let is_item: BTreeSet<&str> = old.items.iter().map(String::as_str).collect();
    let mut roots: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for &name in before.keys().filter(|name| !now.contains_key(*name)) {
        let root = root_of(name, &before, &now);
        let with = roots.entry(root).or_default();
        if name != root && is_item.contains(name) {
            with.push(name.to_owned());
        }
    }
    let still: BTreeSet<&str> = new.items.iter().map(String::as_str).collect();
    let mut found: Vec<(usize, Lost)> = (roots.into_iter())
        .filter_map(|(name, with)| {
            let &(order, way) = before.get(name)?;
            let because = if is_item.contains(name) && !still.contains(name) {
                "no pack has it any more".to_owned()
            } else {
                because(name, way, new, &now)
            };
            let name = name.to_owned();
            Some((
                order,
                Lost {
                    name,
                    because,
                    with,
                },
            ))
        })
        .collect();
    found.sort_by_key(|(order, _)| *order);
    found.into_iter().map(|(_, lost)| lost).collect()
}

/// What `name`, lost, was lost for: the way it came by is followed back as long as what it took is lost too.
fn root_of<'n>(
    name: &'n str,
    before: &BTreeMap<&'n str, (usize, &'n WayReport)>,
    now: &BTreeMap<&str, (usize, &WayReport)>,
) -> &'n str {
    let mut root = name;
    // What a way took was had before what it gave: the order only goes down.
    while let Some((_, way)) = before.get(root)
        && let Some(any) = missing(way, now)
    {
        let first = (any.iter())
            .filter_map(|name| before.get_key_value(name.as_str()))
            .min_by_key(|(_, (order, _))| *order);
        let Some((&first, _)) = first else {
            break;
        };
        root = first;
    }
    root
}

/// Why `name`, which came by `way`, no longer does.
fn because(
    name: &str,
    way: &WayReport,
    new: &Making,
    now: &BTreeMap<&str, (usize, &WayReport)>,
) -> String {
    let same = new.ways.iter().find(|one| {
        let gives = one.gives.iter().any(|given| given == name);
        one.by == way.by && gives
    });
    match same.and_then(|same| missing(same, now)) {
        Some(any) => format!(
            "{} asks for {}, which nothing gives",
            way.by,
            some(any, " or ")
        ),
        None => format!("it came by {}, which is gone", way.by),
    }
}

/// The items of `old` that could not be had, and can be in `new`.
#[must_use]
pub(super) fn now_had(old: &Making, new: &Making) -> Vec<String> {
    if old.ways.is_empty() {
        return Vec::new();
    }
    let now = new.had();
    let not = old.not_had().into_iter();
    not.filter(|item| now.contains_key(item))
        .map(str::to_owned)
        .collect()
}

/// The first of `names`, each as it is told, `between` them, and how many more there are.
pub(super) fn some(names: &[String], between: &str) -> String {
    const NAMED: usize = 12;
    let told = |name: &String| match name.split_once(' ') {
        Some((kind, name)) => format!("the {kind} `{name}`"),
        None => format!("`{name}`"),
    };
    let named: Vec<String> = names.iter().take(NAMED).map(told).collect();
    match names.len().saturating_sub(NAMED) {
        0 => named.join(between),
        more => format!("{}{between}{more} more", named.join(between)),
    }
}

struct Packs<'a> {
    loaded: &'a LoadedPacks,
    recipes: &'a RecipeTable,
    loot: &'a PackLoot,
}

impl Packs<'_> {
    fn name(&self, item: game_voxel::ItemTypeId) -> Option<String> {
        Some(self.loaded.items.get(item)?.name.clone())
    }

    /// Each block that an item places, that gives something as it goes, or that what is in hand makes another.
    fn blocks(&self, ways: &mut Vec<WayReport>) {
        for (_, item) in self.loaded.items.iter() {
            if let Some(places) = &item.places {
                ways.push(WayReport {
                    by: format!("placing `{}`", item.name),
                    takes: vec![vec![item.name.clone()]],
                    gives: vec![block(places)],
                });
            }
        }
        for def in self.loaded.registry.type_defs() {
            let gives = match self.loot.blocks.get(&def.name) {
                None | Some(Drops::Itself) => self.itself(&def.name).into_iter().collect(),
                Some(Drops::Nothing) => BTreeSet::new(),
                Some(Drops::Table(table)) => self.of_table(table, Some(&def.name)),
                Some(Drops::Entries(entries)) => self.of_entries(entries, Some(&def.name)),
            };
            if gives.is_empty() {
                continue;
            }
            let mut takes = vec![vec![block(&def.name)]];
            takes.extend(self.tools_for(&def.name));
            ways.push(WayReport {
                by: format!("breaking `{}`", def.name),
                takes,
                gives: gives.into_iter().collect(),
            });
        }
        for (name, table) in self.loaded.rules.responds.tables() {
            ways.push(WayReport {
                by: format!("what `{name}` answers"),
                takes: vec![vec![block(name)]],
                gives: self.of_table(table, Some(name)).into_iter().collect(),
            });
        }
        for (name, rules) in &self.loaded.rules.worked {
            for rule in rules {
                let mut gives = BTreeSet::new();
                gives.extend(rule.into.as_deref().map(block));
                gives.extend(rule.leaves.clone());
                let table = rule.gives.as_ref();
                gives.extend(
                    table
                        .into_iter()
                        .flat_map(|table| self.of_table(table, Some(name))),
                );
                if gives.is_empty() {
                    continue;
                }
                ways.push(WayReport {
                    by: format!("working `{name}`"),
                    takes: vec![vec![block(name)], self.tools(&rule.by)],
                    gives: gives.into_iter().collect(),
                });
            }
        }
    }

    /// The items without which `block`, broken, gives nothing; `None` when it asks for none.
    fn tools_for(&self, block: &str) -> Option<Vec<String>> {
        let registry = &self.loaded.registry;
        let id = registry.id_of(&registry.resolve_name(block)?)?;
        let mining = registry.mining(id).filter(|mining| mining.requires_tool)?;
        let class = mining.tool.as_deref()?;
        let items = self.loaded.items.iter();
        let tools = items.filter(|(_, item)| item.is_tool(class, mining.tier));
        Some(tools.map(|(_, item)| item.name.clone()).collect())
    }

    fn tools(&self, tool: &LootTool) -> Vec<String> {
        match tool {
            LootTool::Item(item) => vec![item.clone()],
            LootTool::Tag(tag) => {
                let items = self.loot.tags.items(tag);
                items.into_iter().flatten().map(str::to_owned).collect()
            }
            LootTool::Class(of) => {
                let items = self.loaded.items.iter();
                let tools = items.filter(|(_, item)| item.is_tool(&of.class, of.tier));
                tools.map(|(_, item)| item.name.clone()).collect()
            }
        }
    }

    fn itself(&self, block: &str) -> Option<String> {
        self.name(self.loaded.items.of_block(block)?)
    }

    /// What the table `first` may give, and the tables it gives from.
    fn of_table(&self, first: &str, block: Option<&str>) -> BTreeSet<String> {
        let table = self.loot.tables.get(first);
        table.map_or_else(BTreeSet::new, |table| {
            self.of_entries(&table.entries, block)
        })
    }

    /// What `entries` may give, whatever they ask; `block`: the one that goes.
    fn of_entries(&self, entries: &[LootEntry], block: Option<&str>) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        // Each table once: the loader lets none lead back to itself.
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut todo: Vec<&LootEntry> = entries.iter().collect();
        while let Some(entry) = todo.pop() {
            let choices = entry.one_of.iter();
            let choices = choices.map(|one| (&one.item, &one.table, one.itself));
            let own = (&entry.item, &entry.table, entry.itself);
            for (item, table, itself) in choices.chain([own]) {
                found.extend(item.clone());
                if itself {
                    found.extend(block.and_then(|block| self.itself(block)));
                }
                if let Some(table) = table
                    && seen.insert(table)
                    && let Some(table) = self.loot.tables.get(table)
                {
                    todo.extend(&table.entries);
                }
            }
        }
        found
    }

    /// What holds a fluid, filled and poured.
    fn fluids(&self, ways: &mut Vec<WayReport>) {
        for poured in self.recipes.worked().pours().iter() {
            for vessel in &poured.vessels {
                let (Some(full), Some(empty)) = (self.name(vessel.full), self.name(vessel.empty))
                else {
                    continue;
                };
                ways.push(WayReport {
                    by: format!("filling `{empty}`"),
                    takes: vec![vec![empty.clone()], vec![block(&poured.fluid)]],
                    gives: vec![full.clone()],
                });
                ways.push(WayReport {
                    by: format!("pouring `{full}`"),
                    takes: vec![vec![full]],
                    gives: vec![empty, block(&poured.fluid)],
                });
            }
        }
    }

    /// The screens that make recipes: those of blocks once one stands, the others at once.
    fn screens(&self, ways: &mut Vec<WayReport>) {
        let rules = &self.loaded.rules;
        let fuels: Vec<String> = (rules.fuels.iter())
            .map(|(item, _)| item.to_owned())
            .collect();
        for (name, shown) in self.loaded.screens.iter() {
            let mut makers = shown.slots.iter().filter(|group| !group.makes.is_empty());
            let Some(maker) = makers.next() else {
                continue;
            };
            let on = if maker.from == SlotHolder::Block {
                &rules.containers
            } else {
                &rules.opens
            };
            let blocks: Vec<&String> = (on.iter())
                .filter(|(_, screen)| screen.as_str() == name)
                .map(|(block, _)| block)
                .collect();
            if blocks.is_empty() && maker.from != SlotHolder::Block {
                ways.push(WayReport {
                    by: format!("the screen `{name}`"),
                    takes: Vec::new(),
                    gives: vec![screen(name)],
                });
            }
            for one in blocks {
                let mut takes = vec![vec![block(one)]];
                if rules
                    .works
                    .get(one)
                    .is_some_and(|works| works.fuel.is_some())
                {
                    takes.push(fuels.clone());
                }
                ways.push(WayReport {
                    by: format!("using `{one}`"),
                    takes,
                    gives: vec![screen(name)],
                });
            }
        }
    }

    fn recipes(&self, ways: &mut Vec<WayReport>) {
        for recipe in self.recipes.recipes() {
            let mut takes = vec![self.made_at(recipe)];
            for ingredient in &recipe.ingredients {
                let items = ingredient.items.iter();
                takes.push(items.filter_map(|&item| self.name(item)).collect());
            }
            let given = recipe.gives.iter().map(|&(item, _)| item);
            let left = recipe.ingredients.iter().filter_map(|one| one.leaves);
            let gives: BTreeSet<String> = (given.chain(left))
                .filter_map(|item| self.name(item))
                .collect();
            ways.push(WayReport {
                by: format!("recipe `{}`", recipe.name),
                takes,
                gives: gives.into_iter().collect(),
            });
        }
    }

    /// The screens that make `recipe`.
    fn made_at(&self, recipe: &Recipe) -> Vec<String> {
        let screens = self.loaded.screens.iter().filter(|(_, shown)| {
            shown.slots.iter().any(|group| {
                let kinds = self.recipes.kinds_of(group);
                recipe.at.iter().any(|kind| kinds.contains(kind)) && recipe.has_room_in(group)
            })
        });
        screens.map(|(name, _)| screen(name)).collect()
    }

    /// The tables that no block gives from: those of creatures, and of what scripts ask for.
    fn tables(&self, ways: &mut Vec<WayReport>) {
        let blocks = self.loot.blocks.values().filter_map(|drops| match drops {
            Drops::Table(table) => Some(table),
            Drops::Itself | Drops::Nothing | Drops::Entries(_) => None,
        });
        let rules = &self.loaded.rules;
        let worked = rules.worked.values().flatten();
        let worked = worked.filter_map(|rule| rule.gives.as_ref());
        let answered = rules.responds.tables().map(|(_, table)| table);
        let mut named: BTreeSet<&str> = (blocks.chain(worked).chain(answered))
            .map(String::as_str)
            .collect();
        let lists = self.loot.blocks.values().filter_map(|drops| match drops {
            Drops::Entries(entries) => Some(entries),
            Drops::Itself | Drops::Nothing | Drops::Table(_) => None,
        });
        let tables = self.loot.tables.values().map(|table| &table.entries);
        for entry in lists.chain(tables).flatten() {
            named.extend(entry.table.as_deref());
            named.extend(entry.one_of.iter().filter_map(|one| one.table.as_deref()));
        }
        for name in self.loot.tables.keys() {
            let gives = self.of_table(name, None);
            if !named.contains(name.as_str()) && !gives.is_empty() {
                ways.push(WayReport {
                    by: format!("the table `{name}`"),
                    takes: Vec::new(),
                    gives: gives.into_iter().collect(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
