//! `cargo xtask pack-reference [--check]`: what a pack's files may hold, for whoever writes a pack.
//!
//! One page per kind of file under `docs/pack-reference/`, generated from the types `game_content`
//! reads them into: names, values, what may be left out, and the types' own docs. `--check` fails when a
//! committed page is out of date.
//!
//! A type read from RON that no page shows is an error, unless it is listed in [`NOT_IN_PACKS`]: a new
//! kind of file cannot be forgotten.

mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::{Result, workspace_root};
use types::{Field, Needed, Shape, Type, Variant};

const SOURCES: &str = "crates/game_content/src";
/// Whose constants the docs name.
const CONSTANTS: [&str; 2] = [SOURCES, "crates/game_voxel/src"];
const PAGES: &str = "docs/pack-reference";

/// A kind of file: its page, where it is in a pack, and the type it is read into.
struct Kind {
    page: &'static str,
    path: &'static str,
    root: &'static str,
    what: &'static str,
}

const fn kind(
    page: &'static str,
    path: &'static str,
    root: &'static str,
    what: &'static str,
) -> Kind {
    Kind {
        page,
        path,
        root,
        what,
    }
}

/// In the order of the index. A type several kinds share is on the page of the first.
const KINDS: [Kind; 64] = [
    kind(
        "pack",
        "pack.ron",
        "PackManifest",
        "The pack itself: its name, its version, what it needs.",
    ),
    kind(
        "blocks",
        "blocks/<name>.ron",
        "BlockFile",
        "A block: what it is and what it does.",
    ),
    kind(
        "block-tags",
        "tags/blocks/<name>.ron",
        "TagFile",
        "A named group of blocks.",
    ),
    kind(
        "families",
        "families/<name>.ron",
        "FamilyFile",
        "Block files written from one description (`cargo xtask families`).",
    ),
    kind("items", "items/<name>.ron", "ItemFile", "An item."),
    kind(
        "item-changes",
        "item_changes/<name>.ron",
        "ItemChangeFile",
        "What a pack changes of the items of others.",
    ),
    kind(
        "projectiles",
        "projectiles/<name>.ron",
        "ProjectileRules",
        "What an item, or what a script launches, is while it flies: its way, what it does and where it ends.",
    ),
    kind(
        "worn-slots",
        "player/worn_slots/<name>.ron",
        "WornSlotFile",
        "A slot where a player wears one of the items that name it.",
    ),
    kind(
        "item-tags",
        "tags/items/<name>.ron",
        "ItemTagFile",
        "A named group of items.",
    ),
    kind(
        "loot",
        "crafting/loot/<name>.ron",
        "LootFile",
        "What is given at random: blocks, rules and other tables give from it; or what a pack changes of the tables of others.",
    ),
    kind(
        "loot-tags",
        "tags/loot/<name>.ron",
        "LootTagFile",
        "A group of loot tables, which each joins from its own file, or by a change.",
    ),
    kind(
        "recipes",
        "crafting/recipes/<name>.ron",
        "RecipeFile",
        "What is made of what, laid in a grid.",
    ),
    kind(
        "recipe_kinds",
        "crafting/recipe_kinds/<name>.ron",
        "RecipeKindFile",
        "A kind of place where recipes are made.",
    ),
    kind(
        "bodies",
        "bodies/<name>.ron",
        "BodyFile",
        "A body: its size and how it moves.",
    ),
    kind(
        "body-changes",
        "body_changes/<name>.ron",
        "BodyChangeFile",
        "What a pack changes of the bodies of others.",
    ),
    kind(
        "characters",
        "player/characters/<name>.ron",
        "SkinsDef",
        "A player character: its shapes, skins and colours.",
    ),
    kind(
        "wardrobes",
        "player/wardrobes/<name>.ron",
        "WardrobeFile",
        "Skin layers, categories, colours, parts and body shapes a pack adds to the character of another.",
    ),
    kind(
        "emotes",
        "player/emotes/<name>.ron",
        "EmoteRule",
        "What a player may play for the others to see.",
    ),
    kind(
        "creatures",
        "creatures/<name>.ron",
        "CreatureFile",
        "A creature: the body it moves with, what it needs, what it senses and what it does by itself.",
    ),
    kind(
        "creature-changes",
        "creature_changes/<name>.ron",
        "CreatureChangeFile",
        "What a pack changes of the creatures of others.",
    ),
    kind(
        "creature-tags",
        "tags/creatures/<name>.ron",
        "CreatureTagFile",
        "A group of creatures, which each joins from its own file, or by a change.",
    ),
    kind(
        "spawns",
        "world/spawns/<name>.ron",
        "SpawnFile",
        "Where a kind of creature comes from: with the land, or over time, and in which places.",
    ),
    kind(
        "realms",
        "world/realms/<name>.ron",
        "RealmFile",
        "A land beside the main one of a world: what makes it, and which rules of the world it changes.",
    ),
    kind(
        "realm-plans",
        "world/realm_plans/<name>.ron",
        "PlanFile",
        "The rooms of a realm, drawn block by block, and where each is laid.",
    ),
    kind(
        "screens",
        "screens/<name>.ron",
        "ScreenDef",
        "A screen, on the server's side: what it binds.",
    ),
    kind(
        "skies",
        "world/skies/<name>.ron",
        "SkyRulesFile",
        "The day and the weather of a sky: its rules.",
    ),
    kind(
        "sky-looks",
        "assets/skies/<name>.ron",
        "SkyLookFile",
        "What a sky looks like, hour by hour, by biome and by weather.",
    ),
    kind(
        "particles",
        "assets/particles/<name>.ron",
        "ParticleFile",
        "An effect of particles, and where it appears by itself.",
    ),
    kind(
        "status-looks",
        "assets/statuses/<name>.ron",
        "StatusLookFile",
        "How a status is seen and heard: its icon and name, its colours, particles and sounds.",
    ),
    kind(
        "creature-looks",
        "assets/creatures/<name>.ron",
        "CreatureLookFile",
        "What a creature looks like: its model and the clips it plays as it moves.",
    ),
    kind(
        "creature-look-changes",
        "assets/creature_changes/<name>.ron",
        "CreatureLookChangeFile",
        "What a pack changes of how the creatures of others look and sound.",
    ),
    kind(
        "critters",
        "assets/critters/<name>.ron",
        "CritterFile",
        "Small life that only makes a place alive: where it appears around the player, and how it goes about.",
    ),
    kind(
        "harm-looks",
        "assets/harms/<name>.ron",
        "HarmLookFile",
        "What is seen and heard of a player a harm strikes.",
    ),
    kind(
        "sounds",
        "assets/sounds/<name>.ron",
        "SoundFile",
        "A sound: its recordings, and how they are heard.",
    ),
    kind(
        "sound-sets",
        "assets/sound_sets/<name>.ron",
        "SetFile",
        "What a kind of block sounds like.",
    ),
    kind(
        "ambiences",
        "assets/ambiences/<name>.ron",
        "AmbienceFile",
        "A sound of a place, and what the place must be like.",
    ),
    kind(
        "worldgen",
        "world/worldgen.ron",
        "WorldgenSettings",
        "The land of a game pack.",
    ),
    kind(
        "worldgen-fragments",
        "world/worldgen/<name>.ron",
        "WorldgenFragment",
        "What a pack adds to the land of another.",
    ),
    kind(
        "client-settings",
        "client_settings.ron",
        "ClientSettingsDef",
        "Settings a pack adds to the player's options.",
    ),
    kind(
        "client-actions",
        "client_actions.ron",
        "ClientActionsDef",
        "Keys a pack adds to the player's options.",
    ),
    kind(
        "block-looks",
        "assets/blocks/<name>.ron",
        "AppearanceEntry",
        "How a block looks.",
    ),
    kind(
        "textures",
        "assets/textures/<path>.mossmeta",
        "TextureMeta",
        "How a texture is animated, glows or repeats.",
    ),
    kind(
        "gauges",
        "rules/gauges/<name>.ron",
        "GaugeRules",
        "What is measured of a player: its bounds and what makes it go up or down.",
    ),
    kind(
        "gauge-changes",
        "rules/gauge_changes/<name>.ron",
        "GaugeChangeFile",
        "What a pack changes of the gauges of others.",
    ),
    kind(
        "hand",
        "player/hand.ron",
        "StrikesRules",
        "How a bare hand strikes, in a game pack: one file, written as the `strikes` of an item.",
    ),
    kind(
        "modes",
        "rules/modes/<name>.ron",
        "ModeRules",
        "What a player may do and what the world does to them: one mode, such as living on what one finds or building freely.",
    ),
    kind(
        "mode-changes",
        "rules/mode_changes/<name>.ron",
        "ModeChangeFile",
        "What a pack changes of the modes of others.",
    ),
    kind(
        "harms",
        "rules/harms/<name>.ron",
        "HarmRules",
        "A kind of harm: the gauge it takes from, and whether a fall does it.",
    ),
    kind(
        "statuses",
        "rules/statuses/<name>.ron",
        "StatusRules",
        "What lasts on a player: the gauges it moves, how it changes the way the body moves.",
    ),
    kind(
        "status-changes",
        "rules/status_changes/<name>.ron",
        "StatusChangeFile",
        "What a pack changes of the statuses of others.",
    ),
    kind(
        "dangers",
        "rules/dangers/<name>.ron",
        "DangerRules",
        "How dangerous a world is: how often what is dangerous comes, and how hard creatures strike players.",
    ),
    kind(
        "improvements",
        "rules/improvements/<name>.ron",
        "ImprovementRules",
        "What a stack may carry besides its type, with a level: what it changes, and on which items.",
    ),
    kind(
        "structures",
        "world/structures/<name>.ron",
        "StructureFile",
        "What players build block by block around a block that says whether it is there.",
    ),
    kind(
        "animations",
        "assets/animations/<name>.ron",
        "AnimationsFile",
        "What a character plays.",
    ),
    kind(
        "item-looks",
        "assets/items/<name>.ron",
        "ItemLookFile",
        "How an item looks in the hand.",
    ),
    kind(
        "lying",
        "assets/ui/lying.ron",
        "LyingFile",
        "What the stacks that lie in the world look and sound like.",
    ),
    kind(
        "every-item",
        "assets/ui/items.ron",
        "EveryItem",
        "What every item sounds and looks like when something happens to it.",
    ),
    kind(
        "worn-slot-looks",
        "assets/ui/worn_slots.ron",
        "WornSlotLooks",
        "What the slots where players wear things show while empty.",
    ),
    kind(
        "styles",
        "assets/ui/styles.ron",
        "StyleFile",
        "Named looks of the elements of the menus, and named colours.",
    ),
    kind(
        "screen-looks",
        "assets/screens/<name>.ron",
        "ScreenLook",
        "A screen, on the client's side: its layout.",
    ),
    kind(
        "ui-components",
        "assets/ui/components/<name>.ron",
        "ComponentFile",
        "Elements put together once, for the menus that use them.",
    ),
    kind(
        "catalogue",
        "assets/catalogue/<name>.ron",
        "CatalogueTabFile",
        "A tab of the catalogue, from which the players of some modes take any item.",
    ),
    kind(
        "displays",
        "assets/ui/hud/<name>.ron",
        "HudLook",
        "What shows over the game: the player's gauges, and what scripts write there.",
    ),
    kind(
        "languages",
        "assets/lang/<code>.ron",
        "LanguageFile",
        "The texts of a language.",
    ),
];

