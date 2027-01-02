//! Reads the item files of a set of packs and makes the block items, every error collected.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use game_voxel::mining::{MAX_TOOL_CLASSES, Tool};
use game_voxel::motion::LyingMotion;
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::{
    AtEnd, ConsumedItems, ConsumedRules, CooldownRules, DEFAULT_STACK, DrawnRules, Durability,
    FuelItems, FuelRules, HeldItems, HeldRules, HolderItems, Holds, ItemChanges, ItemError,
    ItemJoins, ItemSections, ItemType, LyingItems, LyingRules, MAX_ITEM_FILE_BYTES, MAX_MENDS,
    MAX_USE_COST, Mend, Placing, PouringItems, PoursRules, StrikesRules, StrikingItems,
    ThrownItems, ThrowsRules, UseCosts, WornRules, changes::ITEM_FILES, check,
    holders::HolderRules, places::PlacesSection, sections::SaidSections,
};
use crate::block_names::TaggedBlocks;
use crate::changed_files::{ChangeSource, Changed, Own, changed};
use crate::checks::named_files;
use crate::gauges::may_name;
use crate::{ContentError, pack::PackManifest, parse_ron_with};

/// One pack's items as the loader has them.
pub(crate) struct ItemPack<'a, S> {
    /// Its folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    pub blocks: Vec<ItemBlock<'a>>,
    /// `items/`: `(file name, contents)`.
    pub item_files: &'a [(S, S)],
    /// `item_changes/`, the same way.
    pub item_changes: &'a [(S, S)],
}

/// What the items ask of a block of the pack.
pub(crate) struct ItemBlock<'a> {
    pub name: &'a str,
    /// Whether it makes an item of its own name, which places it.
    pub makes_item: bool,
}

/// `items/<name>.ron`: each section optional.
///
/// ```ron
/// // content/mymod/items/pick.ron: the item `mymod:pick`
/// (durability: (max: 60), tool: (class: "mymod:pick", tier: 1, speed: 200))
/// ```
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    /// The most one stack holds, up to 999 (99); 1 for an item that wears.
    #[serde(default)]
    stack: Option<Most>,
    /// How much it may be used before it is worn out; left out, it never wears.
    #[serde(default)]
    durability: Option<Durability>,
    /// The block it places: its full name, or `(block: "pack:name", ..)` with what the item asks for that.
    #[serde(default)]
    places: Option<PlacesSection>,
    /// The tool it is: one class, or a list of 1 to 8 of them, `[(class: ..), (class: ..)]`, each once. The arm shows
    /// the clip of the first that has one, whatever is mined.
    #[serde(default)]
    tool: Option<ToolSections>,
    /// What consuming it does. Its use is then held for that long; one that also places a block is only
    /// consumed when no block is aimed at.
    #[serde(default)]
    consumed: Option<ConsumedRules>,
    /// What its player waits for after a use of it, consumed or told to the scripts, before the next.
    #[serde(default)]
    cooldown: Option<CooldownRules>,
    /// How its player strikes others with it, by the button that breaks: a weapon. Without this, as with a bare hand.
    #[serde(default)]
    strikes: Option<StrikesRules>,
    /// Its use is held to gather power and does something as it is let go: `throws`, or what scripts make of it.
    #[serde(default)]
    drawn: Option<DrawnRules>,
    /// What flies from the hand by its use.
    #[serde(default)]
    throws: Option<ThrowsRules>,
    /// What it is while it flies, `pack:name`, a file of `projectiles/`: thrown itself, or taken by what `throws`.
    #[serde(default)]
    projectile: Option<String>,
    /// The stacks one of it holds, as a container does, and what goes in. It stacks to 1.
    #[serde(default)]
    holds: Option<HoldsSection>,
    /// What it does for whoever has it in hand.
    #[serde(default)]
    held: Option<HeldRules>,
    /// Where it is worn, and what it does for whoever wears it.
    #[serde(default)]
    worn: Option<WornRules>,
    /// What becomes of its stacks when they lie in the world.
    #[serde(default)]
    lies: Option<LyingRules>,
    /// How long one of it burns in a block that `works`.
    #[serde(default)]
    fuel: Option<FuelRules>,
    /// The fluid it holds, poured by its use.
    #[serde(default)]
    pours: Option<PoursRules>,
    /// Whether whoever holds it breaks no block in a mode where they go at once (`breaks_at_once`): a weapon,
    /// which would tear down what is behind what it strikes.
    #[serde(default)]
    spares_blocks: bool,
    /// The groups of items it is in (`pack:name`, a file of `tags/items/`, or of `tags/blocks/` for a tag
    /// that holds both). An item that places a block is in the tags of that block without saying so.
    #[serde(default)]
    tags: Vec<String>,
}

