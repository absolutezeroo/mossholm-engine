//! Recipes (ADR 0092): what is made of what, and in which kind of place. `crafting/recipes/<name>.ron`
//! ([`RecipeFile`]) is the recipe `pack:name`; `crafting/recipe_kinds/<name>.ron` ([`RecipeKindFile`]) declares a
//! kind of place, that recipes name in `at` and that screens say they are.
//!
//! [`RecipeTable`] is what both sides hold, every name resolved: the items of a tag are listed, so that a
//! client needs no tags. A recipe's number is its place there, in name order.

use std::collections::BTreeMap;

use game_voxel::ItemTypeId;
use game_voxel::registry::is_valid_name;
use serde::{Deserialize, Serialize};

use crate::items::{ItemRegistry, MAX_STACK, mended};
use crate::screens::MAX_GRID_SIDE;

mod fits;
mod grids;
mod load;
mod loops;
mod pours;
mod rivals;
#[cfg(test)]
pub(crate) mod tests;
mod worked;

pub use fits::{Fit, Grid, Laid};
pub use load::{RecipeSource, load_recipes};
pub use loops::{Gain, Gains, MAX_LOOP, MAX_LOOP_STEPS};
pub use pours::{MAX_POURED_FLUIDS, MAX_WASHED_BLOCKS, PouredFluid, PoursTable, Vessel};
pub use rivals::Rivals;
pub use worked::{InHand, MAX_WORKED_BLOCKS, MAX_WORKED_SET, Makes, Work, WorkedTable};

/// The most recipes a set of packs may have.
pub const MAX_RECIPES: usize = 8_192;
/// The most kinds of places they may have.
pub const MAX_RECIPE_KINDS: usize = 256;
/// The most bytes one recipe's file may have, checked before it is parsed.
pub const MAX_RECIPE_FILE_BYTES: usize = 16 * 1024;
/// The most ingredients of one recipe: every place of the largest grid.
pub const MAX_INGREDIENTS: usize = MAX_GRID_SIDE as usize * MAX_GRID_SIDE as usize;
/// The most stacks one recipe gives.
pub const MAX_GIVEN: usize = 9;

/// Contents of a `crafting/recipes/<name>.ron` file. With a shape:
///
/// ```ron
/// (
///     at: ["mymod:crafting"],
///     pattern: ["PPP", " S ", " S "],
///     keys: {
///         "P": (item: "#mymod:parts"),
///         "S": (item: "mymod:handle"),
///     },
///     gives: [(item: "mymod:tool")],
/// )
/// ```
///
/// or in any order, with `takes: [(item: "mymod:a"), (item: "#mymod:b", count: 2)]` in place of `pattern`
/// and `keys`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeFile {
    /// The kinds of place it is made in, `pack:name` (files of `crafting/recipe_kinds/`), one at least.
    #[serde(default)]
    pub at: Vec<String>,
    /// Its shape, row by row from the top: one letter for each place, a space for an empty one. It fits
    /// anywhere in a grid at least as large.
    #[serde(default)]
    pub pattern: Vec<String>,
    /// What each letter of `pattern` is.
    #[serde(default)]
    pub keys: BTreeMap<String, IngredientFile>,
    /// Whether the shape may be laid the other way round, its left on its right (true).
    #[serde(default = "yes")]
    pub mirrored: bool,
    /// What it takes, laid in any order, when it has no shape: each in one place of its own, so that two
    /// places of the same thing are written twice.
    #[serde(default)]
    pub takes: Vec<IngredientFile>,
    /// What it gives; the first is what the grid shows.
    #[serde(default)]
    pub gives: Vec<GivenFile>,
    /// The seconds it takes in a block that `works`, 0.05 to 86400; what the block says when left out. A
    /// grid makes it at once.
    #[serde(default, deserialize_with = "crate::seconds::seconds_or_none")]
    pub takes_s: Option<u32>,
    /// The tab of the recipe book it is in: 1 to 32 of `[a-z0-9_]`.
    #[serde(default)]
    pub group: Option<String>,
    /// Recipes that this one takes the place of, `pack:name`, of its pack or of one it depends on. A file
    /// with nothing else takes them away.
    #[serde(default)]
    pub replaces: Vec<String>,
}

fn yes() -> bool {
    true
}