/// The page of each kind of file, by its name without `.md`.
pub(super) fn kinds() -> impl Iterator<Item = &'static str> {
    KINDS.into_iter().map(|kind| kind.page)
}

/// Types read from RON that no pack holds, and why.
const NOT_IN_PACKS: [(&str, &str); 29] = [
    (
        "Body",
        "a body once put together, for the snapshot; a pack writes `BodyFile`",
    ),
    ("BodyReport", REPORT),
    ("ContentReport", REPORT),
    (
        "Drawn",
        "how long an item is drawn, for the snapshot; a pack writes it in the `throws` of the item",
    ),
    ("Fields", UNREAD),
    ("Format", REPORT),
    ("Making", REPORT),
    ("PackReport", REPORT),
    ("PropertyAliasReport", REPORT),
    ("PropertyReport", REPORT),
    ("RawEntries", UNREAD),
    ("SkyReport", REPORT),
    ("StateReport", REPORT),
    ("TagReport", REPORT),
    ("TypeReport", REPORT),
    ("ValueAliasReport", REPORT),
    ("WayReport", REPORT),
    (
        "DropsWord",
        "the words a block's `drops` may be, told in the docs of that field",
    ),
    (
        "GaugeBounds",
        "what the clients are told of a gauge; a pack writes `GaugeRules`",
    ),
    ("GrowthKit", "the settings of `cargo xtask grow`"),
    ("Ingredient", RECIPE),
    (
        "KeptGeneration",
        "the land of a realm, as the world's database keeps it; a pack writes `GenerationFile`",
    ),
    (
        "LandChange",
        "what changed the land of a realm, kept beside it; a pack writes `WorldgenFragment`",
    ),
    ("Recipe", RECIPE),
    ("RecipeKind", RECIPE),
    ("RecipeShape", RECIPE),
    ("RootKit", "the settings of `cargo xtask grow`"),
    ("Scalar", "one value of a `Condition`, told in its docs"),
    ("SettingValue", "a player's settings, in `client.ron`"),
];
const RECIPE: &str =
    "a recipe once its names are resolved, for the clients; a pack writes `RecipeFile`";
