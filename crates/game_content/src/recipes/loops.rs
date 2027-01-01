//! Recipes that, made one after the other, give back more than they took, for the content report: nine pieces of one
//! thing that take eight of them make it out of nothing. It may be meant, so it is told and never refused.
//!
//! Only short chains are looked for, each recipe taking what the one before gives. Each is made as often as the next
//! one needs, in whole numbers, and what is left over once it is closed is the gain.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::ItemTypeId;

use super::{ALWAYS, Ingredient, Recipe, RecipeTable};
use crate::blocks::WorkingBlock;
use crate::items::ItemRegistry;
use crate::screens::{ScreenDefs, SlotHolder};

/// The most recipes of one loop.
pub const MAX_LOOP: usize = 4;
/// The most recipes followed from one to the next, all loops together: thousands of recipes that take one another's
/// things have more chains than anybody waits for.
pub const MAX_LOOP_STEPS: u32 = 2_000_000;

/// A loop of recipes that gives more than it takes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Gain {
    /// Each recipe by its number, and how many times it is made, in the order one makes them.
    pub made: Vec<(u16, u128)>,
    /// What is left over, in thousandths of an item.
    pub more: BTreeMap<ItemTypeId, u128>,
    /// What else it takes, in thousandths: a gain all the same, or the price of it.
    pub costs: BTreeMap<ItemTypeId, u128>,
    /// The things that lose uses to it.
    pub wears: BTreeSet<ItemTypeId>,
    /// Whether one of them is only made where something burns.
    pub burns: bool,
    /// Whether it comes each time; otherwise on average, by the chances of what is given.
    pub sure: bool,
}

/// What [`RecipeTable::gains`] found.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Gains {
    pub found: Vec<Gain>,
    /// The chains were too many: there may be others.
    pub cut: bool,
}

/// One recipe of a chain, and what it takes of the one before.
type Link = (u16, ItemTypeId);

/// What is looked for, and how far the search went.
struct Search<'a> {
    recipes: &'a [Recipe],
    /// The recipes that take each item, by their numbers.
    takers: BTreeMap<ItemTypeId, Vec<u16>>,
    burning: &'a BTreeSet<u16>,
    steps: u32,
    /// By the recipes of the loop: a tag of ten things makes ten loops of the same two.
    found: BTreeMap<Vec<u16>, Gain>,
}

impl RecipeTable {
    /// The loops of these recipes that give more than they take, the shortest first, none that has a shorter one in
    /// it. `burning`: the kinds of place where something must burn ([`Self::burning_kinds`]).
    #[must_use]
    pub fn gains(&self, burning: &BTreeSet<u16>) -> Gains {
        self.gains_within(burning, MAX_LOOP_STEPS)
    }

    pub(super) fn gains_within(&self, burning: &BTreeSet<u16>, steps: u32) -> Gains {
        let mut takers: BTreeMap<ItemTypeId, Vec<u16>> = BTreeMap::new();
        for (number, recipe) in (0..=u16::MAX).zip(&self.recipes) {
            let taken = recipe.ingredients.iter().filter(|one| one.wears == 0);
            let items: BTreeSet<ItemTypeId> = taken.flat_map(|one| &one.items).copied().collect();
            for item in items {
                takers.entry(item).or_default().push(number);
            }
        }
        let mut search = Search {
            recipes: &self.recipes,
            takers,
            burning,
            steps,
            found: BTreeMap::new(),
        };
        for (number, recipe) in (0..=u16::MAX).zip(&self.recipes) {
            // What gives back all it takes needs no other to close it.
            let first = recipe.ingredients.first().and_then(|one| one.items.first());
            if let Some(&item) = first {
                search.close(&[(number, None)], item);
            }
            search.follow(&mut vec![(number, None)], recipe);
        }
        let cut = search.steps == 0;
        let mut found: Vec<(Vec<u16>, Gain)> = search.found.into_iter().collect();
        found.sort_by_key(|(recipes, _)| recipes.len());
        let mut kept: Vec<(Vec<u16>, Gain)> = Vec::new();
        for (recipes, gain) in found {
            let has = |one: &[u16]| one.iter().all(|recipe| recipes.contains(recipe));
            if !kept.iter().any(|(shorter, _)| has(shorter)) {
                kept.push((recipes, gain));
            }
        }
        Gains {
            found: kept.into_iter().map(|(_, gain)| gain).collect(),
            cut,
        }
    }