impl ItemFile {
    /// The sections it says, by the names they have in the file. Taken apart without `..`: a field more does not
    /// compile until it is named here, and whoever checks packs is then told of it.
    fn said(&self) -> Vec<&'static str> {
        let Self {
            stack,
            durability,
            places,
            tool,
            consumed,
            cooldown,
            strikes,
            drawn,
            throws,
            projectile,
            holds,
            held,
            worn,
            lies,
            fuel,
            pours,
            spares_blocks,
            tags,
        } = self;
        let all = [
            ("stack", stack.is_some()),
            ("durability", durability.is_some()),
            ("places", places.is_some()),
            ("tool", tool.is_some()),
            ("consumed", consumed.is_some()),
            ("cooldown", cooldown.is_some()),
            ("strikes", strikes.is_some()),
            ("drawn", drawn.is_some()),
            ("throws", throws.is_some()),
            ("projectile", projectile.is_some()),
            ("holds", holds.is_some()),
            ("held", held.is_some()),
            ("worn", worn.is_some()),
            ("lies", lies.is_some()),
            ("fuel", fuel.is_some()),
            ("pours", pours.is_some()),
            ("spares_blocks", *spares_blocks),
            ("tags", !tags.is_empty()),
        ];
        let said = all.into_iter().filter(|(_, is_said)| *is_said);
        said.map(|(name, _)| name).collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldsSection {
    /// The stacks inside it, at most: 1 to 1024.
    slots: u16,
    /// The most one of them holds, up to 65535, past its item's usual stack.
    per_slot: u16,
    /// The items that go in, `pack:name` or `#pack:name` for those of a tag, 1 to 64; all of them without this.
    /// It holds for every way in, scripts included. What is inside when a new version accepts less stays, and may
    /// come out. An item that holds stacks goes in only while it is empty.
    #[serde(default)]
    accepts: Option<Vec<String>>,
    /// The items that do not go in, written the same way, up to 64, whatever `accepts` says.
    #[serde(default)]
    rejects: Vec<String>,
    /// Whether what its player picks up from the ground goes in first, when it is accepted: while its player
    /// carries or wears it. What does not fit goes where it would without it.
    #[serde(default)]
    collects: bool,
    /// Whether what `throws` takes what is inside, after what its player carries: while it is worn in its slot.
    #[serde(default)]
    supplies: bool,
    /// The screen, `pack:name` (files of `screens/`), that its use in hand opens on what is inside: its groups
    /// `from: Held` show the first stacks, no more than `slots`. No script is told of that use. Not for an item
    /// that is `consumed`, `places` a block, `pours` or is worn `by_use`. Without this, only scripts take out what
    /// went in.
    #[serde(default)]
    screen: Option<String>,
}

/// One [`ToolSection`], or a list of them.
struct ToolSections(Vec<ToolSection>);

impl<'de> Deserialize<'de> for ToolSections {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OneOrMore;

        impl<'de> Visitor<'de> for OneOrMore {
            type Value = ToolSections;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("`(class: \"pack:name\", speed: ..)`, or a list of them")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<ToolSections, A::Error> {
                let one = ToolSection::deserialize(MapAccessDeserializer::new(map))?;
                Ok(ToolSections(vec![one]))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ToolSections, A::Error> {
                let mut each = Vec::new();
                while let Some(one) = seq.next_element()? {
                    if each.len() == MAX_TOOL_CLASSES {
                        return Err(de::Error::custom("more classes than one item may be"));
                    }
                    each.push(one);
                }
                if each.is_empty() {
                    return Err(de::Error::custom("no class: leave `tool` out"));
                }
                Ok(ToolSections(each))
            }
        }