const UNREAD: &str = "a file as text, before the changes of other packs are laid over it; its own type says what it holds";
const REPORT: &str = "what `cargo xtask content-report --out` writes";

/// What a type with a reader of its own holds: its docs say how.
const HELD_BY_HAND: [(&str, &str); 4] = [
    ("FluidOutcomes", "FluidOutcome"),
    ("LootTool", "ToolOfClass"),
    ("PlacesSection", "PlacesRules"),
    ("ToolSections", "ToolSection"),
];

/// A field without a doc has the one the same field has there.
const DOCS_OF: [(&str, &str); 1] = [("BodyFile", "Body")];

/// Fields kept as text and read apart: the type they are read into.
const READ_APART: [(&str, &str, &str); 6] = [
    ("BlockFile", "components", "Vec<Component>"),
    ("BlockFile", "drops", "Vec<LootEntry>"),
    ("ItemChangeFile", "changes", "ItemFile"),
    ("ModeChangeFile", "changes", "ModeRules"),
    ("PermutationFile", "components", "Vec<Component>"),
    ("StatusChangeFile", "changes", "StatusRules"),
];

/// What the functions named by `deserialize_with` read: `None`, what the field's type says.
const READERS: [(&str, Option<&str>); 12] = [
    ("some", None),
    ("unique_faces", None),
    ("named_fields", None),
    ("unique_names", None),
    ("script_params", Some("a value, a list or a map")),
    ("blocks", Some("number of blocks")),
    ("half_blocks", Some("number of blocks")),
    ("thousandths", Some("number")),
    ("thousandths_or_none", Some("number")),
    ("seconds", Some("number of seconds")),
    ("seconds_or_none", Some("number of seconds")),
    ("wait_or_none", Some("number of seconds")),
];

