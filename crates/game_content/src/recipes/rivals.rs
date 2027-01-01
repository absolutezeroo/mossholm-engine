//! The recipes that one grid makes alike, for the content report: which of them is made is settled
//! ([`RecipeTable::made_in`]), but an author has to know that the other is not.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::ItemTypeId;

use super::{Grid, Ingredient, Laid, Recipe, RecipeShape, RecipeTable};
use crate::items::ItemRegistry;
use crate::screens::MAX_GRID_SIDE;

/// Two recipes and a grid that both fit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rivals {
    /// The one that is made there.
    pub made: u16,
    /// The one that is not.
    pub lost: u16,
    /// Whether every grid that the second fits makes the first: it is never made.
    pub never: bool,
    pub columns: usize,
    pub places: Vec<Option<Laid>>,
}

/// What each filled place of a grid is for each of two recipes.
type Pairs<'a> = Vec<(&'a Ingredient, &'a Ingredient)>;

impl RecipeTable {
    /// Every two recipes made in one kind of place that some grid fits both, with that grid. Each two are
    /// told once; for the tools, not for a game that runs.
    #[must_use]
    pub fn rivals(&self, items: &ItemRegistry) -> Vec<Rivals> {
        // Only recipes that fill as many places can fit one grid.
        let mut alike: BTreeMap<usize, Vec<(u16, &Recipe)>> = BTreeMap::new();
        for (number, recipe) in (0..=u16::MAX).zip(&self.recipes) {
            let filled = filled(recipe).len();
            alike.entry(filled).or_default().push((number, recipe));
        }
        let mut rivals = Vec::new();
        for recipes in alike.values() {
            for (at, &one) in recipes.iter().enumerate() {
                let others = recipes.iter().skip(at + 1);
                rivals.extend(others.filter_map(|&other| self.both_fit(one, other, items)));
            }
        }
        rivals.sort_by_key(|rivals| (rivals.made, rivals.lost));
        rivals
    }

    /// What [`Self::rivals`] finds, one line for each two.
    #[must_use]
    pub fn rival_notes(&self, items: &ItemRegistry) -> Vec<String> {
        let name = |number| self.get(number).map_or("", |recipe| recipe.name.as_str());
        let notes = self.rivals(items).into_iter().map(|rivals| {
            let (made, lost) = (name(rivals.made), name(rivals.lost));
            let rows = rivals.places.chunks(rivals.columns.max(1)).map(|row| {
                let row = row.iter().map(|laid| laid_as(*laid, items));
                row.collect::<Vec<_>>().join(" ")
            });
            let grid = rows.collect::<Vec<_>>().join(" / ");
            let lost = if rivals.never {
                format!("`{lost}` never is")
            } else {
                format!("`{lost}` is not")
            };
            format!("the grid [{grid}] fits two recipes: `{made}` is made, {lost}")
        });
        notes.collect()
    }

    fn both_fit(
        &self,
        one: (u16, &Recipe),
        other: (u16, &Recipe),
        items: &ItemRegistry,
    ) -> Option<Rivals> {
        if !one.1.at.iter().any(|kind| other.1.at.contains(kind)) {
            return None;
        }
        let (columns, places) = pairings(one.1, other.1).into_iter().find_map(|pairing| {
            let laid = |(one, other): (&Ingredient, &Ingredient)| serves_both(one, other, items);
            let (columns, places) = pairing.laid(&|one, other| laid((one, other)).is_some())?;
            let places = places.into_iter().map(|pair| pair.and_then(laid));
            Some((columns, places.collect::<Vec<_>>()))
        })?;
        let grid = Grid {
            columns,
            places: &places,
        };
        if one.1.fits(grid).is_none() || other.1.fits(grid).is_none() {
            return None;
        }
        let (made, _) = self.made_among(&[one.0, other.0], grid, |_, _| true)?;
        let ((made, winner), (lost, loser)) = if made == one.0 {
            (one, other)
        } else {
            (other, one)
        };
        Some(Rivals {
            made,
            lost,
            // Of what it can improve no more, the other is made.
            never: hides(winner, loser)
                && (winner.ingredients.iter()).all(|taken| taken.improves.is_none()),
            columns,
            places,
        })
    }
}

