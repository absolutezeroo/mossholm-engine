//! Structures: what players build block by block around a core. `world/structures/<name>.ron`
//! ([`StructureFile`]) draws one, layer by layer; a block whose `matches` names it is its core, and shows
//! whether it is there (ADR 0094).
//!
//! The server's alone: neither in the content hash nor sent. Read after the packs are loaded, so that every
//! name is checked in one place ([`load_structures`](crate::pack_rules::load_structures)): the blocks, tags
//! and fluids a structure asks for, and the structure a block names. What comes out ([`Structure`]) is every way the drawing may stand, each a
//! list of cells from the core in the order they are looked at, so that whoever looks turns nothing.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::condition::Condition;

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
pub struct PackStructures(pub(crate) BTreeMap<String, Structure>);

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