pub fn run(check: bool) -> Result<()> {
    let root = workspace_root();
    let (types, constants) = read(&root)?;
    let pages = pages(&types, &constants)?;
    let folder = root.join(PAGES);
    if check {
        return compare(&folder, &pages);
    }
    fs::create_dir_all(&folder).map_err(|e| format!("creating {PAGES}: {e}"))?;
    for (name, text) in &pages {
        fs::write(folder.join(name), text).map_err(|e| format!("writing {PAGES}/{name}: {e}"))?;
    }
    let undocumented = undocumented(&types);
    println!(
        "xtask: {} types on {} pages in {PAGES}/, {} fields without a doc",
        types.len(),
        pages.len(),
        undocumented.len()
    );
    for field in undocumented {
        println!("  {field}");
    }
    compare(&folder, &pages)
}

/// Every type read from RON, by name, and the constants with a plain value.
type Read = (BTreeMap<String, Type>, BTreeMap<String, String>);

fn read(root: &Path) -> Result<Read> {
    let mut types = BTreeMap::new();
    let mut constants = BTreeMap::new();
    let mut sources = Vec::new();
    for folder in CONSTANTS {
        let mut files = Vec::new();
        crate::env_check::rust_files(&root.join(folder), &mut files)?;
        files.retain(|file| !is_test(file));
        files.sort();
        for file in files {
            let text = fs::read_to_string(&file)
                .map_err(|e| format!("reading {}: {e}", file.display()))?;
            constants.extend(text.lines().filter_map(constant));
            if folder == SOURCES {
                sources.push((file, text));
            }
        }
    }
    let by_hand: BTreeSet<String> = sources
        .iter()
        .flat_map(|(_, text)| types::readers_by_hand(text))
        .collect();
    for (file, text) in sources {
        let found = types::parse(&text, &by_hand);
        for found in found.map_err(|e| format!("{}: {e}", file.display()))? {
            let name = found.name.clone();
            if types.insert(name.clone(), found).is_some() {
                return Err(format!(
                    "two types read from RON are named {name}: the reference would mix them, \
                     rename one"
                ));
            }
        }
    }
    for (name, from) in DOCS_OF {
        let docs: BTreeMap<String, String> = match types.get(from).map(|found: &Type| &found.shape)
        {
            Some(Shape::Struct(fields)) => fields
                .iter()
                .map(|field| (field.name.clone(), field.doc.clone()))
                .collect(),
            _ => return Err(format!("{from} is no struct read from RON (DOCS_OF)")),
        };
        if let Some(Shape::Struct(fields)) = types.get_mut(name).map(|found| &mut found.shape) {
            for field in fields.iter_mut().filter(|field| field.doc.is_empty()) {
                field.doc = docs.get(&field.name).cloned().unwrap_or_default();
            }
        }
    }
    Ok((types, constants))
}