        deserializer.deserialize_any(OneOrMore)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolSection {
    /// The class that the `mining` of a block names (`namespace:name`).
    class: String,
    /// It does for the blocks of its class that ask for this tier or less.
    #[serde(default)]
    tier: u8,
    /// Its speed on those blocks, in percent of a hand's, 100 to 10000.
    speed: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Most {
    /// The most there may be.
    max: u16,
}

/// What the packs say of their items.
pub(crate) struct LoadedItems {
    /// Every item, in name order.
    pub items: Vec<ItemType>,
    /// What the server alone reads of them.
    pub rules: ItemRules,
    /// The tags their files join.
    pub joins: Vec<ItemJoins>,
    /// Who changed those that packs change, by name.
    pub changes: BTreeMap<String, ItemChanges>,
}

/// What items do, by name: each goes in the field of the same name of [`crate::blocks::ServerRules`].
pub(crate) struct ItemRules {
    pub consumed: ConsumedItems,
    pub lying: LyingItems,
    pub fuels: FuelItems,
    pub pouring: PouringItems,
    pub held: HeldItems,
    pub holders: HolderItems,
    pub thrown: ThrownItems,
    /// Without the bare hand, which is no item ([`load_hand`]).
    pub striking: StrikingItems,
    /// Which of these things each file says.
    pub sections: ItemSections,
}

/// The items of `packs`: each placeable block's, then what the item files say, a file changing the block item of its
/// name, `tags` being those of the blocks. An item that breaks a rule is left out and reported in `errors`.
pub(crate) fn load_items<S: AsRef<str>>(
    packs: &[ItemPack<'_, S>],
    tags: &TaggedBlocks<'_>,
    errors: &mut Vec<ContentError>,
) -> LoadedItems {
    let blocks: BTreeSet<&str> = packs
        .iter()
        .flat_map(|pack| &pack.blocks)
        .map(|block| block.name)
        .collect();
    let mut items: BTreeMap<String, ItemType> = packs
        .iter()
        .flat_map(|pack| &pack.blocks)
        .filter(|block| block.makes_item)
        .map(|block| {
            let item = ItemType {
                places: Some(block.name.to_owned()),
                ..ItemType::plain(block.name)
            };
            (block.name.to_owned(), item)
        })
        .collect();
    let mut consumed: BTreeMap<String, ConsumedRules> = BTreeMap::new();
    let mut lying: BTreeMap<String, LyingRules> = BTreeMap::new();
    let mut fuels: BTreeMap<String, FuelRules> = BTreeMap::new();
    let mut pouring: BTreeMap<String, PoursRules> = BTreeMap::new();
    let mut held = HeldItems::default();
    let mut holders = HolderItems::default();
    let mut striking: BTreeMap<String, StrikesRules> = BTreeMap::new();
    let mut thrown = ThrownItems::default();
    let mut sections = ItemSections::default();
    let mut joins: Vec<ItemJoins> = Vec::new();
    // Where the items that leave another were read, in which section, and what they leave.
    let mut leaves: Vec<(String, String, &'static str, String)> = Vec::new();
    // Where the items that wear were read.
    let mut wearing: Vec<(String, String)> = Vec::new();
    let mut unread: BTreeSet<String> = BTreeSet::new();
    let mut texts = item_texts(packs, errors);
    let changed = changed_items(packs, &mut texts, errors);
    for (name, own) in &texts {
        let (name, change) = (name.clone(), changed.get(name));
        // As messages name it, and the pack whose names it may say.
        let (file, pack) = match change {
            Some(change) => (change.at.clone(), &change.pack),
            None => (own.file.clone(), own.pack),
        };
        let read = match change {
            Some(change) => parse_changed(&file, change),
            None => parse(&file, own.text),
        };
        let mut read: ItemFile = match read {
            Ok(read) => read,
            Err(error) => {
                errors.push(error);
                unread.insert(name);
                continue;
            }
        };
        let said = SaidSections {
            sections: read.said(),
            changed_by: change.map_or_else(BTreeSet::new, |change| change.by_packs.clone()),
        };
        sections.0.insert(name.clone(), said);
        let rules_of_use = read.consumed.take();
        let lies = read.lies.take();
        if let Some(rules) = read.fuel.take() {
            if let Some(left) = &rules.leaves {
                leaves.push((file.clone(), name.clone(), "fuel", left.clone()));
            }
            fuels.insert(name.clone(), rules);
        }
        if let Some(rules) = read.pours.take() {
            pouring.insert(name.clone(), rules);
        }
        if let Some(holds) = &mut read.holds {
            let rules = HolderRules {
                accepts: holds.accepts.take(),
                rejects: std::mem::take(&mut holds.rejects),
                collects: holds.collects,
                supplies: holds.supplies,
                screen: holds.screen.take(),
            };
            let mut wrong = rules.problems();
            if let Some(screen) = &rules.screen {
                wrong.extend(may_name(pack, "screen", screen).err());
                // Its own name puts a block down too, when there is one of it.
                let places = read.places.is_some()
                    || (items.get(&name)).is_some_and(|item| item.places.is_some());
                let by_use = read.worn.as_ref().is_some_and(|worn| worn.by_use);
                let used = rules_of_use.is_some() || pouring.contains_key(&name);
                if places || by_use || used {
                    wrong.push(
                        "`screen`: it is `consumed`, `places` a block, `pours` or is worn \
                         `by_use`: one use for one item"
                            .to_owned(),
                    );
                }
            }
            for problem in wrong {
                let name = name.clone();
                errors.push(ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadHolder { name, problem },
                });
            }
            if rules.says_something() {
                holders.written.insert(name.clone(), rules);
            }
        }
        if let Some(rules) = read.held.take() {
            for problem in rules.problems(pack) {
                let name = name.clone();
                errors.push(ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadHeld { name, problem },
                });
            }
            held.held.insert(name.clone(), rules);
        }
        if let Some(rules) = read.worn.take() {
            let mut wrong = rules.problems(pack);
            // Its own name puts a block down too, when there is one of it.
            let places = read.places.is_some()
                || (items.get(&name)).is_some_and(|item| item.places.is_some());
            if rules.by_use && (places || rules_of_use.is_some() || pouring.contains_key(&name)) {
                wrong.push(
                    "`by_use`: it is `consumed`, `places` a block or `pours`: one use for one item"
                        .to_owned(),
                );
            }
            for problem in wrong {
                let name = name.clone();
                errors.push(ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadWorn { name, problem },
                });
            }
            held.worn.insert(name.clone(), rules);
        }
        if let Some(rules) = &read.strikes {
            for problem in rules.problems(pack) {
                let name = name.clone();
                errors.push(ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadStrikes { name, problem },
                });
            }
            striking.insert(name.clone(), rules.clone());
        }
        let used = [
            (rules_of_use.is_some(), "is `consumed`"),
            (pouring.contains_key(&name), "`pours`"),
            (read.places.is_some(), "`places` a block"),
            (items.contains_key(&name), "places the block of its name"),
            (held.worn_by_use(&name), "is worn `by_use`"),
            (holders.screen(&name).is_some(), "opens a `screen`"),
        ];
        let mut wrong = thrown_problems(&name, &read, pack);
        if read.drawn.is_some() || read.throws.is_some() {
            let section = if read.drawn.is_some() {
                "drawn"
            } else {
                "throws"
            };
            wrong.extend(
                (used.iter().filter(|(does, _)| *does))
                    .map(|(_, what)| (section, format!("it {what}: one use for one item"))),
            );
        }
        errors.extend(
            wrong
                .into_iter()
                .map(|(section, problem)| ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadThrown {
                        name: name.clone(),
                        section,
                        problem,
                    },
                }),
        );
        if let Some(rules) = &read.drawn {
            held.drawn.insert(name.clone(), rules.clone());
        }
        if let Some(rules) = &read.throws {
            thrown.throws.insert(name.clone(), rules.clone());
        }
        if let Some(projectile) = read.projectile.take() {
            thrown.projectile.insert(name.clone(), projectile);
        }
        let harmed = (read.durability.iter()).flat_map(|wears| wears.costs.harmed.keys());
        for harm in harmed {
            let problem = if held.worn.contains_key(&name) {
                may_name(pack, "harm", harm).err()
            } else {
                Some("`harmed` is the cost of what is `worn`, which it is not".to_owned())
            };
            errors.extend(problem.map(|problem| ContentError::Item {
                at: file.clone(),
                error: ItemError::BadWear {
                    name: name.clone(),
                    problem,
                },
            }));
        }
        if !read.tags.is_empty() {
            joins.push(ItemJoins {
                item: name.clone(),
                file: file.clone(),
                tags: std::mem::take(&mut read.tags),
            });
        }
        let placing = (read.places.as_ref()).map(|PlacesSection(rules)| {
            let mut wrong = Vec::new();
            let placing = rules.placing(pack, (&blocks, tags), &mut wrong);
            errors.extend(wrong.into_iter().map(|problem| ContentError::Item {
                at: file.clone(),
                error: ItemError::BadPlaces {
                    name: name.clone(),
                    problem,
                },
            }));
            placing
        });
        let mut item = item_of(name.clone(), read, items.get(&name));
        item.placing = placing.unwrap_or_default();
        if let Some(rules) = rules_of_use {
            for problem in rules.problems(pack) {
                let name = name.clone();
                errors.push(ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadConsumed { name, problem },
                });
            }
            item.consumed = Some(rules.told());
            if let Some(left) = &rules.leaves {
                leaves.push((file.clone(), name.clone(), "consumed", left.clone()));
            }
            consumed.insert(name.clone(), rules);
        }
        if let Some(lies) = lies {
            if let Some(problem) = lies.problem() {
                let name = name.clone();
                errors.push(ContentError::Item {
                    at: file.clone(),
                    error: ItemError::BadLies { name, problem },
                });
            } else {
                item.lies = lies.motion.told();
            }
            lying.insert(name.clone(), lies);
        }
        if item.cooldown.is_some() && item.places.is_some() && item.consumed.is_none() {
            errors.push(ContentError::Item {
                at: file.clone(),
                error: ItemError::BadCooldown {
                    name: name.clone(),
                    problem: "its use puts a block down, which waits for nothing".to_owned(),
                },
            });
        }
        match check(&item, |block| blocks.contains(block)) {
            Ok(()) => {
                if let Some(durability) = &mut item.durability {
                    durability.settle(item.consumed.is_some(), item.holds.is_some());
                    wearing.push((file, name.clone()));
                }
                items.insert(name, item);
            }
            Err(error) => {
                errors.push(ContentError::Item { at: file, error });
                unread.insert(name);
            }
        }
    }
    for (at, name, section, leaves) in leaves {
        // One whose own file is wrong is told already.
        if !items.contains_key(&leaves) && !unread.contains(&leaves) {
            let error = ItemError::LeavesNothing {
                name,
                section,
                leaves,
            };
            errors.push(ContentError::Item { at, error });
        }
    }
    for (at, name) in wearing {
        for problem in wear_problems(&name, &items, &unread) {
            let name = name.clone();
            errors.push(ContentError::Item {
                at: at.clone(),
                error: ItemError::BadWear { name, problem },
            });
        }
    }
    LoadedItems {
        items: items.into_values().collect(),
        rules: ItemRules {
            consumed: ConsumedItems(consumed),
            lying: LyingItems(lying),
            fuels: FuelItems(fuels),
            pouring: PouringItems(pouring),
            held,
            holders,
            thrown,
            striking: StrikingItems {
                items: striking,
                hand: None,
            },
            sections,
        },
        joins,
        changes: (changed.into_iter())
            .map(|(name, change)| {
                let (files, pack) = (change.by, change.pack);
                (name, ItemChanges { files, pack })
            })
            .collect(),
    }
}

