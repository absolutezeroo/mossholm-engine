//! What the grid of the open screen makes (ADR 0092): the client names a recipe, and the server finds
//! again, in the grid as it holds it, all that the recipe takes. Everything is worked out on a copy of the
//! inventory, so that nothing is taken unless what is made has where to go.

use std::cmp::Reverse;
use std::num::NonZeroU16;

use game_content::items::{ItemType, MAX_STACK};
use game_content::recipes::{Fit, Grid, Ingredient, Laid, Recipe};
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack};
use game_protocol::{FIRST_GRID_SLOT, ItemId, SlotRef};
use game_voxel::ItemTypeId;

use super::super::system::{Room, fill};
use super::super::{HeldStack, Inventory, StackData};
use super::{Judge, OpenGrid, Rejected, Side, apply, used};

/// What gives the id of each stack made.
type NewId<'a> = &'a mut dyn FnMut() -> Option<ItemId>;

/// The slot aimed at, and who has it.
type Target<'a> = Option<(Side<'a>, u16)>;

/// What a recipe hands on of one thing it takes: its data and its wear.
#[derive(Clone, Default)]
struct Kept {
    data: Option<StackData>,
    wear: u16,
}

impl Judge<'_> {
    /// The recipe `recipe` made of what lies in the grid, `times` times at most: as many as what lies there
    /// and the room for it all allow, once at least. What it gives first goes `to` one slot or into the
    /// inventory, the rest into the inventory.
    pub(super) fn craft(
        &self,
        (recipe, times, to): (u16, u16, Option<SlotRef>),
        new_id: NewId<'_>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let (grid, recipe) = self.made_here(recipe)?;
        let to = to.map(|to| self.target(to)).transpose()?;
        // What is made never lands on what it is made of.
        if times == 0 || to.is_some_and(|(side, slot)| side.grid_slots().contains(&slot)) {
            return Err(Rejected::Invalid);
        }
        let laid = self.laid(grid)?;
        let laid = Grid {
            columns: usize::from(grid.columns),
            places: &laid,
        };
        let fit = recipe.fits(laid).ok_or(Rejected::Stale)?;
        // One thing hands on what it keeps to one thing.
        let once = recipe.ingredients.iter().any(|taken| taken.keeps_data);
        let most = times.min(if once { 1 } else { fit.times });
        let times = most_that(most, |times| {
            self.make(recipe, &fit, (times, to), &mut any_id)
        })?;
        self.make(recipe, &fit, (times, to), new_id)
    }

    /// What the recipe `recipe` takes, laid in the grid for `times` times, or as many as what the player
    /// holds allows. What lay there goes back first: refused where it has no room.
    pub(super) fn fill_grid(
        &self,
        (recipe, times): (u16, u16),
        new_id: NewId<'_>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let (grid, recipe) = self.made_here(recipe)?;
        let places = places(recipe, grid).ok_or(Rejected::Invalid)?;
        if times == 0 {
            return Err(Rejected::Invalid);
        }
        let mut emptied = self.making();
        for slot in self.own().grid_slots() {
            self.take_back(&mut emptied, slot)?;
        }
        let pools = self.pools(&emptied);
        let times = most_that(times.min(MAX_STACK), |times| chosen(&pools, &places, times))?;
        Self::lay(emptied, &pools, &places, times, new_id)
    }

    /// The open grid and the recipe of that number, if the one makes the other.
    fn made_here(&self, recipe: u16) -> Result<(&OpenGrid, &Recipe), Rejected> {
        let grid = self.rules.grid.ok_or(Rejected::Invalid)?;
        let recipe = (self.rules.recipes)
            .and_then(|recipes| recipes.get(recipe))
            .filter(|recipe| recipe.at.iter().any(|kind| grid.kinds.contains(kind)));
        Ok((grid, recipe.ok_or(Rejected::Invalid)?))
    }

    fn item(&self, name: &str) -> Option<(ItemTypeId, &ItemType)> {
        let id = self.rules.items.id_of(name)?;
        Some((id, self.rules.items.get(id)?))
    }

    /// The grid as its recipes look at it. Refused with a stack of a type the content lost, or one that
    /// holds stacks, which nothing destroys.
    fn laid(&self, grid: &OpenGrid) -> Result<Vec<Option<Laid>>, Rejected> {
        let places = (0..grid.count).map(|place| {
            let Some(held) = self.inventory.get(FIRST_GRID_SLOT.saturating_add(place)) else {
                return Ok(None);
            };
            let (item, kind) = self.item(&held.name).ok_or(Rejected::Invalid)?;
            if held.holds_stacks() {
                return Err(Rejected::Invalid);
            }
            Ok(Some(Laid {
                item,
                count: held.quantity.get(),
                uses: kind.durability.map(|uses| uses.saturating_sub(held.wear)),
            }))
        });
        places.collect()
    }

    fn making(&self) -> Making {
        Making {
            owner: self.rules.owner,
            slots: self.rules.slots,
            held: self.inventory.clone(),
            ops: Vec::new(),
        }
    }

    /// The operations that make `recipe` so many times.
    fn make(
        &self,
        recipe: &Recipe,
        fit: &Fit,
        (times, to): (u16, Target<'_>),
        new_id: NewId<'_>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let items = self.rules.items;
        let mut making = self.making();
        let mut kept = Kept::default();
        let mut left = Vec::new();
        for &(place, wanted) in &fit.taken {
            let wanted = recipe.ingredients.get(wanted).ok_or(Rejected::Invalid)?;
            let slot = grid_slot(place).ok_or(Rejected::Invalid)?;
            let (from, stack) = making.stack(slot).ok_or(Rejected::Stale)?;
            if wanted.keeps_data {
                kept = Kept {
                    data: stack.data.clone(),
                    wear: stack.wear,
                };
            }
            let op = match NonZeroU16::new(wanted.wears.saturating_mul(times)) {
                // Stacked before its type had uses: they are not one tool, and wear is of one.
                Some(_) if from.quantity != NonZeroU16::MIN => return Err(Rejected::Invalid),
                Some(by) => {
                    let uses = self.item(&stack.name).and_then(|(_, kind)| kind.durability);
                    used(from, (stack.wear, uses.ok_or(Rejected::Invalid)?), by)
                }
                None => ItemOp::Destroy {
                    from,
                    count: (wanted.count.checked_mul(times))
                        .and_then(NonZeroU16::new)
                        .filter(|count| *count <= from.quantity)
                        .ok_or(Rejected::Stale)?,
                },
            };
            making.does(op);
            if let Some(leaves) = wanted.leaves {
                left.push((slot, leaves, u32::from(wanted.count) * u32::from(times)));
            }
        }
        for (slot, item, mut count) in left {
            let kind = items.get(item).ok_or(Rejected::Invalid)?;
            // In its place when that is empty now, for the next to be made.
            if making.held.get(slot).is_none()
                && let Some(here) = part(kind.max_stack, count)
            {
                making.create(making.at(slot), (kind, here), Kept::default(), new_id)?;
                count -= u32::from(here.get());
            }
            making.gives(kind, count, new_id)?;
        }
        for (number, &(item, count)) in recipe.gives.iter().enumerate() {
            let kind = items.get(item).ok_or(Rejected::Invalid)?;
            let count = u32::from(count) * u32::from(times);
            let kept = std::mem::take(&mut kept);
            if let Some(to) = to.filter(|_| number == 0) {
                making.gives_to(to, (kind, count), kept, new_id)?;
            } else if kept.is_nothing() {
                making.gives(kind, count, new_id)?;
            } else {
                let slot = (making.held.free_slot(making.slots)).ok_or(Rejected::NoRoom)?;
                let to = (self.own(), slot);
                making.gives_to(to, (kind, count), kept, new_id)?;
            }
        }
        Ok(making.ops)
    }

    /// The stack of the grid in `slot` back in the inventory, all of it.
    fn take_back(&self, making: &mut Making, slot: u16) -> Result<(), Rejected> {
        let Some((mut from, held)) = making.stack(slot) else {
            return Ok(());
        };
        let held = held.clone();
        for into in 0..making.slots {
            let Some((there, other)) = making.stack(into) else {
                continue;
            };
            if !held.stacks_with(other) {
                continue;
            }
            let Some(count) = self.fitting(other, from.quantity) else {
                continue;
            };
            making.does(ItemOp::Merge {
                from,
                into: there,
                count,
            });
            let Some(left) = NonZeroU16::new(from.quantity.get().saturating_sub(count.get()))
            else {
                return Ok(());
            };
            from.quantity = left;
        }
        let free = (making.held.free_slot(making.slots)).ok_or(Rejected::NoRoom)?;
        let to = making.at(free);
        making.does(ItemOp::Move { from, to });
        Ok(())
    }

    /// The stacks a grid may be filled from, by kind, the kind held first in front. Only those that carry
    /// nothing.
    fn pools(&self, making: &Making) -> Vec<Pool> {
        let mut pools: Vec<Pool> = Vec::new();
        for (slot, held) in making.held.iter().filter(|(slot, _)| *slot < making.slots) {
            if !held.is_plain() {
                continue;
            }
            let of_kind = |pool: &&mut Pool| pool.kind.stacks_with(held);
            if let Some(pool) = pools.iter_mut().find(of_kind) {
                pool.stacks.push((held.quantity, Reverse(slot)));
            } else if let Some((item, kind)) = self.item(&held.name) {
                pools.push(Pool {
                    item,
                    max_stack: kind.max_stack,
                    kind: held.clone(),
                    stacks: vec![(held.quantity, Reverse(slot))],
                });
            }
        }
        for pool in &mut pools {
            pool.stacks.sort_unstable();
        }
        pools
    }

    /// The operations that lay in an empty grid what `places` say, for so many times: in each place items
    /// of one kind, out of its smallest stacks first.
    fn lay(
        mut making: Making,
        pools: &[Pool],
        places: &[(u16, &Ingredient)],
        times: u16,
        new_id: NewId<'_>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let chosen = chosen(pools, places, times)?;
        for (&(to, wanted), pool) in places.iter().zip(chosen) {
            let mut left = laid_of(wanted, times);
            for &(_, Reverse(slot)) in &pool.stacks {
                // Gone to a place served before.
                let Some((from, _)) = making.stack(slot) else {
                    continue;
                };
                let Some(count) = part(from.quantity.get(), left) else {
                    break;
                };
                let op = match making.stack(to) {
                    Some((into, _)) => ItemOp::Merge { from, into, count },
                    None if count == from.quantity => ItemOp::Move {
                        from,
                        to: making.at(to),
                    },
                    None => ItemOp::Split {
                        from,
                        count,
                        into: new_id().ok_or(Rejected::NoIds)?,
                        to: making.at(to),
                    },
                };
                making.does(op);
                left -= u32::from(count.get());
            }
        }
        Ok(making.ops)
    }
}

