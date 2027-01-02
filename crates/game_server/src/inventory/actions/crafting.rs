//! What the grid of the open screen makes (ADR 0092): the client names a recipe, and the server finds
//! again, in the grid as it holds it, all that the recipe takes. Everything is worked out on a copy of the
//! inventory, so that nothing is taken unless what is made has where to go.

use std::cmp::Reverse;
use std::num::NonZeroU16;
use std::ops::Range;

use game_content::items::{ItemRegistry, ItemType, MAX_STACK};
use game_content::recipes::{Fit, Grid, Ingredient, Laid, Recipe};
use game_persistence::{ItemOp, ItemOwner, ItemSlot, MAX_STACK_DATA_LEN, RealmId, Stack};
use game_protocol::{FIRST_GRID_SLOT, ItemId, RecipeStop, SlotRef};
use game_voxel::{BlockPos, ItemTypeId};

use super::super::chances::Drawn;
use super::super::improved::improved;
use super::super::system::{Refused, Room, fill};
use super::super::{HeldStack, Inventory, StackData};
use super::{Judge, Made, OpenGrid, Rejected, Side, apply, used};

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
    /// inventory, the rest into the inventory. The operations, and how many times.
    pub(super) fn craft(
        &self,
        (recipe, times, to): (u16, u16, Option<SlotRef>),
        new_id: NewId<'_>,
    ) -> Result<(Vec<ItemOp>, Made), Rejected> {
        let asked = times;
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
            self.make(recipe, &fit, (times, to), Drawn::ALL, &mut any_id)
        })?;
        let ops = self.make(recipe, &fit, (times, to), self.rules.drawn, new_id)?;
        let stop = if times < most {
            Some(RecipeStop::NoRoom)
        } else {
            (times < asked && !once).then_some(RecipeStop::Lacking)
        };
        Ok((ops, Made { times, stop }))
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
        named(self.rules.items, name)
    }

    /// The grid as its recipes look at it. Refused with a stack of a type the content lost, or one that
    /// holds stacks, which nothing destroys.
    fn laid(&self, grid: &OpenGrid) -> Result<Vec<Option<Laid>>, Rejected> {
        let slots = (0..grid.count).map(|place| FIRST_GRID_SLOT.saturating_add(place));
        laid(self.inventory, slots, self.rules.items)
    }

    fn making(&self) -> Making {
        Making {
            owner: self.rules.owner,
            first: 0,
            slots: self.rules.slots,
            held: self.inventory.clone(),
            ops: Vec::new(),
        }
    }

    /// The operations that make `recipe` so many times, giving what is `drawn`.
    fn make(
        &self,
        recipe: &Recipe,
        fit: &Fit,
        (times, to): (u16, Target<'_>),
        drawn: Drawn,
        new_id: NewId<'_>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let items = self.rules.items;
        let mut making = self.making();
        let (mut kept, left) =
            making.takes(items, (recipe, fit, times), grid_slot, &mut *new_id)?;
        for (item, count) in left {
            let kind = items.get(item).ok_or(Rejected::Invalid)?;
            making.gives(kind, count, new_id)?;
        }
        for (number, &(item, count)) in recipe.gives.iter().enumerate() {
            let kind = items.get(item).ok_or(Rejected::Invalid)?;
            let given = drawn.times(number, recipe.chance(number), times);
            let count = u32::from(count) * u32::from(given);
            let kept = std::mem::take(&mut kept);
            if count == 0 {
                continue;
            }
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
            let Some(count) = self.fitting(&self.own(), other, from.quantity) else {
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

/// What lies in `slots`, as recipes look at it. Refused with a stack of a type the content lost, or one that
/// holds stacks, which nothing destroys.
fn laid(
    held: &Inventory,
    slots: impl Iterator<Item = u16>,
    items: &ItemRegistry,
) -> Result<Vec<Option<Laid>>, Rejected> {
    let places = slots.map(|slot| {
        let Some(held) = held.get(slot) else {
            return Ok(None);
        };
        let (item, kind) = named(items, &held.name).ok_or(Rejected::Invalid)?;
        if held.holds_stacks() {
            return Err(Rejected::Invalid);
        }
        Ok(Some(Laid {
            item,
            count: held.quantity.get(),
            uses: kind.uses().map(|uses| uses.saturating_sub(held.wear)),
            worn: held.wear > 0,
        }))
    });
    places.collect()
}

fn named<'a>(items: &'a ItemRegistry, name: &str) -> Option<(ItemTypeId, &'a ItemType)> {
    let id = items.id_of(name)?;
    Some((id, items.get(id)?))
}

/// A block that makes recipes by itself (ADR 0092): out of some of its slots, into others.
pub(in crate::inventory) struct Bench<'a> {
    pub(in crate::inventory) realm: RealmId,
    pub(in crate::inventory) cell: BlockPos,
    pub(in crate::inventory) items: &'a ItemRegistry,
    pub(in crate::inventory) input: Range<u16>,
    pub(in crate::inventory) output: Range<u16>,
}

/// What a bench does at once: the operations, and what it holds after them.
type Done = (Vec<ItemOp>, Inventory);

impl Bench<'_> {
    /// What lies in its input; `None` with something there that no recipe can take.
    pub(in crate::inventory) fn laid(&self, held: &Inventory) -> Option<Vec<Option<Laid>>> {
        laid(held, self.input.clone(), self.items).ok()
    }

    /// The slot of the place `place` of its input.
    fn slot_of(&self, place: usize) -> Option<u16> {
        let slot = self.input.start.checked_add(u16::try_from(place).ok()?)?;
        self.input.contains(&slot).then_some(slot)
    }

    /// Whether the very stack that `recipe` hands on, in the input of what it `held`, lets it: what it carries may be
    /// improved no more.
    pub(in crate::inventory) fn may_hand_on(
        &self,
        held: &Inventory,
        (recipe, fit): (&Recipe, &Fit),
    ) -> bool {
        recipe.handed_on(fit).is_none_or(|(place, wanted)| {
            let stack = self.slot_of(place).and_then(|slot| held.get(slot));
            stack.is_some_and(|stack| handed_on(self.items, (recipe, wanted), stack).is_ok())
        })
    }

    /// `recipe` made once of what `held` has in the input, all or nothing. Of the things it gives, those that are
    /// `drawn`.
    pub(in crate::inventory) fn make(
        &self,
        held: &Inventory,
        (recipe, fit): (&Recipe, &Fit),
        drawn: Drawn,
        new_id: NewId<'_>,
    ) -> Result<Done, Rejected> {
        let mut making = self.making(held);
        let slot_of = |place| self.slot_of(place);
        let (mut kept, left) = making.takes(self.items, (recipe, fit, 1), slot_of, &mut *new_id)?;
        for (item, count) in left {
            let kind = self.items.get(item).ok_or(Rejected::Invalid)?;
            making.gives(kind, count, &mut *new_id)?;
        }
        for (number, &(item, count)) in recipe.gives.iter().enumerate() {
            let kept = std::mem::take(&mut kept);
            if drawn.times(number, recipe.chance(number), 1) == 0 {
                continue;
            }
            let kind = self.items.get(item).ok_or(Rejected::Invalid)?;
            if kept.is_nothing() {
                making.gives(kind, count.into(), &mut *new_id)?;
                continue;
            }
            let free = (self.output.clone()).find(|&slot| making.held.get(slot).is_none());
            let at = making.at(free.ok_or(Rejected::NoRoom)?);
            let count = part(kind.max_stack, count.into()).ok_or(Rejected::Invalid)?;
            making.create(at, (kind, count), kept, &mut *new_id)?;
        }
        Ok((making.ops, making.held))
    }

    /// Whether what `recipe` gives has room, all of it, whatever its chance.
    pub(in crate::inventory) fn has_room(&self, held: &Inventory, made: (&Recipe, &Fit)) -> bool {
        self.make(held, made, Drawn::ALL, &mut any_id).is_ok()
    }

    /// One of what lies in `slot` burnt, `leaves` left in its place if that is empty then, else in the
    /// output: all or nothing.
    pub(in crate::inventory) fn burn(
        &self,
        held: &Inventory,
        (slot, leaves): (u16, Option<ItemTypeId>),
        new_id: NewId<'_>,
    ) -> Result<Done, Rejected> {
        let mut making = self.making(held);
        let (from, _) = making.stack(slot).ok_or(Rejected::Stale)?;
        making.does(ItemOp::Destroy {
            from,
            count: NonZeroU16::MIN,
        });
        if let Some(leaves) = leaves {
            let kind = self.items.get(leaves).ok_or(Rejected::Invalid)?;
            if making.held.get(slot).is_none() {
                let one = (kind, NonZeroU16::MIN);
                making.create(making.at(slot), one, Kept::default(), new_id)?;
            } else {
                making.gives(kind, 1, new_id)?;
            }
        }
        Ok((making.ops, making.held))
    }

    fn making(&self, held: &Inventory) -> Making {
        Making {
            owner: ItemOwner::Block(self.realm, self.cell),
            first: self.output.start,
            slots: self.output.end,
            held: held.clone(),
            ops: Vec::new(),
        }
    }
}

/// Crafting asked without a grid, by a mod's script: what `recipe` takes is found anywhere among the
/// first `from` slots, and what it gives goes in the same inventory.
pub(in crate::inventory) struct Anywhere<'a> {
    pub(in crate::inventory) items: &'a ItemRegistry,
    pub(in crate::inventory) owner: ItemOwner,
    pub(in crate::inventory) from: u16,
    /// What is made joins the stacks of these slots, and else takes the free ones under `free_below`.
    pub(in crate::inventory) merge_below: u16,
    pub(in crate::inventory) free_below: u16,
    /// Of those slots, the ones that take an item of a name.
    pub(in crate::inventory) takes: &'a dyn Fn(u16, &str) -> bool,
}