/// One thing a recipe takes.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngredientFile {
    /// The item, `pack:name`, or any item of a tag, `#pack:name`.
    pub item: String,
    /// How many of them one stack must hold and loses, 1 or more (1). In a shape, in each of its places.
    #[serde(default = "one")]
    pub count: u16,
    /// Uses taken from it in place of the item itself, for one with a `durability` (0: the item is taken).
    #[serde(default)]
    pub wears: u16,
    /// The item left in its place once it is taken, `pack:name`: what held it.
    #[serde(default)]
    pub leaves: Option<String>,
    /// Whether what mods keep on its stack and its wear go to the first thing given (false). One
    /// ingredient of a recipe at most, and one item, as is what is given.
    #[serde(default)]
    pub keeps_data: bool,
    /// How many of its uses are given back to the wear it hands on, in a hundred, 1 to 100 (0: none). For one
    /// that `keeps_data` and has a `durability`; it is then taken only once worn.
    #[serde(default)]
    pub mends: u16,
    /// The improvement put on what is given, with all that is kept of it: `(with: "mymod:keen")` for one level more
    /// than it has, `(with: "mymod:keen", level: 2)` for that level where it has less. For one that `keeps_data`. What
    /// it cannot be on, or not that high, or not beside what is there, is not made: another recipe that the same things fit
    /// is then made instead.
    #[serde(default)]
    pub improves: Option<ImprovesFile>,
}

/// What a recipe improves, and how high.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImprovesFile {
    /// The improvement, `pack:name`, a file of `rules/improvements/`.
    pub with: String,
    /// The level it comes to; without this, one more than it has.
    #[serde(default)]
    pub level: Option<u8>,
}

/// One stack a recipe gives.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenFile {
    /// The item, `pack:name`.
    pub item: String,
    /// How many, 1 to what one stack of it holds (1).
    #[serde(default = "one")]
    pub count: u16,
    /// How often it is given, in a thousand, 1 to 1000 (1000: always). The first thing given always is.
    #[serde(default = "always")]
    pub chance: u16,
}

/// The chance of what is always given, in a thousand.
pub const ALWAYS: u16 = 1_000;

fn always() -> u16 {
    ALWAYS
}

fn one() -> u16 {
    1
}

/// Contents of a `crafting/recipe_kinds/<name>.ron` file: the kind of place `pack:name`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeKindFile {
    /// The item whose picture stands for it in the recipe book, `pack:name`.
    #[serde(default)]
    pub icon: Option<String>,
}

/// A kind of place, as both sides know it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecipeKind {
    /// `pack:name`.
    pub name: String,
    pub icon: Option<ItemTypeId>,
}

/// A recipe, every name resolved.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Recipe {
    /// `pack:name`.
    pub name: String,
    /// The places it is made in, by their numbers in the table, in order.
    pub at: Vec<u16>,
    /// What it takes: each once in a shape, whatever its places are.
    pub ingredients: Vec<Ingredient>,
    /// How they are laid; `None` for any order.
    pub shape: Option<RecipeShape>,
    /// The first is what the grid shows.
    pub gives: Vec<(ItemTypeId, u16)>,
    pub group: Option<String>,
    /// The milliseconds it takes in a block that works, when it says so. The server's alone, as `chances`:
    /// neither is hashed nor sent.
    #[serde(skip)]
    pub takes_ms: Option<u32>,
    /// How often each of `gives` is given, in a thousand; empty when all always are.
    #[serde(skip)]
    pub chances: Vec<u16>,
}

impl Recipe {
    /// How often its `gives` numbered `which` is given, in a thousand.
    #[must_use]
    pub fn chance(&self, which: usize) -> u16 {
        self.chances.get(which).copied().unwrap_or(ALWAYS)
    }
}

/// One thing a recipe takes: so many of any of these items.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Ingredient {
    /// In order, each once.
    pub items: Vec<ItemTypeId>,
    pub count: u16,
    /// Uses taken from it, 0 when it is taken itself.
    pub wears: u16,
    pub leaves: Option<ItemTypeId>,
    /// Whether its stack's data goes to the first thing given.
    pub keeps_data: bool,
    /// How many of its uses are given back to the wear it hands on, in a hundred; 0 when it mends nothing.
    pub mends: u16,
    /// The improvement put on what it hands on, and the level it comes to; `None` there for one more than it has.
    pub improves: Option<(u16, Option<u8>)>,
}

impl Ingredient {
    /// The wear that goes to the first thing given, of one that takes `uses` and had lost `wear` of them.
    #[must_use]
    pub fn hands_on(&self, wear: u16, uses: Option<u16>) -> u16 {
        match uses.filter(|_| self.mends > 0) {
            Some(uses) => mended(wear, uses, self.mends),
            None => wear,
        }
    }
}

/// How the ingredients of a recipe are laid, with no empty column nor row on its sides.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecipeShape {
    pub columns: u8,
    /// Row by row: 0 for an empty place, else one more than the ingredient's place in its list.
    pub places: Vec<u8>,
    /// Whether it may be laid the other way round.
    pub mirrored: bool,
}

impl RecipeShape {
    #[must_use]
    pub fn rows(&self) -> usize {
        self.places
            .len()
            .checked_div(usize::from(self.columns))
            .unwrap_or(0)
    }

