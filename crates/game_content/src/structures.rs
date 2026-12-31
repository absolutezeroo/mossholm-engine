//! Structures: what players build block by block around a core. `world/structures/<name>.ron`
//! ([`StructureFile`]) draws one, layer by layer; a block whose `matches` names it is its core, and shows
//! whether it is there (ADR 0094).
//!
//! The server's alone: neither in the content hash nor sent. Read after the packs are loaded, so that every
//! name is checked in one place ([`load_structures`]): the blocks, tags and fluids a structure asks for, and
//! the structure a block names. What comes out ([`Structure`]) is every way the drawing may stand, each a
//! list of cells from the core in the order they are looked at, so that whoever looks turns nothing.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::blocks::LoadedPacks;
use crate::condition::Condition;
use crate::gauges::may_name;
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

#[cfg(test)]
mod tests;

/// The most structures a set of packs may have.
pub const MAX_STRUCTURES: usize = 1024;
/// The most bytes one structure file may have, checked before it is parsed.
pub const MAX_STRUCTURE_FILE_BYTES: usize = 64 * 1024;
/// The most cells a structure has along each axis.
pub const MAX_STRUCTURE_SIDE: usize = 16;
/// The most letters one file explains.
pub const MAX_STRUCTURE_KEYS: usize = 64;
/// The most blocks and tags one letter names.
pub const MAX_STRUCTURE_NAMES: usize = 64;

/// Contents of a `world/structures/<name>.ron` file: a drawing of the structure, and what each of its letters
/// stands for.
///
/// ```ron
/// // content/mymod/world/structures/tower.ron: three layers of bricks around a hollow
/// (
///     keys: {
///         "B": block(of: ["#mymod:bricks"]),
///         "C": block(of: ["mymod:tower_core"], when: { "facing": "south" }),
///         ".": empty,
///     },
///     layers: [
///         ["BBB", "BBB", "BBB"],
///         ["BBB", "B.B", "BCB"],
///         ["BBB", "B.B", "BBB"],
///     ],
///     core: "C",
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StructureFile {
    /// What each letter of the drawing asks of its cells: one character each, a space too.
    pub keys: BTreeMap<String, StructureKey>,
    /// The drawing, the lowest layer first. A layer is its rows, from north to south, and a row its
    /// letters, from west to east. All the layers have as many rows and all the rows as many letters: 16
    /// at most, each way.
    pub layers: Vec<Vec<String>>,
    /// The letter of the core, there once: the block whose `matches` names this structure.
    pub core: String,
    /// Whether it may be built facing any of the four sides, or only as it is drawn.
    #[serde(default = "yes")]
    pub turns: bool,
    /// Whether it may be built the other way round too, its east to the west.
    #[serde(default)]
    pub mirrored: bool,
    /// Whether it shares none of its blocks with another structure that is `alone` too: the one that was
    /// there first keeps them.
    #[serde(default)]
    pub alone: bool,
}

const fn yes() -> bool {
    true
}

/// What a letter asks of a cell.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StructureKey {
    /// Nothing: whatever is there.
    Any,
    /// No block and no fluid.
    Empty,
    /// One of the blocks `of` names, full names or tags (`#ns:tag`), in a state that has the values of
    /// `when`. The sides `when` names (`facing`, `axis`, `rotation`, `half_cell`) are those of the
    /// drawing, and turn with the structure. `mossholm:air` among them is a cell with no block.
    Block {
        of: Vec<String>,
        #[serde(default)]
        when: BTreeMap<String, Condition>,
    },
    /// One of these fluids, full names or tags, whatever the block in it; any fluid when none is named.
    Filled {
        #[serde(default)]
        by: Vec<String>,
    },
}

/// What a cell of a structure must hold.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Wanted {
    /// No block and no fluid.
    Empty,
    /// One of these blocks, in a state that has one of these values for each of these properties.
    Block {
        names: BTreeSet<String>,
        when: BTreeMap<String, BTreeSet<String>>,
    },
    /// One of these fluids; none named: any.
    Filled(BTreeSet<String>),
}

