//! Which recipe what is laid in a grid makes, and how many times: the same answer on both sides, the
//! client's to show the result, the server's to make it.

use std::cmp::Reverse;

use game_voxel::ItemTypeId;

use super::{Ingredient, Recipe, RecipeShape, RecipeTable};
use crate::improvements::{Carried, ImprovementTable, NotImproved};

/// What lies in one place of a grid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Laid {
    pub item: ItemTypeId,
    pub count: u16,
    /// The uses it has left, for an item with a `durability`.
    pub uses: Option<u16>,
    /// Whether some were taken from it.
    pub worn: bool,
}

/// A grid as it stands: its places row by row from the top.
#[derive(Clone, Copy, Debug)]
pub struct Grid<'a> {
    pub columns: usize,
    pub places: &'a [Option<Laid>],
}

/// How a recipe finds in a grid what it takes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fit {
    /// The places that hold something, each with the ingredient it is, by its place in the recipe's list.
    pub taken: Vec<(usize, usize)>,
    /// How many times what is laid makes it, 1 or more.
    pub times: u16,
}

impl Ingredient {
    /// How many times `laid` is enough for it. The last use of what `wears` serves too.
    fn times(&self, laid: Laid) -> u16 {
        if self.items.binary_search(&laid.item).is_err() || self.mends > 0 && !laid.worn {
            0
        } else if self.wears > 0 {
            laid.uses.unwrap_or(0).div_ceil(self.wears)
        } else {
            laid.count.checked_div(self.count).unwrap_or(0)
        }
    }
}

impl Recipe {
    /// How it finds in `grid` all it takes and nothing more; `None` when it does not.
    #[must_use]
    pub fn fits(&self, grid: Grid<'_>) -> Option<Fit> {
        match &self.shape {
            Some(shape) => self.fits_as(shape, grid),
            None => self.fits_in_any_order(grid),
        }
    }

    fn fits_as(&self, shape: &RecipeShape, grid: Grid<'_>) -> Option<Fit> {
        let (left, top, columns, rows) = grid.used()?;
        if (columns, rows) != (usize::from(shape.columns), shape.rows()) {
            return None;
        }
        let laid_as = |mirrored: bool| {
            let mut taken = Vec::with_capacity(self.ingredients.len());
            let mut times = u16::MAX;
            for row in 0..rows {
                for column in 0..columns {
                    let place = (top + row) * grid.columns + left + column;
                    let of = if mirrored {
                        columns - 1 - column
                    } else {
                        column
                    };
                    let laid = grid.places.get(place).copied().flatten();
                    match (shape.at(of, row), laid) {
                        (None, None) => {}
                        (Some(wanted), Some(laid)) => {
                            times = times.min(self.ingredients.get(wanted)?.times(laid));
                            taken.push((place, wanted));
                        }
                        _ => return None,
                    }
                }
            }
            (times > 0).then_some(Fit { taken, times })
        };
        laid_as(false).or_else(|| shape.mirrored.then(|| laid_as(true)).flatten())
    }

    /// Each ingredient in one place of its own. What may go where is tried anew as the places are given
    /// out, so that an item two ingredients accept never takes the place that only one of them has.
    fn fits_in_any_order(&self, grid: Grid<'_>) -> Option<Fit> {
        let laid =
            (grid.places.iter().enumerate()).filter_map(|(place, laid)| Some((place, (*laid)?)));
        // The largest stacks first: they are the ones to give to who asks for the most.
        let mut laid: Vec<(usize, Laid)> = laid.collect();
        laid.sort_by_key(|&(place, laid)| (Reverse(laid.count), place));
        if laid.len() != self.ingredients.len() {
            return None;
        }
        // For each ingredient, the one of `laid` that it has.
        let mut has: Vec<Option<usize>> = vec![None; self.ingredients.len()];
        for one in 0..laid.len() {
            let mut seen = vec![false; self.ingredients.len()];
            if !self.gives_a_place(one, &laid, &mut has, &mut seen) {
                return None;
            }
        }
        let mut times = u16::MAX;
        let mut taken = Vec::with_capacity(laid.len());
        for (wanted, one) in has.into_iter().enumerate() {
            let &(place, laid) = laid.get(one?)?;
            times = times.min(self.ingredients.get(wanted)?.times(laid));
            taken.push((place, wanted));
        }
        taken.sort_unstable();
        Some(Fit { taken, times })
    }

