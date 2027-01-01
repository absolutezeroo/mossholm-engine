//! Reads the recipes and the kinds of places of a set of packs, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::ItemTypeId;
use serde::de::DeserializeOwned;

use super::pours::load_pours;
use super::worked::load_worked;
use super::{
    ALWAYS, GivenFile, Ingredient, IngredientFile, MAX_GRID_SIDE, MAX_INGREDIENTS,
    MAX_RECIPE_FILE_BYTES, Recipe, RecipeFile, RecipeKind, RecipeKindFile, RecipeShape,
    RecipeTable, problem,
};
use crate::blocks::LoadedPacks;
use crate::gauges::may_name;
use crate::items::{ItemTags, Mend};
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// One pack's `crafting/recipes/` and `crafting/recipe_kinds/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct RecipeSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `crafting/recipes/`: `(file name, contents)`.
    pub recipes: &'a [(S, S)],
    /// `crafting/recipe_kinds/`, listed the same way.
    pub kinds: &'a [(S, S)],
}

/// One file as it was read.
struct Written<'a, T> {
    file: String,
    pack: &'a PackManifest,
    what: T,
}

/// The files of one folder of every pack, by `pack:name`, and the names of those that are not read: what
/// names one is not at fault.
struct Folder<'a, T> {
    written: BTreeMap<String, Written<'a, T>>,
    broken: BTreeSet<String>,
}