    /// The kinds of place where a recipe is only made while something burns: blocks that work with fuel are of
    /// them, and no grid nor block that works without.
    #[must_use]
    pub fn burning_kinds<'a>(
        &self,
        screens: &ScreenDefs,
        works: impl IntoIterator<Item = &'a WorkingBlock>,
    ) -> BTreeSet<u16> {
        let groups = screens.iter().flat_map(|(_, screen)| &screen.slots);
        let grids = groups.filter(|group| group.from == SlotHolder::Grid);
        let mut free: BTreeSet<u16> = grids.flat_map(|grid| self.kinds_of(grid)).collect();
        let mut burning = BTreeSet::new();
        for work in works {
            let kinds = work.makes.iter().filter_map(|name| self.kind(name));
            if work.fuel.is_some() {
                burning.extend(kinds);
            } else {
                free.extend(kinds);
            }
        }
        burning.retain(|kind| !free.contains(kind));
        burning
    }

    /// What [`Self::gains`] finds, one line for each loop.
    #[must_use]
    pub fn gain_notes(&self, items: &ItemRegistry, burning: &BTreeSet<u16>) -> Vec<String> {
        let gains = self.gains(burning);
        let mut notes: Vec<String> = (gains.found.iter())
            .map(|gain| self.gain_note(gain, items))
            .collect();
        if gains.cut {
            notes.push(format!(
                "recipes that give more than they take: the search stopped after {MAX_LOOP_STEPS} steps, there may be others"
            ));
        }
        notes
    }

    fn gain_note(&self, gain: &Gain, items: &ItemRegistry) -> String {
        let name = |item: &ItemTypeId| items.get(*item).map_or("", |item| item.name.as_str());
        let some = |of: &BTreeMap<ItemTypeId, u128>| {
            let each = of
                .iter()
                .map(|(item, count)| format!("{} `{}`", thousandths(*count), name(item)));
            each.collect::<Vec<_>>().join(", ")
        };
        let made = gain.made.iter().map(|&(number, times)| {
            let recipe = self.get(number).map_or("", |recipe| recipe.name.as_str());
            match times {
                1 => format!("`{recipe}`"),
                _ => format!("`{recipe}` {times} times"),
            }
        });
        let made = made.collect::<Vec<_>>().join(", then ");
        let average = if gain.sure { "" } else { " on average" };
        let mut note = format!("{made}: {} more than it takes{average}", some(&gain.more));
        if !gain.costs.is_empty() {
            note.push_str(&format!(", for {}", some(&gain.costs)));
        }
        if !gain.wears.is_empty() {
            let worn: Vec<String> = (gain.wears.iter())
                .map(|item| format!("`{}`", name(item)))
                .collect();
            note.push_str(&format!(", and it wears {}", worn.join(", ")));
        }
        if gain.burns {
            note.push_str(", and what burns meanwhile");
        }
        note
    }
}

