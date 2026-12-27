//! What the grids of the loaded screens make of the loaded recipes: which kinds a grid is, and which
//! recipes none of them can make.

use super::{Recipe, RecipeTable};
use crate::screens::{ScreenDefs, SlotGroup};

impl RecipeTable {
    /// The numbers of the kinds of place that `grid`, a group `from: Grid` or `from: Block`, is.
    #[must_use]
    pub fn kinds_of(&self, grid: &SlotGroup) -> Vec<u16> {
        let named = grid.makes.iter();
        named.filter_map(|name| self.kind(name)).collect()
    }

    /// The names of the recipes that no grid of `screens` makes, nor a container of theirs, for want of its kind of place or of room.
    /// No fault of theirs: a mod may have the place.
    #[must_use]
    pub fn made_nowhere(&self, screens: &ScreenDefs) -> Vec<&str> {
        let grids: Vec<(Vec<u16>, &SlotGroup)> = screens
            .iter()
            .flat_map(|(_, screen)| &screen.slots)
            .filter(|group| !group.makes.is_empty())
            .map(|grid| (self.kinds_of(grid), grid))
            .collect();
        let made = |recipe: &Recipe| {
            grids.iter().any(|(kinds, grid)| {
                recipe.at.iter().any(|kind| kinds.contains(kind)) && recipe.has_room_in(grid)
            })
        };
        let recipes = self.recipes().iter().filter(|recipe| !made(recipe));
        recipes.map(|recipe| recipe.name.as_str()).collect()
    }
}

impl Recipe {
    /// Whether a grid as large as `grid` holds all it takes.
    #[must_use]
    pub fn has_room_in(&self, grid: &SlotGroup) -> bool {
        self.places_in(usize::from(grid.width()), usize::from(grid.count))
            .is_some()
    }

    /// Where each thing it takes goes in a grid of `count` places in `columns`, from its top left: the
    /// place, and which of its ingredients. `None` when it has no room there.
    #[must_use]
    pub fn places_in(&self, columns: usize, count: usize) -> Option<Vec<(usize, usize)>> {
        let Some(shape) = &self.shape else {
            let each = (0..self.ingredients.len()).map(|wanted| (wanted, wanted));
            return (self.ingredients.len() <= count).then(|| each.collect());
        };
        let rows = count.checked_div(columns)?;
        if usize::from(shape.columns) > columns || shape.rows() > rows {
            return None;
        }
        let mut places = Vec::with_capacity(shape.places.len());
        for row in 0..shape.rows() {
            for column in 0..usize::from(shape.columns) {
                if let Some(wanted) = shape.at(column, row) {
                    places.push((row * columns + column, wanted));
                }
            }
        }
        Some(places)
    }
}