/// Whether `winner`, made before `loser` wherever both fit, fits every grid that `loser` does.
fn hides(winner: &Recipe, loser: &Recipe) -> bool {
    if !loser.at.iter().all(|kind| winner.at.contains(kind)) {
        return false;
    }
    // In any order means in every order: no shape fits them all, but for one place alone.
    if winner.shape.is_some() && loser.shape.is_none() && loser.ingredients.len() > 1 {
        return false;
    }
    let ways = [false, true].into_iter();
    let mut ways = ways
        .filter(|&mirrored| !mirrored || loser.shape.as_ref().is_some_and(|shape| shape.mirrored));
    ways.all(|mirrored| {
        let pairings = pairings_of((winner, None), (loser, Some(mirrored)));
        (pairings.into_iter()).any(|pairing| pairing.laid(&covers).is_some())
    })
}

/// Whether `winner` takes all that `loser` does, however little of it there is.
fn covers(winner: &Ingredient, loser: &Ingredient) -> bool {
    let least = if loser.wears > 0 { 1 } else { loser.count };
    let mut each = loser.items.iter();
    (winner.wears > 0 || winner.count <= least)
        && (winner.mends == 0 || loser.mends > 0)
        && each.all(|item| winner.items.binary_search(item).is_ok())
}

/// What may lie in a place that is `one` for a recipe and `other` for another.
fn serves_both(one: &Ingredient, other: &Ingredient, items: &ItemRegistry) -> Option<Laid> {
    let needed = |wanted: &Ingredient| if wanted.wears > 0 { 1 } else { wanted.count };
    let count = needed(one).max(needed(other));
    let accepted: BTreeSet<ItemTypeId> = other.items.iter().copied().collect();
    let mut both = one.items.iter().filter(|item| accepted.contains(item));
    both.find_map(|&item| {
        let kind = items.get(item).filter(|kind| kind.max_stack >= count)?;
        Some(Laid {
            item,
            count,
            uses: kind.uses(),
            worn: one.mends > 0 || other.mends > 0,
        })
    })
}

/// How the places of two recipes may be the same ones.
enum Pairing<'a> {
    /// Each place, for the one and for the other: both have a shape.
    Placed(usize, Vec<Option<(&'a Ingredient, &'a Ingredient)>>),
    /// The places of the first, in the columns of its shape or in rows; what they are for the other is to
    /// be found among `others`.
    Loose {
        columns: usize,
        places: Vec<Option<&'a Ingredient>>,
        others: Vec<&'a Ingredient>,
        /// Whether the first is the second of who asked.
        turned: bool,
    },
}

type Placed<'a> = (usize, Vec<Option<(&'a Ingredient, &'a Ingredient)>>);

impl<'a> Pairing<'a> {
    /// The grid, each place with what it is for each, all of them as `may` says; `None` when there is none.
    fn laid(self, may: &dyn Fn(&Ingredient, &Ingredient) -> bool) -> Option<Placed<'a>> {
        match self {
            Self::Placed(columns, places) => {
                let mut pairs = places.iter().flatten();
                let all = pairs.all(|(one, other)| may(one, other));
                all.then_some((columns, places))
            }
            Self::Loose {
                columns,
                places,
                others,
                turned,
            } => {
                let firsts: Vec<&Ingredient> = places.iter().copied().flatten().collect();
                let pairs = matched(&firsts, &others, &|one, other| {
                    if turned {
                        may(other, one)
                    } else {
                        may(one, other)
                    }
                })?;
                let mut pairs = pairs.into_iter();
                let places = places.into_iter().map(|place| {
                    let (one, other) = place.and_then(|_| pairs.next())?;
                    Some(if turned { (other, one) } else { (one, other) })
                });
                Some((columns, places.collect()))
            }
        }
    }
}

/// Every way the places of `one` may be those of `other`.
fn pairings<'a>(one: &'a Recipe, other: &'a Recipe) -> Vec<Pairing<'a>> {
    pairings_of((one, None), (other, None))
}

/// As [`pairings`], each recipe laid the way it says: mirrored or not, or either when it may be.
fn pairings_of<'a>(
    (one, one_as): (&'a Recipe, Option<bool>),
    (other, other_as): (&'a Recipe, Option<bool>),
) -> Vec<Pairing<'a>> {
    match (&one.shape, &other.shape) {
        (Some(first), Some(second)) => {
            if (first.columns, first.rows()) != (second.columns, second.rows()) {
                return Vec::new();
            }
            let ways = |shape: &RecipeShape, only: Option<bool>| -> Vec<bool> {
                match only {
                    Some(mirrored) => vec![mirrored],
                    None if shape.mirrored => vec![false, true],
                    None => vec![false],
                }
            };
            let mut pairings = Vec::new();
            for first_as in ways(first, one_as) {
                for second_as in ways(second, other_as) {
                    let ones = laid_out(one, first, first_as);
                    let others = laid_out(other, second, second_as);
                    let pairs = ones.into_iter().zip(others).map(|pair| match pair {
                        (Some(one), Some(other)) => Some(Some((one, other))),
                        (None, None) => Some(None),
                        _ => None,
                    });
                    if let Some(places) = pairs.collect() {
                        pairings.push(Pairing::Placed(first.columns.into(), places));
                    }
                }
            }
            pairings
        }
        (_, None) => vec![loose(one, one_as, other, false)],
        (None, Some(_)) => vec![loose(other, other_as, one, true)],
    }
}