impl Search<'_> {
    /// Goes on from `last`, the last recipe of `chain`, whose first takes whatever closes it.
    fn follow(&mut self, chain: &mut Vec<(u16, Option<ItemTypeId>)>, last: &Recipe) {
        let (Some(&(first, _)), recipes) = (chain.first(), self.recipes) else {
            return;
        };
        let given: BTreeSet<ItemTypeId> = last.gives.iter().map(|&(item, _)| item).collect();
        for item in given {
            // Looked at one by one: the list is only read, and `self` is written below.
            let takers = self.takers.get(&item).map_or(0, Vec::len);
            for at in 0..takers {
                let taker = (self.takers.get(&item)).and_then(|takers| takers.get(at).copied());
                let Some(taker) = taker else {
                    continue;
                };
                if self.steps == 0 {
                    return;
                }
                self.steps -= 1;
                if taker == first {
                    self.close(chain, item);
                } else if taker > first
                    && chain.len() < MAX_LOOP
                    && !chain.iter().any(|&(one, _)| one == taker)
                    && let Some(recipe) = recipes.get(usize::from(taker))
                {
                    chain.push((taker, Some(item)));
                    self.follow(chain, recipe);
                    chain.pop();
                }
            }
        }
    }

    /// Keeps the loop that `chain` makes, its last recipe giving `item` to its first, if it gains by it.
    fn close(&mut self, chain: &[(u16, Option<ItemTypeId>)], item: ItemTypeId) {
        let links: Vec<Link> = (chain.iter())
            .map(|&(number, takes)| (number, takes.unwrap_or(item)))
            .collect();
        let mut recipes: Vec<u16> = links.iter().map(|&(number, _)| number).collect();
        recipes.sort_unstable();
        let known = self.found.get(&recipes);
        if known.is_some_and(|known| known.sure && known.costs.is_empty()) {
            return;
        }
        let gain = [true, false]
            .into_iter()
            .find_map(|sure| self.fewest(&links, sure));
        if let Some(gain) = gain
            && known.is_none_or(|known| {
                (gain.sure, gain.costs.is_empty()) > (known.sure, known.costs.is_empty())
            })
        {
            self.found.insert(recipes, gain);
        }
    }

    /// The gain of `links`, begun where the fewest crafts show it.
    fn fewest(&self, links: &[Link], sure: bool) -> Option<Gain> {
        let begun = (0..links.len()).filter_map(|first| {
            let mut links = links.to_vec();
            links.rotate_left(first);
            self.gain(&links, sure)
        });
        begun.min_by_key(|gain| gain.made.iter().map(|&(_, times)| times).sum::<u128>())
    }

    /// What `links` leave over, each made as often as the next one needs; `None` when they gain nothing, or count past
    /// what numbers hold.
    fn gain(&self, links: &[Link], sure: bool) -> Option<Gain> {
        let recipes: Vec<&Recipe> = (links.iter())
            .map(|&(number, _)| self.recipes.get(usize::from(number)))
            .collect::<Option<_>>()?;
        let mut times: Vec<u128> = vec![1];
        for (at, (&recipe, &(_, item))) in recipes.iter().zip(links).enumerate().skip(1) {
            let before = *recipes.get(at - 1)?;
            let given = times.last()?.checked_mul(given(before, item, sure))?;
            let taken = taken(recipe, item);
            if given == 0 || taken == 0 {
                return None;
            }
            let shared = divisor(given, taken);
            for before in &mut times {
                *before = before.checked_mul(taken / shared)?;
            }
            times.push(given / shared);
        }
        let all = times.iter().copied().fold(0, divisor).max(1);
        for times in &mut times {
            *times /= all;
        }

        let loops: BTreeSet<ItemTypeId> = links.iter().map(|&(_, item)| item).collect();
        let mut left: BTreeMap<ItemTypeId, i128> = BTreeMap::new();
        let mut add = |item: ItemTypeId, count: u128, times: u128, gives: bool| {
            let count = i128::try_from(count.checked_mul(times)?).ok()?;
            let sum = left.entry(item).or_default();
            *sum = sum.checked_add(if gives { count } else { -count })?;
            Some(())
        };
        let mut wears = BTreeSet::new();
        for ((&recipe, &(_, enters)), &times) in recipes.iter().zip(links).zip(&times) {
            for (which, &(item, count)) in recipe.gives.iter().enumerate() {
                add(item, chance_of(recipe, which, count, sure), times, true)?;
            }
            for (ingredient, count) in each_taken(recipe) {
                let item = picked(ingredient, enters, &loops)?;
                if ingredient.wears > 0 {
                    wears.insert(item);
                    continue;
                }
                add(item, count, times, false)?;
                if let Some(leaves) = ingredient.leaves {
                    add(leaves, count, times, true)?;
                }
            }
        }
        let of_loop = |item: &ItemTypeId| left.get(item).copied().unwrap_or(0);
        if loops.iter().any(|item| of_loop(item) < 0) {
            return None;
        }
        let side = |gains: bool| -> BTreeMap<ItemTypeId, u128> {
            let each = (left.iter()).filter(|(_, count)| **count != 0 && (**count > 0) == gains);
            each.map(|(&item, count)| (item, count.unsigned_abs()))
                .collect()
        };
        let (more, costs) = (side(true), side(false));
        // With something else put in, a by-product is what the recipes are for: the loop's own things must grow.
        let gains = if costs.is_empty() {
            !more.is_empty()
        } else {
            loops.iter().any(|item| of_loop(item) > 0)
        };
        gains.then(|| Gain {
            made: links.iter().map(|&(number, _)| number).zip(times).collect(),
            more,
            costs,
            wears,
            burns: (recipes.iter())
                .any(|recipe| recipe.at.iter().all(|kind| self.burning.contains(kind))),
            sure,
        })
    }
}