impl Anywhere<'_> {
    /// `recipe` made `times` times of what `held` has, all or nothing: the operations, and what it holds
    /// after them. Of the things given, those that are `drawn`.
    pub(in crate::inventory) fn make(
        &self,
        held: &Inventory,
        (recipe, times): (&Recipe, u16),
        drawn: Drawn,
        new_id: NewId<'_>,
    ) -> Result<Done, Rejected> {
        let mut making = Making {
            owner: self.owner,
            first: 0,
            slots: self.free_below,
            held: held.clone(),
            ops: Vec::new(),
        };
        let mut kept = Kept::default();
        let mut left = Vec::new();
        // The ones that accept the fewest items are served first.
        let mut wanted: Vec<&Ingredient> = recipe.ingredients.iter().collect();
        wanted.sort_by_key(|wanted| wanted.items.len());
        for wanted in wanted {
            // One thing hands on what it keeps to one thing.
            if wanted.keeps_data && times > 1 {
                return Err(Rejected::Invalid);
            }
            self.take(&mut making, (recipe, wanted), times, &mut kept)?;
            if let Some(leaves) = wanted.leaves {
                left.push((leaves, u32::from(wanted.count) * u32::from(times)));
            }
        }
        for (item, count) in left {
            self.give(&mut making, item, count, &mut *new_id)?;
        }
        for (number, &(item, count)) in recipe.gives.iter().enumerate() {
            let kept = std::mem::take(&mut kept);
            let given = drawn.times(number, recipe.chance(number), times);
            let mut count = u32::from(count) * u32::from(given);
            if count == 0 {
                continue;
            }
            if !kept.is_nothing() {
                let kind = self.items.get(item).ok_or(Rejected::Invalid)?;
                let free = (0..self.free_below).find(|&slot| {
                    making.held.get(slot).is_none() && (self.takes)(slot, &kind.name)
                });
                let at = making.at(free.ok_or(Rejected::NoRoom)?);
                let first = part(kind.max_stack, count).ok_or(Rejected::Invalid)?;
                making.create(at, (kind, first), kept, &mut *new_id)?;
                count -= u32::from(first.get());
            }
            self.give(&mut making, item, count, &mut *new_id)?;
        }
        Ok((making.ops, making.held))
    }

    /// Takes what `wanted` takes for so many `times`, out of as many stacks as it needs.
    fn take(
        &self,
        making: &mut Making,
        (recipe, wanted): (&Recipe, &Ingredient),
        times: u16,
        kept: &mut Kept,
    ) -> Result<(), Rejected> {
        let each = if wanted.wears > 0 {
            wanted.wears
        } else {
            wanted.count
        };
        let mut need = u32::from(each) * u32::from(times);
        // Stacks with data are spent by no recipe but one that hands it on.
        let mut found: Vec<(bool, Reverse<u16>, u16)> = (making.held.iter())
            .filter(|(slot, held)| {
                *slot < self.from
                    && !held.holds_stacks()
                    && (held.data.is_none() || wanted.keeps_data)
                    && (wanted.improves.is_none()
                        || handed_on(self.items, (recipe, wanted), held).is_ok())
                    && named(self.items, &held.name).is_some_and(|(item, kind)| {
                        wanted.items.binary_search(&item).is_ok()
                            && (wanted.mends == 0 || held.wear > 0)
                            && (wanted.wears == 0
                                || (kind.uses().is_some_and(|uses| held.wear < uses)
                                    && held.quantity == NonZeroU16::MIN))
                    })
            })
            // One whose data is kept first, then the most worn, then the last slots.
            .map(|(slot, held)| {
                let plain = held.data.is_none() && wanted.keeps_data;
                (plain, Reverse(held.wear), slot)
            })
            .collect();
        found.sort_by_key(|&(plain, wear, slot)| (plain, wear, Reverse(slot)));
        for (_, _, slot) in found {
            if need == 0 {
                break;
            }
            let Some((from, held)) = making.stack(slot) else {
                continue;
            };
            let kind = named(self.items, &held.name).map(|(_, kind)| kind);
            if wanted.keeps_data && kept.is_nothing() {
                *kept = handed_on(self.items, (recipe, wanted), held)?;
            }
            let op = if wanted.wears > 0 {
                let durability = kind.and_then(|kind| kind.durability.as_ref());
                let durability = durability.ok_or(Rejected::Invalid)?;
                let spare = u32::from(durability.max.saturating_sub(held.wear));
                let by = u16::try_from(spare.min(need))
                    .ok()
                    .and_then(NonZeroU16::new);
                let by = by.ok_or(Rejected::Lacking)?;
                need -= u32::from(by.get());
                used(from, (held.wear, durability), by).ok_or(Rejected::Stale)?
            } else {
                let count = part(from.quantity.get(), need).ok_or(Rejected::Lacking)?;
                need -= u32::from(count.get());
                ItemOp::Destroy { from, count }
            };
            making.does(op);
        }
        if need > 0 {
            return Err(Rejected::Lacking);
        }
        Ok(())
    }

    /// `count` new items, onto the stacks that take them, then in the free slots: all of them or none.
    fn give(
        &self,
        making: &mut Making,
        item: ItemTypeId,
        count: u32,
        new_id: NewId<'_>,
    ) -> Result<(), Rejected> {
        if count == 0 {
            return Ok(());
        }
        let kind = self.items.get(item).ok_or(Rejected::Invalid)?;
        let takes = |slot| (self.takes)(slot, &kind.name);
        let room = Room {
            owner: self.owner,
            merge_below: self.merge_below,
            free_below: self.free_below,
            takes: &takes,
        };
        let new = (kind, None);
        match fill(&mut making.ops, new_id, &mut making.held, room, new, count) {
            Ok(given) if given == count => Ok(()),
            Err(Refused::NoIds) => Err(Rejected::NoIds),
            _ => Err(Rejected::NoRoom),
        }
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
                && (wanted.mends == 0 || pool.kind.wear > 0)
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
    /// What is made goes in the slots from `first` up to `slots`.
    first: u16,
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
        if let Some(by) = NonZeroU16::new(kind.made_with(kept.wear)) {
            let (from, wear) = (stack, 0);
            self.does(ItemOp::Wear { from, wear, by });
        }
        Ok(())
    }

    /// Takes what `recipe` takes for so many `times`, each of its places being the slot that `slot_of` says:
    /// what the first thing given is handed on, and what is left of the things taken that has no room in
    /// their places.
    fn takes(
        &mut self,
        items: &ItemRegistry,
        (recipe, fit, times): (&Recipe, &Fit, u16),
        slot_of: impl Fn(usize) -> Option<u16>,
        new_id: NewId<'_>,
    ) -> Result<(Kept, Vec<(ItemTypeId, u32)>), Rejected> {
        let mut kept = Kept::default();
        let mut left = Vec::new();
        for &(place, wanted) in &fit.taken {
            let wanted = recipe.ingredients.get(wanted).ok_or(Rejected::Invalid)?;
            let slot = slot_of(place).ok_or(Rejected::Invalid)?;
            let (from, stack) = self.stack(slot).ok_or(Rejected::Stale)?;
            if wanted.keeps_data {
                kept = handed_on(items, (recipe, wanted), stack)?;
            }
            let op = match NonZeroU16::new(wanted.wears.saturating_mul(times)) {
                // Stacked before its type had uses: they are not one tool, and wear is of one.
                Some(_) if from.quantity != NonZeroU16::MIN => return Err(Rejected::Invalid),
                Some(by) => {
                    let (_, kind) = named(items, &stack.name).ok_or(Rejected::Invalid)?;
                    let durability = kind.durability.as_ref().ok_or(Rejected::Invalid)?;
                    used(from, (stack.wear, durability), by).ok_or(Rejected::Stale)?
                }
                None => ItemOp::Destroy {
                    from,
                    count: (wanted.count.checked_mul(times))
                        .and_then(NonZeroU16::new)
                        .filter(|count| *count <= from.quantity)
                        .ok_or(Rejected::Stale)?,
                },
            };
            self.does(op);
            if let Some(leaves) = wanted.leaves {
                left.push((slot, leaves, u32::from(wanted.count) * u32::from(times)));
            }
        }
        let mut over = Vec::new();
        for (slot, item, mut count) in left {
            let kind = items.get(item).ok_or(Rejected::Invalid)?;
            // In its place when that is empty now, for the next to be made.
            if self.held.get(slot).is_none()
                && let Some(here) = part(kind.max_stack, count)
            {
                self.create(self.at(slot), (kind, here), Kept::default(), &mut *new_id)?;
                count -= u32::from(here.get());
            }
            if count > 0 {
                over.push((item, count));
            }
        }
        Ok((kept, over))
    }

    /// `count` new items in the inventory: onto the stacks that take them, then in the free slots.
    fn gives(&mut self, kind: &ItemType, count: u32, new_id: NewId<'_>) -> Result<(), Rejected> {
        if count == 0 {
            return Ok(());
        }
        let first = self.first;
        let room = Room {
            owner: self.owner,
            merge_below: self.slots,
            free_below: self.slots,
            takes: &|slot| slot >= first,
        };
        let new = (kind, None);
        match fill(&mut self.ops, new_id, &mut self.held, room, new, count) {
            Ok(given) if given == count => Ok(()),
            Err(Refused::NoIds) => Err(Rejected::NoIds),
            // Some went in, and there is a slot for more: no id was left.
            Ok(_) if (first..self.slots).any(|slot| self.held.get(slot).is_none()) => {
                Err(Rejected::NoIds)
            }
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

/// What `wanted` of `recipe` hands on of `stack` to the first thing given: its data, with what the recipe improves, and its
/// wear. Refused when what it is or carries does not let it be improved so.
fn handed_on(
    items: &ItemRegistry,
    (recipe, wanted): (&Recipe, &Ingredient),
    stack: &HeldStack,
) -> Result<Kept, Rejected> {
    let uses = named(items, &stack.name).and_then(|(_, kind)| kind.uses());
    let data = match wanted.improves {
        None => stack.data.clone(),
        Some(improves) => {
            let &(item, _) = recipe.gives.first().ok_or(Rejected::Invalid)?;
            let table = items.improvements();
            let better = improved(stack.data.as_ref(), (table, item), improves);
            let (data, _) = better.map_err(|_| Rejected::Refused)?;
            data
        }
    };
    // A recipe is not held to `stack_data_bytes`, a limit for what scripts write: what it adds is short, and 16 at most are
    // on a stack. Never past what a load reads back.
    if (data.as_ref()).is_some_and(|data| data.bytes().len() > MAX_STACK_DATA_LEN) {
        return Err(Rejected::Refused);
    }
    Ok(Kept {
        data,
        wear: wanted.hands_on(stack.wear, uses),
    })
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