    /// The ingredient laid at `(column, row)`, by its place in the recipe's list.
    #[must_use]
    pub fn at(&self, column: usize, row: usize) -> Option<usize> {
        let columns = usize::from(self.columns);
        let place = row.checked_mul(columns)?.checked_add(column)?;
        let laid = *self.places.get(place).filter(|_| column < columns)?;
        usize::from(laid).checked_sub(1)
    }

    /// Whether it can be: a grid that holds it, each of the `ingredients` in one place at least, and
    /// nothing empty on its sides.
    fn is_valid(&self, ingredients: usize) -> bool {
        let (columns, rows) = (usize::from(self.columns), self.rows());
        let side = 1..=usize::from(MAX_GRID_SIDE);
        side.contains(&columns)
            && side.contains(&rows)
            && self.places.len() == columns * rows
            && self
                .places
                .iter()
                .all(|&laid| usize::from(laid) <= ingredients)
            && (1..=ingredients).all(|wanted| {
                let mut laid = self.places.iter();
                laid.any(|&laid| usize::from(laid) == wanted)
            })
            && [0, columns - 1]
                .into_iter()
                .all(|column| (0..rows).any(|row| self.at(column, row).is_some()))
            && [0, rows - 1]
                .into_iter()
                .all(|row| (0..columns).any(|column| self.at(column, row).is_some()))
    }
}

/// The recipes and the kinds of places of the loaded content, each in name order.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RecipeTable {
    kinds: Vec<RecipeKind>,
    recipes: Vec<Recipe>,
    worked: WorkedTable,
}

/// Why a list of recipes is none (a snapshot's, from a server that may be hostile).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum RecipeTableError {
    #[error("{0} recipes, at most {MAX_RECIPES}")]
    TooManyRecipes(usize),
    #[error("{0} kinds of places, at most {MAX_RECIPE_KINDS}")]
    TooManyKinds(usize),
    #[error("`{0}` is no name of a recipe or of a kind")]
    Name(String),
    #[error("`{0}` is not after the one before it")]
    Order(String),
    #[error("recipe `{name}`: {problem}")]
    Recipe { name: String, problem: &'static str },
    #[error("what is worked: {0}")]
    Worked(String),
    #[error("what is poured: {0}")]
    Pours(String),
}

impl RecipeTable {
    /// These, if they are sorted, each named once, and hold the rules of a recipe on `items`.
    pub fn new(
        kinds: Vec<RecipeKind>,
        recipes: Vec<Recipe>,
        items: &ItemRegistry,
    ) -> Result<Self, RecipeTableError> {
        if kinds.len() > MAX_RECIPE_KINDS {
            return Err(RecipeTableError::TooManyKinds(kinds.len()));
        }
        if recipes.len() > MAX_RECIPES {
            return Err(RecipeTableError::TooManyRecipes(recipes.len()));
        }
        in_order(kinds.iter().map(|kind| kind.name.as_str()))?;
        in_order(recipes.iter().map(|recipe| recipe.name.as_str()))?;
        for kind in &kinds {
            if kind.icon.is_some_and(|icon| items.get(icon).is_none()) {
                return Err(RecipeTableError::Name(kind.name.clone()));
            }
        }
        for recipe in &recipes {
            if let Some(problem) = problem(recipe, kinds.len(), items) {
                let name = recipe.name.clone();
                return Err(RecipeTableError::Recipe { name, problem });
            }
        }
        Ok(Self {
            kinds,
            recipes,
            worked: WorkedTable::default(),
        })
    }

    /// The same, with what things in hand make of the blocks they are used on.
    #[must_use]
    pub fn with_worked(self, worked: WorkedTable) -> Self {
        Self { worked, ..self }
    }

    /// What things in hand make of the blocks they are used on.
    #[must_use]
    pub fn worked(&self) -> &WorkedTable {
        &self.worked
    }

    /// Every kind of place: a kind's number is its place here.
    #[must_use]
    pub fn kinds(&self) -> &[RecipeKind] {
        &self.kinds
    }

    /// Every recipe: a recipe's number is its place here.
    #[must_use]
    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    /// The recipe named `pack:name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Recipe> {
        let found = (self.recipes).binary_search_by(|recipe| recipe.name.as_str().cmp(name));
        self.recipes.get(found.ok()?)
    }

    #[must_use]
    pub fn get(&self, number: u16) -> Option<&Recipe> {
        self.recipes.get(usize::from(number))
    }

    /// The number of the kind `name`.
    #[must_use]
    pub fn kind(&self, name: &str) -> Option<u16> {
        let at = self
            .kinds
            .binary_search_by(|kind| kind.name.as_str().cmp(name))
            .ok()?;
        u16::try_from(at).ok()
    }
}