/// What some cells of a structure want, and how its file says it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Want {
    pub letter: char,
    pub wanted: Wanted,
    /// The blocks, tags or fluids as the file names them, for whoever is told what is missing.
    pub named: Vec<String>,
}

/// One way a structure may stand.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Form {
    /// The quarter turns from the drawing, counter-clockwise seen from above.
    pub quarters: u8,
    pub mirrored: bool,
    /// Each cell that asks for something, from the core, and its place in [`Structure::wants`]. The core
    /// first, then from the lowest layer up.
    pub cells: Vec<([i16; 3], u16)>,
}

/// A structure, every way it may stand worked out.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Structure {
    pub alone: bool,
    pub wants: Vec<Want>,
    /// Those that differ, in the order they are tried: as drawn, turned, then the other way round.
    pub forms: Vec<Form>,
}

/// The structures of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackStructures(BTreeMap<String, Structure>);

impl PackStructures {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Structure> {
        self.0.get(name)
    }

    /// Each with its name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Structure)> {
        self.0.iter().map(|(name, one)| (name.as_str(), one))
    }
}

/// One pack's `world/structures/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct StructureSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Every structure of `packs`, whose other files are `loaded`. Every error is collected, those of the
/// blocks whose `matches` names a structure no pack has, or one they are not the core of, included.
pub fn load_structures<S: AsRef<str>>(
    packs: &[StructureSource<'_, S>],
    loaded: &LoadedPacks,
) -> Result<PackStructures, LoadError> {
    let mut errors = Vec::new();
    let mut structures = BTreeMap::new();
    // Those whose file is there but is not right: the blocks that name them are not at fault.
    let mut broken: BTreeSet<String> = BTreeSet::new();
    let count: usize = packs.iter().map(|pack| pack.files.len()).sum();
    if count > MAX_STRUCTURES {
        return Err(LoadError::Invalid(vec![problem(
            "structures",
            format!("{count} structures, at most {MAX_STRUCTURES}"),
        )]));
    }
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/world/structures/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            let read = read(&file, text).map_err(|error| vec![error]);
            let resolved = read.and_then(|read| {
                let problems = |messages: Vec<String>| -> Vec<ContentError> {
                    let all = messages.into_iter();
                    all.map(|message| problem(&file, message)).collect()
                };
                resolve(&read, pack.manifest, loaded).map_err(problems)
            });
            match resolved {
                Ok(structure) => {
                    structures.insert(name, structure);
                }
                Err(found) => {
                    errors.extend(found);
                    broken.insert(name);
                }
            }
        }
    }
    for (block, rule) in &loaded.rules.matches {
        let name = &rule.structure;
        let pack = block.split_once(':').map_or("", |(pack, _)| pack);
        let named = loaded
            .manifest(pack)
            .map_or(Ok(()), |pack| may_name(pack, "structure", name));
        let found = named.and_then(|()| match structures.get(name) {
            Some(structure) => is_core(block, &rule.property, structure),
            None if broken.contains(name) => Ok(()),
            None => Err(format!("no loaded pack has the structure `{name}`")),
        });
        if let Err(message) = found {
            errors.push(problem(
                &format!("block `{block}`"),
                format!("`matches`: {message}"),
            ));
        }
    }
    if errors.is_empty() {
        Ok(PackStructures(structures))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Whether `block`, which shows in `property` whether `structure` is there, may be the core of it.
fn is_core(block: &str, property: &str, structure: &Structure) -> Result<(), String> {
    let core = structure.forms.first().and_then(|form| {
        let &(_, want) = form.cells.first()?;
        structure.wants.get(usize::from(want))
    });
    let Some(Want {
        letter,
        wanted: Wanted::Block { names, when },
        ..
    }) = core
    else {
        return Ok(());
    };
    if !names.contains(block) {
        return Err(format!(
            "its core, `{letter}`, is not one of these: the letter has to name the block"
        ));
    }
    if when.contains_key(property) {
        return Err(format!(
            "its core, `{letter}`, asks for a `{property}`, which says whether the structure is there"
        ));
    }
    Ok(())
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Structure {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str) -> Result<StructureFile, ContentError> {
    if text.len() > MAX_STRUCTURE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_STRUCTURE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    parse_ron_with(&ron::Options::default(), text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// The one character of `text`, if it is one.
fn letter_of(text: &str) -> Option<char> {
    let mut letters = text.chars();
    letters.next().filter(|_| letters.next().is_none())
}

/// The cells of the drawing by their place, `(x, y, z)` from its lowest north-west corner, as long as it
/// is within its bounds and as wide everywhere.
fn drawn(layers: &[Vec<String>]) -> Result<Vec<([i16; 3], char)>, Vec<String>> {
    let mut problems = Vec::new();
    let rows = layers.first().map_or(0, Vec::len);
    let letters = layers
        .first()
        .and_then(|layer| layer.first())
        .map_or(0, |row| row.chars().count());
    for (count, what) in [
        (layers.len(), "layers"),
        (rows, "rows in a layer"),
        (letters, "letters in a row"),
    ] {
        if !(1..=MAX_STRUCTURE_SIDE).contains(&count) {
            problems.push(format!("{count} {what}, from 1 to {MAX_STRUCTURE_SIDE}"));
        }
    }
    let mut cells = Vec::new();
    for (y, layer) in (1_i16..).zip(layers) {
        if layer.len() != rows {
            let found = layer.len();
            problems.push(format!(
                "layer {y} has {found} rows, and the first one {rows}"
            ));
        }
        for (z, row) in (1_i16..).zip(layer) {
            let found = row.chars().count();
            if found != letters {
                problems.push(format!(
                    "layer {y}, row {z}, `{row}`: {found} letters, and the first row has {letters}"
                ));
            }
            // Past the bound nothing is kept: the file is refused.
            let within = (0_i16..16).zip(row.chars());
            cells.extend(within.map(|(x, letter)| ([x, y - 1, z - 1], letter)));
        }
    }
    if problems.is_empty() {
        Ok(cells)
    } else {
        Err(problems)
    }
}

fn resolve(
    file: &StructureFile,
    pack: &PackManifest,
    loaded: &LoadedPacks,
) -> Result<Structure, Vec<String>> {
    let cells = drawn(&file.layers)?;
    let mut problems = Vec::new();
    if file.keys.len() > MAX_STRUCTURE_KEYS {
        let count = file.keys.len();
        problems.push(format!(
            "`keys` explains {count} letters, {MAX_STRUCTURE_KEYS} at most"
        ));
        return Err(problems);
    }
    let used: BTreeSet<char> = cells.iter().map(|&(_, letter)| letter).collect();
    let mut keys: BTreeMap<char, (&StructureKey, BTreeSet<String>)> = BTreeMap::new();
    for (letter, key) in &file.keys {
        let Some(one) = letter_of(letter) else {
            problems.push(format!("`keys`: `{letter}` is not one character"));
            continue;
        };
        if !used.contains(&one) {
            problems.push(format!("`keys`: nothing in the drawing is `{letter}`"));
        }
        let names = names_of(key, pack, loaded).unwrap_or_else(|found| {
            let found = found.into_iter();
            problems.extend(found.map(|message| format!("`{letter}`: {message}")));
            BTreeSet::new()
        });
        keys.insert(one, (key, names));
    }
    for letter in used.iter().filter(|letter| !keys.contains_key(*letter)) {
        problems.push(format!(
            "the drawing has a `{letter}`, which `keys` does not explain"
        ));
    }
    let core = letter_of(&file.core);
    let mut cores = cells.iter().filter(|&&(_, letter)| Some(letter) == core);
    let core = match (cores.next(), cores.count()) {
        (Some(&(at, letter)), 0) => Some((at, letter)),
        (found, more) => {
            let count = found.map_or(0, |_| more + 1);
            let letter = &file.core;
            problems.push(format!(
                "`core: \"{letter}\"` is {count} times in the drawing, and has to be there once"
            ));
            None
        }
    };
    if let Some((_, letter)) = core
        && let Some((key, _)) = keys.get(&letter)
        && !matches!(key, StructureKey::Block { .. })
    {
        problems.push(format!(
            "`{letter}` is the core: it has to be a `block(of: ..)`"
        ));
    }
    let is_any = |letter: &char| matches!(keys.get(letter), Some((StructureKey::Any, _)));
    let asking = cells.iter().filter(|(_, letter)| !is_any(letter)).count();
    if asking < 2 && problems.is_empty() {
        problems.push("it asks for nothing but its core".to_owned());
    }
    let Some(((core_at, _), true)) = core.map(|core| (core, problems.is_empty())) else {
        return Err(problems);
    };
    let mut wants: Vec<Want> = Vec::new();
    let mut forms: Vec<Form> = Vec::new();
    let quarters = if file.turns { 0..4 } else { 0..1 };
    let sides: &[bool] = if file.mirrored {
        &[false, true]
    } else {
        &[false]
    };
    for &mirrored in sides {
        for quarters in quarters.clone() {
            // Each letter's want, turned this way: one that asks for no side is the same in all.
            let mut turned: BTreeMap<char, u16> = BTreeMap::new();
            for (&letter, (key, names)) in &keys {
                let Some(want) = want_of(letter, key, names, quarters, mirrored) else {
                    continue;
                };
                let at = wants
                    .iter()
                    .position(|one| *one == want)
                    .unwrap_or_else(|| {
                        wants.push(want);
                        wants.len() - 1
                    });
                // 64 letters, eight ways each.
                turned.insert(letter, u16::try_from(at).unwrap_or(u16::MAX));
            }
            let mut form: Vec<([i16; 3], u16)> = cells
                .iter()
                .filter_map(|&([x, y, z], letter)| {
                    let [core_x, core_y, core_z] = core_at;
                    let from_core = [x - core_x, y - core_y, z - core_z];
                    Some((
                        turn_cell(from_core, quarters, mirrored),
                        *turned.get(&letter)?,
                    ))
                })
                .collect();
            form.sort_unstable_by_key(|&([x, y, z], _)| ([x, y, z] != [0; 3], y, z, x));
            if !forms.iter().any(|one| one.cells == form) {
                forms.push(Form {
                    quarters,
                    mirrored,
                    cells: form,
                });
            }
        }
    }
    Ok(Structure {
        alone: file.alone,
        wants,
        forms,
    })
}

/// The blocks or the fluids `key` names, its tags' members included.
fn names_of(
    key: &StructureKey,
    pack: &PackManifest,
    loaded: &LoadedPacks,
) -> Result<BTreeSet<String>, Vec<String>> {
    let (named, what) = match key {
        StructureKey::Any | StructureKey::Empty => return Ok(BTreeSet::new()),
        StructureKey::Block { of, .. } => (of, "block"),
        StructureKey::Filled { by } => (by, "fluid"),
    };
    let mut problems = Vec::new();
    if named.len() > MAX_STRUCTURE_NAMES {
        let count = named.len();
        problems.push(format!("{count} names, {MAX_STRUCTURE_NAMES} at most"));
        return Err(problems);
    }
    if named.is_empty() && what == "block" {
        problems.push("`of` names no block".to_owned());
    }
    let is_fluid = |name: &str| {
        let block = loaded.registry.type_of(name);
        let state = block.and_then(|block| loaded.registry.default_state(block));
        state.is_some_and(|state| loaded.registry.fluid(state).is_some())
    };
    let mut names = BTreeSet::new();
    for name in named {
        let tag = name.strip_prefix('#');
        let kind = if tag.is_some() { "tag" } else { what };
        if let Err(message) = may_name(pack, kind, tag.unwrap_or(name)) {
            problems.push(message);
            continue;
        }
        let members: Vec<&str> = match tag {
            Some(tag) => {
                let Some(tag) = loaded.tags.get(tag) else {
                    problems.push(format!("no loaded pack has the tag `{tag}` of blocks"));
                    continue;
                };
                tag.members.iter().map(String::as_str).collect()
            }
            None if loaded.registry.type_of(name).is_some() => vec![name],
            None => {
                problems.push(format!("no loaded pack has the block `{name}`"));
                continue;
            }
        };
        if members.is_empty() {
            problems.push(format!("the tag `{name}` has no block"));
        }
        // A cell's fluid is beside its block, never the block itself.
        if let Some(wrong) = members
            .iter()
            .find(|member| is_fluid(member) != (what == "fluid"))
        {
            problems.push(if what == "fluid" {
                format!("`{wrong}` is no fluid")
            } else {
                format!("`{wrong}` is a fluid: `filled(by: ..)` asks for one")
            });
        }
        names.extend(members.into_iter().map(str::to_owned));
    }
    if let StructureKey::Block { when, .. } = key
        && problems.is_empty()
    {
        problems.extend(values_nothing_has(&names, when, loaded));
    }
    if problems.is_empty() {
        Ok(names)
    } else {
        Err(problems)
    }
}

/// What `when` asks that none of the blocks `names` ever is.
fn values_nothing_has(
    names: &BTreeSet<String>,
    when: &BTreeMap<String, Condition>,
    loaded: &LoadedPacks,
) -> Vec<String> {
    let registry = &loaded.registry;
    let has = |property: &str, value: &str| {
        names.iter().any(|name| {
            let own = registry.type_of(name).map(|one| registry.properties(one));
            let mut own = own.into_iter().flatten();
            own.any(|one| one.name == property && one.values.iter().any(|one| one == value))
        })
    };
    let mut problems = Vec::new();
    for (property, accepted) in when {
        for value in accepted.0.iter().filter(|value| !has(property, value)) {
            problems.push(format!(
                "`when`: none of its blocks has a `{property}` of `{value}`"
            ));
        }
    }
    problems
}

/// What `key` wants of its cells in a structure turned by so many `quarters`, `mirrored` first; `None`:
/// nothing.
fn want_of(
    letter: char,
    key: &StructureKey,
    names: &BTreeSet<String>,
    quarters: u8,
    mirrored: bool,
) -> Option<Want> {
    let (wanted, named) = match key {
        StructureKey::Any => return None,
        StructureKey::Empty => (Wanted::Empty, &[][..]),
        StructureKey::Filled { by } => (Wanted::Filled(names.clone()), &by[..]),
        StructureKey::Block { of, when } => {
            let when = when.iter().map(|(property, accepted)| {
                let values = accepted.0.iter();
                let values = values.map(|value| turn_value(property, value, quarters, mirrored));
                (property.clone(), values.collect())
            });
            let wanted = Wanted::Block {
                names: names.clone(),
                when: when.collect(),
            };
            (wanted, &of[..])
        }
    };
    Some(Want {
        letter,
        wanted,
        named: named.to_vec(),
    })
}

/// Where the cell `[x, y, z]` from the core is once the drawing is the other way round, then turned: a
/// quarter turn sends north to the west, as [`game_voxel::shape::CellTurn::about_y`] does.
fn turn_cell([x, y, z]: [i16; 3], quarters: u8, mirrored: bool) -> [i16; 3] {
    let x = if mirrored { -x } else { x };
    let (x, z) = (0..quarters).fold((x, z), |(x, z), _| (z, -x));
    [x, y, z]
}

/// The value of `property` that looks in the turned structure as `value` does in the drawing: itself for
/// one that names no side.
fn turn_value(property: &str, value: &str, quarters: u8, mirrored: bool) -> String {
    /// In the order quarter turns go through them.
    const SIDES: [&str; 4] = ["north", "west", "south", "east"];
    let quarters = usize::from(quarters);
    match property {
        "facing" | "half_cell" => {
            let Some(side) = SIDES.iter().position(|side| *side == value) else {
                return value.to_owned();
            };
            let side = if mirrored { (4 - side) % 4 } else { side };
            SIDES
                .get((side + quarters) % 4)
                .map_or_else(|| value.to_owned(), |side| (*side).to_owned())
        }
        "axis" if quarters % 2 == 1 => match value {
            "x" => "z".to_owned(),
            "z" => "x".to_owned(),
            other => other.to_owned(),
        },
        // Sixteenths of a turn, clockwise.
        "rotation" => value.parse::<usize>().map_or_else(
            |_| value.to_owned(),
            |sixteenths| {
                let from = sixteenths % 16;
                let from = if mirrored { (16 - from) % 16 } else { from };
                ((from + 16 - 4 * quarters) % 16).to_string()
            },
        ),
        _ => value.to_owned(),
    }
}
