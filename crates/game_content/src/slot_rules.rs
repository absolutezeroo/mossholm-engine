//! What the slots of the blocks' containers take (ADR 0092): the `accepts` of the groups `from: Block` of the
//! screens, their items, tags and recipes looked up once all is read. The server's alone: a client that
//! puts something where it does not go is answered by the server.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::ItemTypeId;

use crate::blocks::LoadedPacks;
use crate::items::{self, ItemTags};
use crate::recipes::RecipeTable;
use crate::screens::{Accepts, SlotGroup, SlotHolder, SlotRules};
use crate::{ContentError, LoadError};

/// The rules of the slots of the screens of `loaded`, whose tags of items are `tags` and whose recipes are
/// `recipes`. Every error is collected.
pub fn load_slot_rules(
    loaded: &LoadedPacks,
    tags: &ItemTags,
    recipes: &RecipeTable,
) -> Result<SlotRules, LoadError> {
    let mut errors = Vec::new();
    let mut rules = BTreeMap::new();
    for (number, (name, screen)) in (0..=u16::MAX).zip(loaded.screens.iter()) {
        let said = loaded
            .rules
            .accepts
            .get(name)
            .map_or(&[][..], Vec::as_slice);
        let mut runs = Vec::new();
        for (group, slots) in screen.groups() {
            if group.from != SlotHolder::Block {
                continue;
            }
            let mut each = said.iter();
            let accepts = each.find(|(said, _)| *said == slots);
            let items = match accepts.map_or(&Accepts::Anything, |(_, accepts)| accepts) {
                Accepts::Anything if group.makes.is_empty() => continue,
                Accepts::Anything => taken_in(group, recipes),
                Accepts::Nothing => BTreeSet::new(),
                Accepts::Fuel => (loaded.rules.fuels.iter())
                    .filter_map(|(item, _)| loaded.items.id_of(item))
                    .collect(),
                Accepts::Items(names) => named(name, names, loaded, tags, &mut errors),
            };
            runs.push((slots, items));
        }
        if !runs.is_empty() {
            rules.insert(number, runs);
        }
    }
    if errors.is_empty() {
        Ok(SlotRules(rules))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// What the recipes that `group` makes take.
fn taken_in(group: &SlotGroup, recipes: &RecipeTable) -> BTreeSet<ItemTypeId> {
    let kinds = recipes.kinds_of(group);
    let made = recipes.recipes().iter();
    made.filter(|recipe| recipe.at.iter().any(|kind| kinds.contains(kind)))
        .filter(|recipe| recipe.has_room_in(group))
        .flat_map(|recipe| &recipe.ingredients)
        .flat_map(|ingredient| &ingredient.items)
        .copied()
        .collect()
}

/// The items that `names`, of the screen `screen`, name.
fn named(
    screen: &str,
    names: &[String],
    loaded: &LoadedPacks,
    tags: &ItemTags,
    errors: &mut Vec<ContentError>,
) -> BTreeSet<ItemTypeId> {
    let (pack, file) = screen.split_once(':').unwrap_or(("", screen));
    let (items, problems) = items::named(names, loaded.manifest(pack), &loaded.items, tags);
    errors.extend(problems.into_iter().map(|problem| ContentError::Screen {
        at: format!("{pack}/screens/{file}.ron"),
        message: format!("`accepts`: {problem}"),
    }));
    items
}

#[cfg(test)]
mod tests;