/// Every recipe of `packs`, whose other files are `loaded` and whose tags of items are `tags`.
pub fn load_recipes<S: AsRef<str>>(
    packs: &[RecipeSource<'_, S>],
    loaded: &LoadedPacks,
    tags: &ItemTags,
) -> Result<RecipeTable, LoadError> {
    let mut errors = Vec::new();
    let kinds: Folder<'_, RecipeKindFile> = read_folder(
        packs,
        "crafting/recipe_kinds",
        |pack| pack.kinds,
        &mut errors,
    );
    let mut files: Folder<'_, RecipeFile> =
        read_folder(packs, "crafting/recipes", |pack| pack.recipes, &mut errors);
    add_mending(packs, loaded, &mut files, &mut errors);
    let names = Names { loaded, tags };

    let mut found_kinds = Vec::with_capacity(kinds.written.len());
    for (name, kind) in &kinds.written {
        let icon = kind.what.icon.as_ref();
        let icon = icon.map(|icon| names.item(kind.pack, icon)).transpose();
        let icon = icon.unwrap_or_else(|message| {
            errors.push(wrong(&kind.file, message));
            None
        });
        let name = name.clone();
        found_kinds.push(RecipeKind { name, icon });
    }

    for gone in replaced(&files, &mut errors) {
        files.written.remove(&gone);
    }
    let mut recipes = Vec::with_capacity(files.written.len());
    for (name, recipe) in &files.written {
        // Read for what it takes away alone.
        if only_replaces(&recipe.what) {
            continue;
        }
        let mut told = Vec::new();
        let at = places(recipe, &kinds, &found_kinds, &mut told);
        let made = names.recipe(name, recipe, at, &mut told);
        if told.is_empty() {
            told.extend(problem(&made, found_kinds.len(), &loaded.items).map(str::to_owned));
        }
        let told = told.into_iter();
        errors.extend(told.map(|message| wrong(&recipe.file, message)));
        recipes.push(made);
    }
    places_of_screens(loaded, &kinds, &mut errors);
    let worked = load_worked(&names, &mut errors);
    let worked = worked.with_pours(load_pours(&names, &mut errors));
    if errors.is_empty() {
        RecipeTable::new(found_kinds, recipes, &loaded.items)
            .map(|table| table.with_worked(worked))
            .map_err(|error| LoadError::Invalid(vec![wrong("recipes", error.to_string())]))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The group of the recipes that `mends` makes.
const MENDING: &str = "mending";

/// Adds to `files` the recipe that each `mends` of an item is, as if its pack had written it: so that its
/// names are looked for, and a pack may take its place, as for any other.
fn add_mending<'a, S>(
    packs: &[RecipeSource<'a, S>],
    loaded: &'a LoadedPacks,
    files: &mut Folder<'a, RecipeFile>,
    errors: &mut Vec<ContentError>,
) {
    for (_, item) in loaded.items.iter() {
        let mends = item.durability.iter().flat_map(|wears| &wears.mends);
        for (number, mend) in (1..).zip(mends) {
            let of = item.name.split_once(':');
            let Some((source, path)) = of.and_then(|(id, path)| {
                Some((packs.iter().find(|pack| pack.manifest.id == id)?, path))
            }) else {
                continue;
            };
            let file = match loaded.item_changes.get(&item.name) {
                Some(_) => loaded.item_at(&item.name),
                None => format!("{}/items/{path}.ron", source.dir),
            };
            let name = match number {
                1 => format!("{}_mended", item.name),
                _ => format!("{}_mended_{number}", item.name),
            };
            if files.written.contains_key(&name) || files.broken.contains(&name) {
                let message = format!("its `mends` makes the recipe `{name}`, which has a file");
                errors.push(wrong(&file, message));
                continue;
            }
            let what = mending(&item.name, mend);
            let pack = loaded.item_pack(&item.name).unwrap_or(source.manifest);
            files.written.insert(name, Written { file, pack, what });
        }
    }
}

/// One of `item`, worn, and one of what mends it: the item again, less worn.
fn mending(item: &str, mend: &Mend) -> RecipeFile {
    let one = |item: &str| IngredientFile {
        item: item.to_owned(),
        count: 1,
        wears: 0,
        leaves: None,
        keeps_data: false,
        mends: 0,
        improves: None,
    };
    let worn = IngredientFile {
        keeps_data: true,
        mends: mend.percent,
        ..one(item)
    };
    RecipeFile {
        at: mend.at.clone(),
        pattern: Vec::new(),
        keys: BTreeMap::new(),
        mirrored: true,
        takes: vec![worn, one(&mend.with)],
        gives: vec![GivenFile {
            item: item.to_owned(),
            count: 1,
            chance: ALWAYS,
        }],
        takes_s: None,
        group: Some(MENDING.to_owned()),
        replaces: Vec::new(),
    }
}

pub(super) fn wrong(at: &str, message: String) -> ContentError {
    ContentError::Recipe {
        at: at.to_owned(),
        message,
    }
}

/// The files that `files` gives of each pack, those of its folder `folder`.
fn read_folder<'a, S: AsRef<str>, T: DeserializeOwned>(
    packs: &[RecipeSource<'a, S>],
    folder: &str,
    files: impl Fn(&RecipeSource<'a, S>) -> &'a [(S, S)],
    errors: &mut Vec<ContentError>,
) -> Folder<'a, T> {
    let mut read = Folder {
        written: BTreeMap::new(),
        broken: BTreeSet::new(),
    };
    for pack in packs {
        for (file_name, text) in files(pack) {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/{folder}/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match parse(&file, text) {
                Ok(what) => {
                    let pack = pack.manifest;
                    read.written.insert(name, Written { file, pack, what });
                }
                Err(error) => {
                    errors.push(error);
                    read.broken.insert(name);
                }
            }
        }
    }
    read
}

fn parse<T: DeserializeOwned>(file: &str, text: &str) -> Result<T, ContentError> {
    if text.len() > MAX_RECIPE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_RECIPE_FILE_BYTES}", text.len());
        return Err(wrong(file, message));
    }
    // `implicit_some`: the file writes `group: "tools"`, not `Some("tools")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// Tells of the kinds of place that the groups of the screens name and that no pack has.
fn places_of_screens(
    loaded: &LoadedPacks,
    kinds: &Folder<'_, RecipeKindFile>,
    errors: &mut Vec<ContentError>,
) {
    for (screen, definition) in loaded.screens.iter() {
        let at = match screen.split_once(':') {
            Some((pack, name)) => format!("{pack}/screens/{name}.ron"),
            None => screen.to_owned(),
        };
        for kind in definition.slots.iter().flat_map(|group| &group.makes) {
            if !kinds.written.contains_key(kind) && !kinds.broken.contains(kind) {
                let message = format!(
                    "`makes`: no loaded pack has the kind of place `{kind}` (a `crafting/recipe_kinds/` file)"
                );
                errors.push(wrong(&at, message));
            }
        }
    }
}

/// Whether a file says nothing but the recipes it takes away.
fn only_replaces(recipe: &RecipeFile) -> bool {
    !recipe.replaces.is_empty()
        && recipe.at.is_empty()
        && recipe.pattern.is_empty()
        && recipe.keys.is_empty()
        && recipe.takes.is_empty()
        && recipe.gives.is_empty()
        && recipe.takes_s.is_none()
}

/// The recipes that others take the place of.
fn replaced(files: &Folder<'_, RecipeFile>, errors: &mut Vec<ContentError>) -> BTreeSet<String> {
    let mut gone = BTreeSet::new();
    for (name, recipe) in &files.written {
        for other in &recipe.what.replaces {
            if let Err(message) = may_name(recipe.pack, "recipe", other) {
                errors.push(wrong(&recipe.file, message));
            } else if other == name {
                let message = "it `replaces` itself".to_owned();
                errors.push(wrong(&recipe.file, message));
            } else if files.written.contains_key(other) {
                gone.insert(other.clone());
            } else if !files.broken.contains(other) {
                let message = format!("no loaded pack has the recipe `{other}`");
                errors.push(wrong(&recipe.file, message));
            }
        }
    }
    gone
}

/// The numbers among `found` of the places `recipe` is made in.
fn places(
    recipe: &Written<'_, RecipeFile>,
    kinds: &Folder<'_, RecipeKindFile>,
    found: &[RecipeKind],
    told: &mut Vec<String>,
) -> Vec<u16> {
    let mut at = BTreeSet::new();
    for name in &recipe.what.at {
        let number = found.iter().position(|kind| &kind.name == name);
        if let Err(message) = may_name(recipe.pack, "kind of place", name) {
            told.push(message);
        } else if let Some(number) = number.and_then(|number| u16::try_from(number).ok()) {
            if !at.insert(number) {
                told.push(format!("`at` names `{name}` twice"));
            }
        } else if !kinds.broken.contains(name) {
            told.push(format!(
                "no loaded pack has the kind of place `{name}` (a `crafting/recipe_kinds/` file)"
            ));
        } else {
            // Told already, at its own file.
            at.insert(0);
        }
    }
    at.into_iter().collect()
}

/// What the names of recipes are looked for in.
pub(super) struct Names<'a> {
    pub(super) loaded: &'a LoadedPacks,
    pub(super) tags: &'a ItemTags,
}