/// The places of `first` as its shape has them, or in rows, for `other`, which goes in any order.
fn loose<'a>(
    first: &'a Recipe,
    first_as: Option<bool>,
    other: &'a Recipe,
    turned: bool,
) -> Pairing<'a> {
    let (columns, places) = match &first.shape {
        Some(shape) => (
            usize::from(shape.columns),
            laid_out(first, shape, first_as.unwrap_or(false)),
        ),
        None => (
            first.ingredients.len().clamp(1, MAX_GRID_SIDE.into()),
            first.ingredients.iter().map(Some).collect(),
        ),
    };
    Pairing::Loose {
        columns,
        places,
        others: filled(other),
        turned,
    }
}

/// The ingredient of each place of `recipe`, row by row.
fn laid_out<'a>(
    recipe: &'a Recipe,
    shape: &RecipeShape,
    mirrored: bool,
) -> Vec<Option<&'a Ingredient>> {
    let columns = usize::from(shape.columns);
    let places = (0..shape.places.len()).map(|place| {
        let (row, column) = (place.checked_div(columns)?, place.checked_rem(columns)?);
        let column = if mirrored {
            columns - 1 - column
        } else {
            column
        };
        recipe.ingredients.get(shape.at(column, row)?)
    });
    places.collect()
}

/// What `recipe` takes, once for each place it fills.
fn filled(recipe: &Recipe) -> Vec<&Ingredient> {
    match &recipe.shape {
        Some(shape) => laid_out(recipe, shape, false)
            .into_iter()
            .flatten()
            .collect(),
        None => recipe.ingredients.iter().collect(),
    }
}

/// Each of `ones` with one of `others` of its own, as `may` says; `None` when some has none.
fn matched<'a>(
    ones: &[&'a Ingredient],
    others: &[&'a Ingredient],
    may: &dyn Fn(&Ingredient, &Ingredient) -> bool,
) -> Option<Pairs<'a>> {
    if ones.len() != others.len() {
        return None;
    }
    // For each of `others`, the one of `ones` that has it.
    let mut has: Vec<Option<usize>> = vec![None; others.len()];
    for one in 0..ones.len() {
        let mut seen = vec![false; others.len()];
        if !finds(one, (ones, others), may, &mut has, &mut seen) {
            return None;
        }
    }
    let mut pairs = Vec::with_capacity(ones.len());
    for (one, &ingredient) in ones.iter().enumerate() {
        let other = has.iter().position(|&had| had == Some(one))?;
        pairs.push((ingredient, *others.get(other)?));
    }
    Some(pairs)
}

/// Finds one of `others` for the one of `ones` numbered `one`, those that have one moving if they must.
fn finds(
    one: usize,
    (ones, others): (&[&Ingredient], &[&Ingredient]),
    may: &dyn Fn(&Ingredient, &Ingredient) -> bool,
    has: &mut [Option<usize>],
    seen: &mut [bool],
) -> bool {
    let Some(first) = ones.get(one) else {
        return false;
    };
    for (at, other) in others.iter().enumerate() {
        if seen.get(at).copied().unwrap_or(true) || !may(first, other) {
            continue;
        }
        if let Some(seen) = seen.get_mut(at) {
            *seen = true;
        }
        let free = match has.get(at).copied().flatten() {
            None => true,
            Some(before) => finds(before, (ones, others), may, has, seen),
        };
        if free {
            if let Some(had) = has.get_mut(at) {
                *had = Some(one);
            }
            return true;
        }
    }
    false
}

/// A place as a line tells it: `-` for an empty one.
fn laid_as(laid: Option<Laid>, items: &ItemRegistry) -> String {
    let Some(laid) = laid else {
        return "-".to_owned();
    };
    let name = items.get(laid.item).map_or("?", |kind| kind.name.as_str());
    if laid.count > 1 {
        format!("{} {name}", laid.count)
    } else {
        name.to_owned()
    }
}