/// `pub const NAME: usize = 4_096;`: its name and its value, when that is a number.
fn constant(line: &str) -> Option<(String, String)> {
    let (_, after) = line.trim_start().split_once("const ")?;
    let (name, after) = after.split_once(':')?;
    let value = after.split_once('=')?.1.trim().strip_suffix(';')?;
    let number = value.replace('_', "");
    let digits = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-');
    number
        .chars()
        .all(digits)
        .then(|| (name.to_owned(), number))
}

fn is_test(file: &Path) -> bool {
    file.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        let name = part.strip_suffix(".rs").unwrap_or(&part);
        name == "tests" || name.ends_with("_tests") || name == "test_support"
    })
}

/// The pages by file name, the index with them.
fn pages(
    types: &BTreeMap<String, Type>,
    constants: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    // Which page shows each type.
    let mut shown: BTreeMap<&str, &str> = BTreeMap::new();
    let mut on_page: Vec<Vec<&Type>> = Vec::new();
    for kind in &KINDS {
        let mut here = Vec::new();
        gather(types, kind.root, kind.page, &mut shown, &mut here)?;
        on_page.push(here);
    }
    let forgotten: Vec<&str> = types
        .keys()
        .map(String::as_str)
        .filter(|name| !shown.contains_key(name))
        .filter(|name| NOT_IN_PACKS.iter().all(|(other, _)| other != name))
        .collect();
    if !forgotten.is_empty() {
        return Err(format!(
            "read from RON, and on no page: {}. A new kind of file goes in KINDS, a type no pack \
             holds in NOT_IN_PACKS (crates/xtask/src/pack_reference.rs)",
            forgotten.join(", ")
        ));
    }
    let mut pages = BTreeMap::new();
    let mut index = String::from(
        "# What a pack's files may hold\n\nGenerated by `cargo xtask pack-reference` from the types the \
         game reads these files into: never edit it, change the docs in `crates/game_content/src`.\n\n\
         A file is in RON. A field that is not listed is refused with its line and column.\n\n\
         | File | What it is |\n|---|---|\n",
    );
    for (kind, here) in KINDS.iter().zip(on_page) {
        _ = writeln!(
            index,
            "| [`{}`]({}.md) | {} |",
            kind.path, kind.page, kind.what
        );
        let mut page = format!(
            "# `{}`\n\n{}\n\nGenerated by `cargo xtask pack-reference`: never edit it. \
             [Every file](README.md).\n",
            kind.path, kind.what
        );
        let writer = Writer {
            here: kind.page,
            shown: &shown,
            constants,
        };
        for found in here {
            writer.section(&mut page, found)?;
        }
        pages.insert(format!("{}.md", kind.page), page);
    }
    pages.insert("README.md".to_owned(), index);
    Ok(pages)
}

/// `name` then every type it holds that no earlier page shows, in the order they are met.
fn gather<'a>(
    types: &'a BTreeMap<String, Type>,
    name: &str,
    page: &'static str,
    shown: &mut BTreeMap<&'a str, &'static str>,
    here: &mut Vec<&'a Type>,
) -> Result<()> {
    let Some((name, found)) = types.get_key_value(name) else {
        return Err(format!("no type {name} is read from RON"));
    };
    if shown.contains_key(name.as_str()) {
        return Ok(());
    }
    shown.insert(name, page);
    here.push(found);
    for value in held(found) {
        for word in words(&value) {
            if types.contains_key(word) {
                gather(types, word, page, shown, here)?;
            }
        }
    }
    Ok(())
}