/// The stacks of one kind in the inventory.
struct Pool {
    item: ItemTypeId,
    max_stack: u16,
    /// One of them.
    kind: HeldStack,
    /// How many each holds and its slot, the smallest first.
    stacks: Vec<(NonZeroU16, Reverse<u16>)>,
}

/// How many items lie in a place of `wanted` for so many times.
fn laid_of(wanted: &Ingredient, times: u16) -> u32 {
    if wanted.wears > 0 {
        1
    } else {
        u32::from(wanted.count) * u32::from(times)
    }
}

/// Which of `pools` serves each of `places` for so many times: of the kinds it accepts, the one there is the
/// most of, the first of as many. Counts alone, so that looking for how many times can be paid costs little.
fn chosen<'a>(
    pools: &'a [Pool],
    places: &[(u16, &Ingredient)],
    times: u16,
) -> Result<Vec<&'a Pool>, Rejected> {
    let total = |pool: &Pool| -> u32 {
        let counts = pool.stacks.iter().map(|(count, _)| u32::from(count.get()));
        counts.sum()
    };
    let mut left: Vec<(&Pool, u32)> = pools.iter().map(|pool| (pool, total(pool))).collect();
    let serves = |&(_, wanted): &(u16, &Ingredient)| -> Result<&'a Pool, Rejected> {
        let count = laid_of(wanted, times);
        let accepted = left.iter_mut().rev().filter(|(pool, left)| {
            *left >= count
                && u32::from(pool.max_stack) >= count
                && wanted.items.binary_search(&pool.item).is_ok()
        });
        let (pool, left) = accepted
            .max_by_key(|(_, left)| *left)
            .ok_or(Rejected::Lacking)?;
        *left -= count;
        Ok(*pool)
    };
    places.iter().map(serves).collect()
}

