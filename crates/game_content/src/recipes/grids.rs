//! What the grids of the loaded screens make of the loaded recipes: which kinds a grid is, and which
//! recipes none of them can make.

use super::{Recipe, RecipeTable};
use crate::screens::{ScreenDefs, SlotGroup};

impl RecipeTable {
    /// The numbers of the kinds of place that `grid`, a group `from: Grid`, is.
    #[must_use]
    pub fn kinds_of(&self, grid: &SlotGroup) -> Vec<u16> {
        let named = grid.makes.iter();
        named.filter_map(|name| self.kind(name)).collect()
    }

    /// The names of the recipes that no grid of `screens` makes, for want of its kind of place or of room.
    /// No fault of theirs: a mod may have the place.
    #[must_use]
    pub fn made_nowhere(&self, screens: &ScreenDefs) -> Vec<&str> {
        let grids: Vec<(Vec<u16>, &SlotGroup)> = screens
            .iter()
            .filter_map(|(_, screen)| screen.grid())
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
        let columns = usize::from(grid.columns);
        let rows = usize::from(grid.count).checked_div(columns).unwrap_or(0);
        match &self.shape {
            Some(shape) => usize::from(shape.columns) <= columns && shape.rows() <= rows,
            None => self.ingredients.len() <= usize::from(grid.count),
        }
    }
}