/// The Rust types of all a type holds.
fn held(found: &Type) -> Vec<String> {
    let of = |fields: &[Field]| -> Vec<String> {
        fields
            .iter()
            .filter(|field| !matches!(reader(field), Ok(Some(_))))
            .map(|field| value_of(&found.name, field).to_owned())
            .collect()
    };
    match &found.shape {
        Shape::Struct(fields) => of(fields),
        Shape::Wrapper(value) => vec![value.clone()],
        Shape::Enum { variants, .. } => variants
            .iter()
            .flat_map(|variant| {
                let mut all = of(&variant.fields);
                all.extend(variant.values.iter().cloned());
                all
            })
            .collect(),
        Shape::ByHand => HELD_BY_HAND
            .iter()
            .filter(|(name, _)| *name == found.name)
            .map(|(_, holds)| (*holds).to_owned())
            .collect(),
    }
}

fn value_of<'a>(owner: &str, field: &'a Field) -> &'a str {
    READ_APART
        .iter()
        .find(|(of, name, _)| *of == owner && *name == field.name)
        .map_or(field.value.as_str(), |(.., value)| value)
}

/// What the function that reads `field` reads, when its type does not say it.
fn reader(field: &Field) -> Result<Option<&'static str>> {
    let Some(function) = &field.reader else {
        return Ok(None);
    };
    let name = function.rsplit("::").next().unwrap_or(function);
    READERS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, reads)| *reads)
        .ok_or_else(|| {
            format!(
                "`{}` is read by `{function}`, which READERS (crates/xtask/src/pack_reference.rs) \
                 does not know: say there what it reads",
                field.name
            )
        })
}

fn words(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
}

/// What a field or a variant may be called.
fn names(name: &str, alias: Option<&str>) -> String {
    alias.map_or_else(
        || format!("`{name}`"),
        |alias| format!("`{name}` or `{alias}`"),
    )
}

fn inside<'a>(value: &'a str, open: &str, close: &str) -> Option<&'a str> {
    value.strip_prefix(open)?.strip_suffix(close)
}

/// `value` at its commas, outside every bracket.
fn split(value: &str) -> Vec<&str> {
    let mut depth = 0_i32;
    value
        .split(|c: char| {
            match c {
                '<' | '(' | '[' => depth += 1,
                '>' | ')' | ']' => depth -= 1,
                _ => {}
            }
            c == ',' && depth == 0
        })
        .filter(|part| !part.is_empty())
        .collect()
}

/// Writes a page.
struct Writer<'a> {
    here: &'a str,
    /// The page of each type.
    shown: &'a BTreeMap<&'a str, &'a str>,
    /// The value of each constant the docs may name.
    constants: &'a BTreeMap<String, String>,
}