/// An inventory as the operations worked out so far leave it.
#[derive(Clone)]
struct Making {
    owner: ItemOwner,
    slots: u16,
    held: Inventory,
    ops: Vec<ItemOp>,
}

impl Making {
    fn at(&self, slot: u16) -> ItemSlot {
        ItemSlot {
            owner: self.owner,
            slot,
        }
    }

    /// What lies in `slot`, as an operation names it.
    fn stack(&self, slot: u16) -> Option<(Stack, &HeldStack)> {
        let held = self.held.get(slot)?;
        let stack = Stack {
            item: held.item,
            at: self.at(slot),
            quantity: held.quantity,
        };
        Some((stack, held))
    }

    fn does(&mut self, op: ItemOp) {
        // One on the open container alone changes nothing of the player's.
        if op.owners() == [self.owner; 2] {
            apply(&mut self.held, &op);
        }
        self.ops.push(op);
    }

    /// A new stack in the empty slot `at`, with what it is handed on.
    fn create(
        &mut self,
        at: ItemSlot,
        (kind, quantity): (&ItemType, NonZeroU16),
        kept: Kept,
        new_id: NewId<'_>,
    ) -> Result<(), Rejected> {
        let stack = Stack {
            item: new_id().ok_or(Rejected::NoIds)?,
            at,
            quantity,
        };
        let name = kind.name.clone();
        self.does(ItemOp::Create { stack, name });
        if let Some(data) = kept.data {
            let data = Some(data.bytes().into());
            self.does(ItemOp::SetData { from: stack, data });
        }
        // It has a use left, however worn the other was.
        let worn = (kind.durability).map_or(0, |uses| kept.wear.min(uses.saturating_sub(1)));
        if let Some(by) = NonZeroU16::new(worn) {
            let (from, wear) = (stack, 0);
            self.does(ItemOp::Wear { from, wear, by });
        }
        Ok(())
    }