    /// Finds an ingredient for the one of `laid` numbered `one`, others moving to another if they must.
    fn gives_a_place(
        &self,
        one: usize,
        laid: &[(usize, Laid)],
        has: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        let Some(&(_, what)) = laid.get(one) else {
            return false;
        };
        // One that is free first: of two of the same, the first laid is what the first ingredient takes, and
        // what is made of it keeps what that one carries.
        let mut each = self.ingredients.iter().zip(has.iter_mut());
        let free = each.find(|(ingredient, has)| has.is_none() && ingredient.times(what) > 0);
        if let Some((_, place)) = free {
            *place = Some(one);
            return true;
        }
        for (wanted, ingredient) in self.ingredients.iter().enumerate() {
            let Some(seen_it) = seen.get_mut(wanted) else {
                return false;
            };
            if *seen_it || ingredient.times(what) == 0 {
                continue;
            }
            *seen_it = true;
            let other = has.get(wanted).copied().flatten();
            if other.is_none_or(|other| self.gives_a_place(other, laid, has, seen)) {
                if let Some(place) = has.get_mut(wanted) {
                    *place = Some(one);
                }
                return true;
            }
        }
        false
    }

    /// Of what it takes as `fit` says, what it hands on to the first thing it gives: its place, and the ingredient it is.
    #[must_use]
    pub fn handed_on(&self, fit: &Fit) -> Option<(usize, &Ingredient)> {
        let mut each = (fit.taken.iter())
            .filter_map(|&(place, wanted)| Some((place, self.ingredients.get(wanted)?)));
        each.find(|(_, wanted)| wanted.keeps_data)
    }

    /// The improvement that `wanted` of it puts on the first thing it gives, and the level that comes to on what carries
    /// `carried` and so many `others` that no pack has; `None` when it improves nothing.
    pub fn improves(
        &self,
        wanted: &Ingredient,
        (carried, others): (&[Carried], usize),
        table: &ImprovementTable,
    ) -> Result<Option<Carried>, NotImproved> {
        let Some((number, level)) = wanted.improves else {
            return Ok(None);
        };
        let &(item, _) = self.gives.first().ok_or(NotImproved::NotForIt)?;
        let level = table.raised(item, (carried, others), (number, level))?;
        Ok(Some((number, level)))
    }

    /// How many items its ingredients accept in all: the fewer, the more precise it is.
    fn accepts(&self) -> usize {
        let each = self.ingredients.iter();
        each.map(|ingredient| ingredient.items.len()).sum()
    }
}

impl Grid<'_> {
    /// Where what is laid stands: its left, its top, its width and its height; `None` for an empty grid.
    fn used(&self) -> Option<(usize, usize, usize, usize)> {
        let mut around: Option<(usize, usize, usize, usize)> = None;
        for (place, _) in (self.places.iter().enumerate()).filter(|(_, laid)| laid.is_some()) {
            let column = place.checked_rem(self.columns)?;
            let row = place.checked_div(self.columns)?;
            around = Some(match around {
                None => (column, row, column, row),
                Some((left, top, right, bottom)) => (
                    left.min(column),
                    top.min(row),
                    right.max(column),
                    bottom.max(row),
                ),
            });
        }
        let (left, top, right, bottom) = around?;
        Some((left, top, right - left + 1, bottom - top + 1))
    }
}

impl RecipeTable {
    /// What `grid` makes in a place of one of `kinds`: the recipe's number and how it fits. Of several, one
    /// that `may` be made of the very stacks laid there first: [`Laid`] does not say what they carry. Then one with a shape,
    /// then the one that accepts the fewest items, then the first by name. One that may not be made is found only where
    /// none that may be fits, for its maker to say why.
    #[must_use]
    pub fn made_in(
        &self,
        kinds: &[u16],
        grid: Grid<'_>,
        may: impl Fn(&Recipe, &Fit) -> bool,
    ) -> Option<(u16, Fit)> {
        let recipes = (0..=u16::MAX).zip(&self.recipes);
        let made_there =
            recipes.filter(|(_, recipe)| recipe.at.iter().any(|kind| kinds.contains(kind)));
        Self::best(made_there, grid, may)
    }

    /// What `grid` makes of the recipes of those `numbers`, chosen as [`Self::made_in`] does.
    #[must_use]
    pub fn made_among(
        &self,
        numbers: &[u16],
        grid: Grid<'_>,
        may: impl Fn(&Recipe, &Fit) -> bool,
    ) -> Option<(u16, Fit)> {
        let named = numbers.iter();
        let named = named.filter_map(|&number| Some((number, self.get(number)?)));
        Self::best(named, grid, may)
    }

    fn best<'a>(
        recipes: impl Iterator<Item = (u16, &'a Recipe)>,
        grid: Grid<'_>,
        may: impl Fn(&Recipe, &Fit) -> bool,
    ) -> Option<(u16, Fit)> {
        let fitting =
            recipes.filter_map(|(number, recipe)| Some((number, recipe, recipe.fits(grid)?)));
        fitting
            .min_by_key(|(number, recipe, fit)| {
                let (loose, accepts) = (recipe.shape.is_none(), recipe.accepts());
                (!may(recipe, fit), loose, accepts, *number)
            })
            .map(|(number, _, fit)| (number, fit))
    }
}