impl Writer<'_> {
    fn section(&self, page: &mut String, found: &Type) -> Result<()> {
        let at = |e| format!("{}: {e}", found.name);
        _ = write!(page, "\n## {}\n", found.name);
        if !found.doc.is_empty() {
            _ = write!(page, "\n{}\n", self.prose(&found.doc));
        }
        match &found.shape {
            Shape::Struct(fields) if fields.is_empty() => page.push_str("\nWritten `()`.\n"),
            Shape::Struct(fields) => self.table(page, &found.name, fields).map_err(at)?,
            Shape::Wrapper(value) => {
                _ = write!(page, "\nWritten as {}.\n", self.ron(value).map_err(at)?);
            }
            Shape::ByHand => {
                for value in held(found) {
                    _ = write!(page, "\nIt holds {}.\n", self.ron(&value).map_err(at)?);
                }
            }
            Shape::Enum { variants, untagged } => {
                let plain =
                    |variant: &Variant| variant.fields.is_empty() && variant.values.is_empty();
                if *untagged {
                    page.push_str("\nWritten as one of:\n\n");
                    for variant in variants {
                        for value in &variant.values {
                            _ = writeln!(page, "- {}", self.ron(value).map_err(at)?);
                        }
                    }
                } else if variants.iter().all(plain) {
                    page.push_str("\n| Written | What it is |\n|---|---|\n");
                    for variant in variants {
                        let default = if variant.default { "The default. " } else { "" };
                        _ = writeln!(
                            page,
                            "| {} | {default}{} |",
                            names(&variant.name, variant.alias.as_deref()),
                            self.cell(&variant.doc)
                        );
                    }
                } else {
                    for variant in variants {
                        let holds = variant
                            .values
                            .iter()
                            .map(|value| self.ron(value))
                            .collect::<Result<Vec<_>>>()
                            .map_err(at)?
                            .join(", ");
                        _ = write!(
                            page,
                            "\n### {}\n",
                            names(&variant.name, variant.alias.as_deref())
                        );
                        if variant.default {
                            page.push_str("\nThe default.\n");
                        }
                        if !holds.is_empty() {
                            _ = write!(page, "\nWritten `{}(…)`, with {holds}.\n", variant.name);
                        }
                        if !variant.doc.is_empty() {
                            _ = write!(page, "\n{}\n", self.prose(&variant.doc));
                        }
                        if !variant.fields.is_empty() {
                            self.table(page, &found.name, &variant.fields).map_err(at)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn table(&self, page: &mut String, owner: &str, fields: &[Field]) -> Result<()> {
        // Without any, the docs of the whole say it, above.
        let told = fields.iter().any(|field| !field.doc.is_empty());
        page.push_str(if told {
            "\n| Field | Value | Left out | What it does |\n|---|---|---|---|\n"
        } else {
            "\n| Field | Value | Left out |\n|---|---|---|\n"
        });
        for field in fields {
            let value = match reader(field)? {
                Some(reads) => reads.to_owned(),
                None => self.ron(value_of(owner, field))?,
            };
            let left_out = match &field.needed {
                Needed::Yes => "refused".to_owned(),
                Needed::No(None) => "allowed".to_owned(),
                Needed::No(Some(value)) => format!("`{value}`"),
            };
            _ = writeln!(
                page,
                "| {} | {value} | {left_out} |{}",
                names(&field.name, field.alias.as_deref()),
                if told {
                    format!(" {} |", self.cell(&field.doc))
                } else {
                    String::new()
                }
            );
        }
        Ok(())
    }

    /// How a value of the Rust type `value` is written in RON.
    fn ron(&self, value: &str) -> Result<String> {
        let value = value.trim_start_matches('&');
        if let Some(inner) = inside(value, "[", "]") {
            let (of, count) = inner
                .rsplit_once(';')
                .ok_or_else(|| format!("the slice `{value}` is not handled"))?;
            return Ok(format!("`(…)` of {count} × {}", self.ron(of)?));
        }
        if let Some(inner) = inside(value, "(", ")") {
            let parts = split(inner)
                .into_iter()
                .map(|part| self.ron(part))
                .collect::<Result<Vec<_>>>()?;
            return Ok(format!("`(…)` of {}", parts.join(", ")));
        }
        if let Some((outer, inner)) = value
            .strip_suffix('>')
            .and_then(|value| value.split_once('<'))
        {
            let parts = split(inner)
                .into_iter()
                .map(|part| self.ron(part))
                .collect::<Result<Vec<_>>>()?;
            return match (outer, parts.as_slice()) {
                // A lifetime leaves nothing between them.
                (outer, []) => self.ron(outer),
                ("Option" | "Box" | "Cow", [.., of]) => Ok(of.clone()),
                ("Vec" | "BTreeSet", [of]) => Ok(format!("list of {of}")),
                ("BTreeMap", [key, of]) => Ok(format!("map from {key} to {of}")),
                // One of ours, that says in its docs what it is.
                (outer, [of]) if self.shown.contains_key(outer) => {
                    Ok(format!("{} of {of}", self.ron(outer)?))
                }
                _ => Err(format!("`{value}` is not handled")),
            };
        }
        let last = value.rsplit("::").next().unwrap_or(value);
        Ok(match last {
            "bool" => "`true` or `false`".to_owned(),
            "u8" => "whole number, 0 to 255".to_owned(),
            "u16" => "whole number, 0 to 65535".to_owned(),
            "u32" | "u64" | "usize" => "whole number, 0 or more".to_owned(),
            "i8" | "i16" | "i32" | "i64" => "whole number".to_owned(),
            "f32" | "f64" => "number".to_owned(),
            "String" | "str" => "text".to_owned(),
            "Version" => "text, a version: `\"1.2.0\"`".to_owned(),
            "VersionReq" => "text, the versions that do: `\"^1.2\"`".to_owned(),
            name => match self.shown.get(name) {
                Some(page) if *page == self.here => format!("[{name}](#{})", name.to_lowercase()),
                Some(page) => format!("[{name}]({page}.md#{})", name.to_lowercase()),
                None => return Err(format!("the type `{name}` is not known as read from RON")),
            },
        })
    }

    /// A doc as Markdown: a link to an item of the code says its name only.
    fn prose(&self, doc: &str) -> String {
        let mut text = String::new();
        let mut rest = doc;
        while let Some((before, after)) = rest.split_once('[') {
            text.push_str(before);
            let link = after
                .strip_prefix('`')
                .and_then(|after| after.split_once("`]"));
            if let Some((name, after)) = link.filter(|(name, _)| !name.contains(['`', '\n'])) {
                let shown = name.strip_prefix("Self::").unwrap_or(name);
                let last = shown.rsplit("::").next().unwrap_or(shown);
                let shown = self.constants.get(last).map_or(shown, String::as_str);
                _ = write!(text, "`{shown}`");
                // `[`name`](path)`: the path is of the code too.
                rest = after
                    .strip_prefix('(')
                    .and_then(|path| path.split_once(')'))
                    .map_or(after, |(_, after)| after);
            } else {
                text.push('[');
                rest = after;
            }
        }
        text.push_str(rest);
        text
    }

    /// A doc in a cell of a table.
    fn cell(&self, doc: &str) -> String {
        let words: Vec<&str> = doc.split_whitespace().collect();
        self.prose(&words.join(" ")).replace('|', "\\|")
    }
}

/// The fields a pack may write that no doc explains, as `Type.field` or `Type::Variant.field`.
fn undocumented(types: &BTreeMap<String, Type>) -> Vec<String> {
    let mut without = Vec::new();
    let mut look = |whole: &str, doc: &str, fields: &[Field]| {
        let bare = || fields.iter().filter(|field| field.doc.is_empty());
        // None has one: what holds them says what they do.
        if doc.is_empty() || bare().count() < fields.len() {
            without.extend(bare().map(|field| format!("{whole}.{}", field.name)));
        }
    };
    let in_packs = |name: &str| NOT_IN_PACKS.iter().all(|(other, _)| *other != name);
    for (name, found) in types.iter().filter(|(name, _)| in_packs(name)) {
        match &found.shape {
            Shape::Struct(fields) => look(name, &found.doc, fields),
            Shape::Enum { variants, .. } => {
                for variant in variants {
                    let whole = format!("{name}::{}", variant.name);
                    look(&whole, &variant.doc, &variant.fields);
                }
            }
            Shape::Wrapper(_) | Shape::ByHand => {}
        }
    }
    without
}

/// The committed pages are exactly `pages`. A page too many is named, never deleted.
fn compare(folder: &Path, pages: &BTreeMap<String, String>) -> Result<()> {
    let mut wrong = Vec::new();
    for (name, text) in pages {
        // A checkout may have turned LF into CRLF.
        let same = fs::read_to_string(folder.join(name))
            .is_ok_and(|committed| committed.replace("\r\n", "\n") == *text);
        if !same {
            wrong.push(format!("{PAGES}/{name} is out of date"));
        }
    }
    let known: BTreeSet<&str> = pages.keys().map(String::as_str).collect();
    let entries = fs::read_dir(folder).map_err(|e| format!("reading {PAGES}: {e}"))?;
    for entry in entries {
        let name = entry
            .map_err(|e| format!("reading {PAGES}: {e}"))?
            .file_name();
        let name = name.to_string_lossy();
        if !known.contains(name.as_ref()) {
            wrong.push(format!(
                "{PAGES}/{name} is no page of the reference: remove it"
            ));
        }
    }
    if wrong.is_empty() {
        println!("xtask: {PAGES}/ is up to date");
        return Ok(());
    }
    wrong.sort();
    Err(format!(
        "{}\nrun `cargo xtask pack-reference` and commit the pages",
        wrong.join("\n")
    ))
}

#[cfg(test)]
mod tests;