    /// `count` new items in the inventory: onto the stacks that take them, then in the free slots.
    fn gives(&mut self, kind: &ItemType, count: u32, new_id: NewId<'_>) -> Result<(), Rejected> {
        if count == 0 {
            return Ok(());
        }
        let room = Room {
            owner: self.owner,
            merge_below: self.slots,
            free_below: self.slots,
        };
        let new = (kind, None);
        match fill(&mut self.ops, new_id, &mut self.held, room, new, count) {
            Ok(given) if given == count => Ok(()),
            _ => Err(Rejected::NoRoom),
        }
    }

    /// `count` new items in one slot, all of them.
    fn gives_to(
        &mut self,
        (side, slot): (Side<'_>, u16),
        (kind, count): (&ItemType, u32),
        kept: Kept,
        new_id: NewId<'_>,
    ) -> Result<(), Rejected> {
        let there = if side.owner == self.owner {
            self.held.get(slot)
        } else {
            side.inventory.get(slot)
        };
        let room = match there {
            None => kind.max_stack,
            Some(other) if kept.is_nothing() && other.takes_new(&kind.name, None) => {
                kind.max_stack.saturating_sub(other.quantity.get())
            }
            Some(_) => 0,
        };
        let all = part(room, count).filter(|all| u32::from(all.get()) == count);
        let count = all.ok_or(Rejected::NoRoom)?;
        match there {
            Some(other) => {
                let into = side.stack(slot, other);
                self.does(ItemOp::Add { into, count });
                Ok(())
            }
            None => self.create(side.at(slot), (kind, count), kept, new_id),
        }
    }
}

impl Kept {
    fn is_nothing(&self) -> bool {
        self.data.is_none() && self.wear == 0
    }
}

/// An id for what is worked out and not done.
fn any_id() -> Option<ItemId> {
    ItemId::new(u64::MAX)
}

/// The largest number up to `most` that `works`, or why 1 does not.
fn most_that<T>(
    most: u16,
    mut works: impl FnMut(u16) -> Result<T, Rejected>,
) -> Result<u16, Rejected> {
    if works(most).is_ok() {
        return Ok(most);
    }
    works(1)?;
    let (mut least, mut past) = (1, most);
    while past.saturating_sub(least) > 1 {
        let middle = least + (past - least) / 2;
        if works(middle).is_ok() {
            least = middle;
        } else {
            past = middle;
        }
    }
    Ok(least)
}

/// As much of `count` as `room` holds, `None` for nothing.
fn part(room: u16, count: u32) -> Option<NonZeroU16> {
    super::super::system::part(room, count)
}

/// The player's slot of the place `place` of its grid.
fn grid_slot(place: usize) -> Option<u16> {
    FIRST_GRID_SLOT.checked_add(u16::try_from(place).ok()?)
}

/// Where each thing `recipe` takes goes in `grid`, from its top left, the ones that accept the fewest items
/// first; `None` when it is too small.
fn places<'a>(recipe: &'a Recipe, grid: &OpenGrid) -> Option<Vec<(u16, &'a Ingredient)>> {
    let places = recipe.places_in(usize::from(grid.columns), usize::from(grid.count))?;
    let named = |(place, wanted): (usize, usize)| {
        Some((grid_slot(place)?, recipe.ingredients.get(wanted)?))
    };
    let mut places: Vec<_> = places.into_iter().map(named).collect::<Option<_>>()?;
    places.sort_by_key(|(_, wanted)| wanted.items.len());
    Some(places)
}

#[cfg(test)]
mod tests;