impl Names<'_> {
    pub(super) fn item(&self, pack: &PackManifest, item: &str) -> Result<ItemTypeId, String> {
        may_name(pack, "item", item)?;
        (self.loaded.items.id_of(item))
            .ok_or_else(|| format!("no loaded pack has the item `{item}`"))
    }

    /// The items `name` names: itself, or those of the tag it is after its `#`.
    pub(super) fn items(&self, pack: &PackManifest, name: &str) -> Result<Vec<ItemTypeId>, String> {
        let Some(tag) = name.strip_prefix('#') else {
            return Ok(vec![self.item(pack, name)?]);
        };
        may_name(pack, "tag", tag)?;
        let items = (self.tags.items(tag))
            .ok_or_else(|| format!("no loaded pack has the tag `{tag}` of items"))?;
        let items: BTreeSet<ItemTypeId> = items
            .filter_map(|item| self.loaded.items.id_of(item))
            .collect();
        if items.is_empty() {
            return Err(format!("the tag `{tag}` holds no item"));
        }
        Ok(items.into_iter().collect())
    }

    fn ingredient(
        &self,
        pack: &PackManifest,
        file: &IngredientFile,
        told: &mut Vec<String>,
    ) -> Ingredient {
        let items = self.items(pack, &file.item).unwrap_or_else(|message| {
            told.push(message);
            Vec::new()
        });
        let leaves = file.leaves.as_ref().map(|item| self.item(pack, item));
        let leaves = leaves.transpose().unwrap_or_else(|message| {
            told.push(message);
            None
        });
        let improves = file.improves.as_ref().and_then(|improves| {
            let name = &improves.with;
            let number = may_name(pack, "improvement", name).and_then(|()| {
                (self.loaded.items.improvements().number(name))
                    .ok_or_else(|| format!("no loaded pack has the improvement `{name}`"))
            });
            match number {
                Ok(number) => Some((number, improves.level)),
                Err(message) => {
                    told.push(message);
                    None
                }
            }
        });
        Ingredient {
            items,
            count: file.count,
            wears: file.wears,
            leaves,
            keeps_data: file.keeps_data,
            mends: file.mends,
            improves,
        }
    }

    /// `recipe` with its names resolved; what is wrong is said in `told`, and it is then used no further.
    fn recipe(
        &self,
        name: &str,
        recipe: &Written<'_, RecipeFile>,
        at: Vec<u16>,
        told: &mut Vec<String>,
    ) -> Recipe {
        let (pack, file) = (recipe.pack, &recipe.what);
        let shaped = !file.pattern.is_empty();
        if shaped == !file.takes.is_empty() || !shaped && !file.keys.is_empty() {
            let message = "a recipe has a `pattern` with its `keys`, or else `takes`";
            told.push(message.to_owned());
        }
        let (ingredients, shape) = if shaped {
            // In the order of their letters: what the places of the shape count from.
            let keys = file.keys.values();
            let ingredients = keys.map(|key| self.ingredient(pack, key, told)).collect();
            let shape = shape(file).unwrap_or_else(|message| {
                told.push(message);
                None
            });
            (ingredients, shape)
        } else {
            let takes = file.takes.iter();
            let ingredients = takes.map(|one| self.ingredient(pack, one, told)).collect();
            (ingredients, None)
        };
        let given = |given: &GivenFile| match self.item(pack, &given.item) {
            Ok(item) => Some((item, given.count)),
            Err(message) => {
                told.push(message);
                None
            }
        };
        let gives = file.gives.iter().filter_map(given).collect();
        let mut chances: Vec<u16> = file.gives.iter().map(|given| given.chance).collect();
        if let Some(chance) = chances
            .iter()
            .find(|chance| !(1..=ALWAYS).contains(*chance))
        {
            told.push(format!(
                "`chance: {chance}` is not from 1 to {ALWAYS}, in a thousand"
            ));
        }
        if chances.first().is_some_and(|&chance| chance != ALWAYS) {
            told.push("the first thing given always is: it has no `chance`".to_owned());
        }
        if chances.iter().all(|&chance| chance == ALWAYS) {
            chances = Vec::new();
        }
        Recipe {
            name: name.to_owned(),
            at,
            ingredients,
            shape,
            gives,
            group: file.group.clone(),
            takes_ms: file.takes_s,
            chances,
        }
    }
}