/// Whether `names` are names, each after the one before it.
fn in_order<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), RecipeTableError> {
    let mut before: Option<&str> = None;
    for name in names {
        if !is_valid_name(name) {
            return Err(RecipeTableError::Name(name.to_owned()));
        }
        if before.is_some_and(|before| before >= name) {
            return Err(RecipeTableError::Order(name.to_owned()));
        }
        before = Some(name);
    }
    Ok(())
}

/// Why `recipe` cannot be, among so many `kinds`, whoever made it: a pack's file or a server's snapshot.
fn problem(recipe: &Recipe, kinds: usize, items: &ItemRegistry) -> Option<&'static str> {
    let sorted = |numbers: &[u16]| {
        let next = numbers.iter().skip(1);
        numbers.iter().zip(next).all(|(one, next)| one < next)
    };
    if recipe.at.is_empty() {
        return Some("it says no place it is made in (`at`)");
    }
    if !sorted(&recipe.at) || recipe.at.iter().any(|&kind| usize::from(kind) >= kinds) {
        return Some("the places it is made in cannot be");
    }
    if !(1..=MAX_INGREDIENTS).contains(&recipe.ingredients.len()) {
        return Some("it takes nothing, or more than the largest grid holds");
    }
    for ingredient in &recipe.ingredients {
        let numbers: Vec<u16> = ingredient.items.iter().map(|item| item.0).collect();
        if numbers.is_empty() || !sorted(&numbers) {
            return Some("one of the things it takes is no item");
        }
        let mut each = (ingredient.items.iter().chain(&ingredient.leaves)).map(|&id| items.get(id));
        if each.any(|item| item.is_none()) {
            return Some("one of the things it takes or leaves is no item");
        }
        if !(1..=MAX_STACK).contains(&ingredient.count) {
            return Some("a `count` it takes is out of 1 to 999");
        }
        if ingredient.wears > 0 && (ingredient.count != 1 || ingredient.leaves.is_some()) {
            return Some("an ingredient that `wears` is one item, and leaves nothing else");
        }
        let mut wearing = ingredient.items.iter().filter_map(|&id| items.get(id));
        if ingredient.wears > 0 && wearing.any(|item| item.durability.is_none()) {
            return Some("an ingredient that `wears` must have a `durability`");
        }
        let mut mended = ingredient.items.iter().filter_map(|&id| items.get(id));
        if ingredient.mends > 0
            && (ingredient.mends > 100
                || !ingredient.keeps_data
                || mended.any(|item| item.durability.is_none()))
        {
            return Some("`mends` is 1 to 100, for one that `keeps_data` and has a `durability`");
        }
    }
    let mut keeping = recipe.ingredients.iter().filter(|one| one.keeps_data);
    if let Some(one) = keeping.next() {
        let places = recipe.shape.iter().flat_map(|shape| &shape.places);
        let laid = |&&laid: &&u8| {
            let one = usize::from(laid).checked_sub(1);
            one.and_then(|one| recipe.ingredients.get(one))
                .is_some_and(|one| one.keeps_data)
        };
        let alone = keeping.next().is_none() && places.filter(laid).count() <= 1;
        let given_one = recipe.gives.first().is_some_and(|&(_, count)| count == 1);
        if !alone || !given_one || one.count != 1 || one.wears > 0 {
            return Some("`keeps_data` is for one item, taken whole, when one item is given first");
        }
    }
    let mut improving =
        (recipe.ingredients.iter()).filter_map(|one| Some((one.keeps_data, one.improves?)));
    if improving.any(|(keeps, (number, level))| {
        let on = recipe.gives.first().map(|&(item, _)| item);
        (items.improvements().get(number)).is_none_or(|one| {
            !keeps
                || level.is_some_and(|level| !(1..=one.levels).contains(&level))
                || on.is_none_or(|item| one.on.binary_search(&item).is_err())
        })
    }) {
        return Some(
            "`improves` is for one that `keeps_data`, by a level there is, when the first item given may have it",
        );
    }
    let shape = recipe.shape.as_ref();
    if shape.is_some_and(|shape| !shape.is_valid(recipe.ingredients.len())) {
        return Some("its shape cannot be");
    }
    if !(1..=MAX_GIVEN).contains(&recipe.gives.len()) {
        return Some("it gives nothing, or more than 9 stacks");
    }
    let mut given = recipe.gives.iter();
    if given.any(|&(item, count)| {
        items
            .get(item)
            .is_none_or(|item| !(1..=item.max_stack).contains(&count))
    }) {
        return Some("it gives none of an item, or more than one stack of it holds");
    }
    let group = recipe.group.as_ref();
    if group.is_some_and(|group| !is_group(group)) {
        return Some("its `group` is 1 to 32 of [a-z0-9_]");
    }
    None
}

fn is_group(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte == b'_' || byte.is_ascii_lowercase() || byte.is_ascii_digit())
}