/// The item files of `packs`, by the name of the item, those of a pack after those of the packs before it; a wrong file name
/// goes in `errors`.
fn item_texts<'a, S: AsRef<str>>(
    packs: &[ItemPack<'a, S>],
    errors: &mut Vec<ContentError>,
) -> Vec<(String, Own<'a>)> {
    let mut texts = Vec::new();
    for pack in packs {
        let folder = format!("{}/items", pack.dir);
        for (stem, file, text) in named_files(&folder, pack.item_files, errors) {
            let own = Own {
                file,
                pack: pack.manifest,
                text,
            };
            texts.push((format!("{}:{stem}", pack.manifest.id), own));
        }
    }
    texts
}

/// Those of the items of `packs`, whose files are `texts`, that packs change; one that only a block makes is changed as
/// if it had an empty file, which is then read with the others: it is added to `texts`.
fn changed_items<'a, S: AsRef<str>>(
    packs: &[ItemPack<'a, S>],
    texts: &mut Vec<(String, Own<'a>)>,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, Changed<'a>> {
    let sources: Vec<ChangeSource<'a, S>> = (packs.iter())
        .map(|pack| ChangeSource {
            dir: pack.dir,
            manifest: pack.manifest,
            files: pack.item_changes,
        })
        .collect();
    let mut own: BTreeMap<String, Own<'a>> = BTreeMap::new();
    for pack in packs {
        for block in pack.blocks.iter().filter(|block| block.makes_item) {
            let file = format!("the item of the block `{}`", block.name);
            let (pack, text) = (pack.manifest, "()");
            own.insert(block.name.to_owned(), Own { file, pack, text });
        }
    }
    own.extend(texts.iter().cloned());
    let changed = changed(&ITEM_FILES, &sources, &own, errors);
    let written: BTreeSet<String> = texts.iter().map(|(name, _)| name.clone()).collect();
    let of_blocks = own.into_iter().filter(|(name, _)| !written.contains(name));
    texts.extend(of_blocks.filter(|(name, _)| changed.contains_key(name)));
    changed
}

/// The item file that `changed` comes to.
fn parse_changed(at: &str, changed: &Changed<'_>) -> Result<ItemFile, ContentError> {
    if changed.text().len() > MAX_ITEM_FILE_BYTES {
        return Err(ContentError::Item {
            at: at.to_owned(),
            error: ItemError::FileTooLarge,
        });
    }
    changed.parse(&options())
}

/// `implicit_some`: the file writes `stack: (max: 16)`, not `Some(...)`.
fn options() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

/// What the item `name` of `pack` says of what it throws that cannot be, each with the section that does.
fn thrown_problems(
    name: &str,
    read: &ItemFile,
    pack: &PackManifest,
) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    let drawn = read.drawn.iter().flat_map(|rules| rules.problems(pack));
    found.extend(drawn.map(|problem| ("drawn", problem)));
    if let Some(rules) = &read.throws {
        found.extend((rules.problems(pack).into_iter()).map(|problem| ("throws", problem)));
        if rules.takes.is_none() && read.projectile.is_none() {
            let problem = "it is thrown itself, and has no `projectile` to fly as";
            found.push(("throws", problem.to_owned()));
        }
        // It would leave with what is inside, which nothing destroys.
        if rules.takes.is_none() && read.holds.is_some() {
            found.push(("throws", format!("`{name}` holds stacks: it is not thrown")));
        }
    }
    if let Some(projectile) = &read.projectile {
        let problem = may_name(pack, "projectile", projectile).err();
        found.extend(problem.map(|problem| ("projectile", problem)));
    }
    found
}

/// How a bare hand strikes, by the `hand.ron` of the pack in `dir`: `files` holds it alone, or nothing. A game's
/// alone: with two of them, which one a hand follows would be a matter of names.
pub(crate) fn load_hand<S: AsRef<str>>(
    dir: &str,
    manifest: &PackManifest,
    files: &[(S, S)],
    errors: &mut Vec<ContentError>,
) -> Option<StrikesRules> {
    let (name, text) = files.first()?;
    let file = format!("{dir}/{}", name.as_ref());
    let rules: StrikesRules = match parse(&file, text.as_ref()) {
        Ok(rules) => rules,
        Err(error) => {
            errors.push(error);
            return None;
        }
    };
    let mut wrong = rules.problems(manifest);
    wrong.extend(rules.told().problem());
    if !manifest.game {
        wrong.push("only a game pack (`game: true`) says how a bare hand strikes".to_owned());
    }
    let sound = wrong.is_empty();
    errors.extend(wrong.into_iter().map(|problem| ContentError::Item {
        at: file.clone(),
        error: ItemError::BadHand(problem),
    }));
    sound.then_some(rules)
}

/// What is wrong with how the item `name` wears, which only the other items tell for its end. One of
/// `unread`, whose own file is wrong, is told already.
fn wear_problems(
    name: &str,
    items: &BTreeMap<String, ItemType>,
    unread: &BTreeSet<String>,
) -> Vec<String> {
    let Some(item) = items.get(name) else {
        return Vec::new();
    };
    let Some(durability) = &item.durability else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    let UseCosts {
        mine,
        told,
        work,
        strike,
        throw,
        guard,
        harmed,
    } = &durability.costs;
    let at_end = durability.at_end();
    let costs = [
        (mine, "mine"),
        (told, "use"),
        (work, "work"),
        (strike, "strike"),
        (throw, "throw"),
        (guard, "guard"),
    ];
    let harms = harmed.iter().map(|(harm, cost)| (cost, harm.as_str()));
    for (cost, of) in costs.into_iter().chain(harms) {
        if *cost > MAX_USE_COST {
            problems.push(format!("`{of}` costs {cost}, at most {MAX_USE_COST}"));
        }
    }
    if item.tools.is_empty() && *mine != UseCosts::default().mine {
        problems.push("`mine` is the cost of a `tool`, which it is not".to_owned());
    }
    if item.strikes.is_none() && *strike != UseCosts::default().strike {
        problems.push("`strike` is the cost of what `strikes`, which it does not".to_owned());
    }
    let let_go = item.throws.is_some() || item.drawn.is_some();
    if !let_go && *throw != UseCosts::default().throw {
        let message = "`throw` is the cost of what `throws` or is `drawn`, which it does not";
        problems.push(message.to_owned());
    }
    if item.drawn.is_none() && *guard != UseCosts::default().guard {
        problems.push("`guard` is the cost of what is `drawn`, which it is not".to_owned());
    }
    if item.consumed.is_some() && *at_end != AtEnd::Gone {
        problems.push("one that is `consumed` is `gone` at its end: see its `leaves`".to_owned());
    }
    if item.holds.is_some() && item.consumed.is_none() && *at_end == AtEnd::Gone {
        problems.push("one that `holds` stacks cannot be `gone` at its end".to_owned());
    }
    if durability.mends.len() > MAX_MENDS {
        problems.push(format!("more than {MAX_MENDS} things mend it"));
    }
    for Mend { with, percent, .. } in &durability.mends {
        if !(1..=100).contains(percent) {
            problems.push(format!("`{with}` mends {percent} percent, not 1 to 100"));
        }
    }
    if let AtEnd::Becomes(other) = at_end {
        match items.get(other) {
            _ if other == name => problems.push("it becomes itself".to_owned()),
            None if unread.contains(other) => {}
            None => problems.push(format!("becomes `{other}`, which is no item")),
            Some(other) => {
                if other.max_stack != 1 {
                    let (other, stack) = (&other.name, other.max_stack);
                    problems.push(format!("becomes `{other}`, which stacks to {stack}, not 1"));
                }
                let room = |item: &ItemType| {
                    item.holds
                        .map_or((0, 0), |holds| (holds.slots, holds.per_slot))
                };
                let (had, has) = (room(item), room(other));
                if has.0 < had.0 || has.1 < had.1 {
                    problems.push(format!("becomes `{}`, which `holds` less", other.name));
                }
            }
        }
    }
    problems
}

fn parse<T: serde::de::DeserializeOwned>(file: &str, src: &str) -> Result<T, ContentError> {
    if src.len() > MAX_ITEM_FILE_BYTES {
        return Err(ContentError::Item {
            at: file.to_owned(),
            error: ItemError::FileTooLarge,
        });
    }
    parse_ron_with(&options(), src).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// The item `name` as its file says it, over the block item of that name when there is one:
/// such a file still places its block unless it names another.
fn item_of(name: String, file: ItemFile, block_item: Option<&ItemType>) -> ItemType {
    // One that wears, or holds stacks, is one of a kind.
    let stack = if file.durability.is_some() || file.holds.is_some() {
        1
    } else {
        DEFAULT_STACK
    };
    let cooldown = file.cooldown.map(|rules| rules.told(&name));
    ItemType {
        name,
        max_stack: file.stack.map_or(stack, |most| most.max),
        durability: file.durability,
        places: file
            .places
            .map(|PlacesSection(rules)| rules.block)
            .or_else(|| block_item.and_then(|item| item.places.clone())),
        placing: Placing::PLAIN,
        tools: (file.tool.into_iter())
            .flat_map(|ToolSections(tools)| tools)
            .map(|ToolSection { class, tier, speed }| Tool { class, tier, speed })
            .collect(),
        consumed: None,
        cooldown,
        strikes: file.strikes.map(|rules| rules.told()),
        drawn: file.drawn.map(|rules| rules.told()),
        throws: file.throws.map(|rules| rules.told()),
        // Known once the projectiles are read.
        projectile: None,
        holds: file.holds.map(|holds| Holds {
            slots: holds.slots,
            per_slot: holds.per_slot,
        }),
        spares_blocks: file.spares_blocks,
        lies: LyingMotion::DEFAULT,
    }
}