/// How many of its `gives` numbered `which`, `count` of them, comes: in thousandths, and none when it is not `sure`.
fn chance_of(recipe: &Recipe, which: usize, count: u16, sure: bool) -> u128 {
    match recipe.chance(which) {
        chance if sure && chance < ALWAYS => 0,
        chance => u128::from(count) * u128::from(chance),
    }
}

/// How many of `item` the recipe gives, in thousandths.
fn given(recipe: &Recipe, item: ItemTypeId, sure: bool) -> u128 {
    let each = recipe.gives.iter().enumerate();
    each.filter(|&(_, &(given, _))| given == item)
        .map(|(which, &(_, count))| chance_of(recipe, which, count, sure))
        .sum()
}

/// Each thing the recipe takes with how many in all its places, in thousandths.
fn each_taken(recipe: &Recipe) -> impl Iterator<Item = (&Ingredient, u128)> {
    recipe.ingredients.iter().enumerate().map(|(at, one)| {
        let places = match &recipe.shape {
            Some(shape) => {
                let laid = shape.places.iter();
                laid.filter(|&&laid| usize::from(laid) == at + 1).count()
            }
            None => 1,
        };
        let count = u128::from(one.count) * u128::from(ALWAYS);
        (one, count * places as u128)
    })
}

/// How many of `item` the recipe takes when it is given that wherever it may be, in thousandths.
fn taken(recipe: &Recipe, item: ItemTypeId) -> u128 {
    each_taken(recipe)
        .filter(|(one, _)| one.wears == 0 && one.items.contains(&item))
        .map(|(_, count)| count)
        .sum()
}

/// What is put where `ingredient` is asked, in a recipe that `enters` leads to: that, another thing of the loop, or the
/// first it accepts.
fn picked(
    ingredient: &Ingredient,
    enters: ItemTypeId,
    loops: &BTreeSet<ItemTypeId>,
) -> Option<ItemTypeId> {
    let accepted = |item: &&ItemTypeId| ingredient.items.contains(item);
    let own = [enters];
    let mut known = own.iter().chain(loops).filter(accepted);
    known.next().or(ingredient.items.first()).copied()
}

/// The greatest number that divides both.
fn divisor(a: u128, b: u128) -> u128 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// A count of thousandths as one reads it: `3`, `0.5`.
fn thousandths(count: u128) -> String {
    let (whole, part) = (count / 1000, count % 1000);
    if part == 0 {
        return whole.to_string();
    }
    let part = format!("{part:03}");
    format!("{whole}.{}", part.trim_end_matches('0'))
}