/// The shape a file draws, its empty sides cut.
fn shape(file: &RecipeFile) -> Result<Option<RecipeShape>, String> {
    let side = usize::from(MAX_GRID_SIDE);
    if file.keys.len() > MAX_INGREDIENTS {
        return Err(format!("`keys` has more than {MAX_INGREDIENTS} letters"));
    }
    let mut letters: BTreeMap<char, u8> = BTreeMap::new();
    for (key, number) in file.keys.keys().zip(1..) {
        let mut chars = key.chars();
        match (chars.next(), chars.next()) {
            (Some(letter), None) if letter != ' ' => {
                letters.insert(letter, number);
            }
            _ => return Err(format!("`keys` has `{key}`, which is not one letter")),
        }
    }
    let drawn: Vec<Vec<char>> = (file.pattern.iter())
        .map(|row| row.chars().collect())
        .collect();
    let columns = drawn.iter().map(Vec::len).max().unwrap_or(0);
    if drawn.len() > side || columns > side {
        return Err(format!("`pattern` is larger than {side} by {side}"));
    }
    let mut rows = Vec::with_capacity(drawn.len());
    for row in &drawn {
        if row.len() != columns {
            return Err("the rows of `pattern` are not as long as each other".to_owned());
        }
        let laid = row.iter().map(|letter| match letter {
            ' ' => Ok(0),
            letter => (letters.get(letter).copied())
                .ok_or_else(|| format!("`pattern` has `{letter}`, which `keys` does not")),
        });
        rows.push(laid.collect::<Result<Vec<u8>, String>>()?);
    }
    for (letter, number) in &letters {
        if !rows.iter().flatten().any(|laid| laid == number) {
            return Err(format!(
                "`keys` has `{letter}`, which is nowhere in `pattern`"
            ));
        }
    }
    let full = |row: &Vec<u8>| row.iter().any(|&laid| laid != 0);
    let (Some(top), Some(bottom)) = (rows.iter().position(full), rows.iter().rposition(full))
    else {
        return Err("`pattern` is empty".to_owned());
    };
    let used = |column: &usize| {
        let mut laid = rows.iter().filter_map(|row| row.get(*column));
        laid.any(|&laid| laid != 0)
    };
    let (Some(left), Some(right)) = ((0..columns).find(used), (0..columns).rfind(used)) else {
        return Err("`pattern` is empty".to_owned());
    };
    let width = right - left + 1;
    let kept = rows.iter().take(bottom + 1).skip(top);
    let places = kept.flat_map(|row| row.iter().copied().skip(left).take(width));
    Ok(Some(RecipeShape {
        columns: u8::try_from(width).unwrap_or(MAX_GRID_SIDE),
        places: places.collect(),
        mirrored: file.mirrored,
    }))
}
