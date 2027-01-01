//! Moving items into a stack that holds stacks, and out of it (`docs/specs/mod-data.md`): each
//! one a move of real stacks between two slots, one of them inside, so that nothing is made or
//! lost and a stack keeps its wear and its data inside. All of the count, or nothing: everything
//! is checked before the first change.
//!
//! What goes in is judged here alone ([`Holders`]), whoever puts it there.
//!
//! An operation has one end in the inventory's own slots, which is what marks the player or the container as
//! waiting for the write; but for what is picked up straight into a holder ([`gather`]), recorded with its
//! player (`ChunkSaves::record_inside`).

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::{HolderItems, Holds, ItemType};
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack as SavedStack};
use game_protocol::{FIRST_GRID_SLOT, FIRST_WORN_SLOT};
use game_sim::Items;

use super::system::part;
use super::{HeldStack, Inventory, ItemIds};

/// What goes into the items that hold stacks.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Holders(pub Arc<HolderItems>);

/// Where the stacks of one inventory or container are moved about.
pub(super) struct Of<'a> {
    /// Who owns its slots.
    pub(super) owner: ItemOwner,
    /// The slots an item may come into when it comes out.
    pub(super) slots: u16,
    /// The stacks all its holders may hold together.
    pub(super) most: usize,
    /// Whether a slot takes the items of that name.
    pub(super) takes: &'a dyn Fn(u16, &str) -> bool,
    /// What goes into the holders; anything without it.
    pub(super) holders: Option<&'a HolderItems>,
}

const EMPTY: &str = "the slot is empty";
const HOLDS_NONE: &str = "that stack holds none";

/// The most one stack of `kind` holds inside `holds`: an item that stacks to 1 stays alone.
pub(crate) fn most_inside(holds: Holds, kind: &ItemType) -> u16 {
    if kind.max_stack == 1 {
        1
    } else {
        holds.per_slot
    }
}

fn type_of<'a>(items: &'a Items, name: &str) -> Result<&'a ItemType, &'static str> {
    (items.id_of(name).and_then(|kind| items.get(kind))).ok_or("no such item")
}

/// The stack that holds stacks in `slot`, and what its type lets it hold.
fn holder<'a>(
    items: &Items,
    inventory: &'a Inventory,
    slot: u16,
) -> Result<(&'a HeldStack, Holds), &'static str> {
    let held = inventory.get(slot).ok_or(EMPTY)?;
    let holds = type_of(items, &held.name)?.holds.ok_or(HOLDS_NONE)?;
    Ok((held, holds))
}

fn saved(owner: ItemOwner, slot: u16, stack: &HeldStack) -> SavedStack {
    SavedStack {
        item: stack.item,
        at: ItemSlot { owner, slot },
        quantity: stack.quantity,
    }
}

/// Some items going into a slot: the slot, the stack that is there, how many.
type Step<T> = (u16, Option<T>, NonZeroU16);

/// Where `count` items like `like` go among `stacks`: onto those alike that have room, then into
/// the free slots below `slots`, `most` a stack, those alone that take them. Each step as the slot, what is there and how
/// many; and how many do not fit.
fn places<'a>(
    stacks: &'a BTreeMap<u16, HeldStack>,
    (slots, takes): (u16, &dyn Fn(u16, &str) -> bool),
    like: &HeldStack,
    most: u16,
    count: u32,
) -> (Vec<Step<&'a HeldStack>>, u32) {
    let mut left = count;
    let mut steps = Vec::new();
    for (&slot, stack) in stacks.range(..slots) {
        if !stack.stacks_with(like) || !takes(slot, &like.name) {
            continue;
        }
        let Some(added) = part(most.saturating_sub(stack.quantity.get()), left) else {
            continue;
        };
        steps.push((slot, Some(stack), added));
        left -= u32::from(added.get());
    }
    let free = |slot: &u16| !stacks.contains_key(slot) && takes(*slot, &like.name);
    for slot in (0..slots).filter(free) {
        let Some(added) = part(most, left) else {
            break;
        };
        steps.push((slot, None, added));
        left -= u32::from(added.get());
    }
    (steps, left)
}

/// The operations that take what `steps` say out of the stack `source` into the stacks of
/// `into`, `ids` numbering each part cut off.
fn operations(
    ids: &mut ItemIds,
    mut source: SavedStack,
    into: ItemOwner,
    steps: Vec<Step<SavedStack>>,
) -> Result<Vec<ItemOp>, &'static str> {
    let mut ops = Vec::with_capacity(steps.len());
    for (slot, there, count) in steps {
        let to = ItemSlot { owner: into, slot };
        ops.push(match there {
            Some(there) => ItemOp::Merge {
                from: source,
                into: there,
                count,
            },
            // The whole rest keeps its id.
            None if count == source.quantity => ItemOp::Move { from: source, to },
            None => ItemOp::Split {
                from: source,
                count,
                into: ids.allocate().ok_or("no id is left for a new stack")?,
                to,
            },
        });
        // Nothing is left to take once the last step took the whole stack.
        if let Some(rest) = NonZeroU16::new(source.quantity.get().saturating_sub(count.get())) {
            source.quantity = rest;
        }
    }
    Ok(ops)
}

/// Does `change` to the stacks `owner` names: the inventory's own, or those inside the stack of
/// `holder`. A holder left with none is one that holds none.
fn with_stacks<R>(
    inventory: &mut Inventory,
    holder: u16,
    owner: ItemOwner,
    change: impl FnOnce(&mut BTreeMap<u16, HeldStack>) -> R,
) -> Option<R> {
    if !matches!(owner, ItemOwner::Item(_)) {
        return Some(change(&mut inventory.stacks));
    }
    let stack = inventory.stacks.get_mut(&holder)?;
    // A copy of the inventory shares what its holders hold until one of them changes it.
    let inside = Arc::make_mut(stack.inside.get_or_insert_default());
    let made = change(inside);
    if inside.is_empty() {
        stack.inside = None;
    }
    Some(made)
}

/// Takes `count` from the stack at `at`: what was taken, as a stack of its own.
fn take(
    inventory: &mut Inventory,
    holder: u16,
    at: ItemSlot,
    count: NonZeroU16,
) -> Option<HeldStack> {
    with_stacks(inventory, holder, at.owner, |stacks| {
        let stack = stacks.get_mut(&at.slot)?;
        let taken = HeldStack {
            quantity: count,
            ..stack.clone()
        };
        match NonZeroU16::new(stack.quantity.get().saturating_sub(count.get())) {
            Some(left) => stack.quantity = left,
            None => {
                stacks.remove(&at.slot);
            }
        }
        Some(taken)
    })
    .flatten()
}

/// Takes out of `inventory` what `op`, one of [`operations`], moves: where it goes, and as what.
fn lift(inventory: &mut Inventory, holder: u16, op: &ItemOp) -> Option<(ItemSlot, HeldStack)> {
    let (from, count, to, item) = match *op {
        ItemOp::Move { from, to } => (from, from.quantity, to, from.item),
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => (from, count, to, into),
        ItemOp::Merge { from, into, count } => (from, count, into.at, into.item),
        _ => return None,
    };
    let taken = take(inventory, holder, from.at, count)?;
    Some((to, HeldStack { item, ..taken }))
}

/// Puts into `inventory` what `op` moves, as [`lift`] took it.
fn set(inventory: &mut Inventory, holder: u16, op: &ItemOp, (to, taken): (ItemSlot, HeldStack)) {
    let (count, merge) = (taken.quantity, matches!(op, ItemOp::Merge { .. }));
    with_stacks(inventory, holder, to.owner, |stacks| {
        match stacks.get_mut(&to.slot).filter(|_| merge) {
            Some(there) => there.quantity = there.quantity.saturating_add(count.get()),
            None => {
                stacks.insert(to.slot, taken);
            }
        }
    });
}

/// Does `op`, one of [`operations`], to `inventory`, `holder` the slot of the stack that holds.
fn apply(inventory: &mut Inventory, holder: u16, op: &ItemOp) {
    if let Some(lifted) = lift(inventory, holder, op) {
        set(inventory, holder, op, lifted);
    }
}

/// Does `op`, one of [`gather`], from the stacks of `ground` into the stack in `holder` of `inventory`.
pub(super) fn apply_gathered(
    ground: &mut Inventory,
    inventory: &mut Inventory,
    (holder, op): (u16, &ItemOp),
) {
    if let Some(lifted) = lift(ground, holder, op) {
        set(inventory, holder, op, lifted);
    }
}

/// Puts `count` items of the stack in `from` into the stack in `slot`: the operations, done to
/// `inventory`; why not, in words, having done nothing.
pub(super) fn put(
    items: &Items,
    ids: &mut ItemIds,
    inventory: &mut Inventory,
    of: &Of<'_>,
    (slot, from, count): (u16, u16, u32),
) -> Result<Vec<ItemOp>, &'static str> {
    if slot == from {
        return Err("a stack goes not into itself");
    }
    let (held, holds) = holder(items, inventory, slot)?;
    // A type that came to hold stacks may still be held in piles: what one holds is one's.
    if held.quantity != NonZeroU16::MIN {
        return Err("only a stack of one holds anything: split it first");
    }
    let source = inventory.get(from).ok_or(EMPTY)?;
    if source.holds_stacks() {
        return Err("a stack that holds stacks goes into no other");
    }
    if of
        .holders
        .is_some_and(|holders| !holders.accepts(&held.name, &source.name))
    {
        return Err("that stack does not take such an item");
    }
    if count == 0 || count > u32::from(source.quantity.get()) {
        return Err("fewer are held");
    }
    let most = most_inside(holds, type_of(items, &source.name)?);
    let empty = BTreeMap::new();
    let inside = held.inside.as_deref().unwrap_or(&empty);
    let into = ItemOwner::Item(held.item);
    let (steps, left) = places(inside, (holds.slots, &|_, _| true), source, most, count);
    if left > 0 {
        return Err("no room inside");
    }
    let new = steps.iter().filter(|(_, there, _)| there.is_none()).count();
    if new > 0 && inventory.inside_total().saturating_add(new) > of.most {
        return Err("too many stacks inside its stacks");
    }
    let steps = (steps.into_iter())
        .map(|(slot, there, count)| (slot, there.map(|held| saved(into, slot, held)), count))
        .collect();
    let ops = operations(ids, saved(of.owner, from, source), into, steps)?;
    for op in &ops {
        apply(inventory, slot, op);
    }
    Ok(ops)
}

/// Takes `count` items of the stack in `inner`, inside the stack in `slot`, out to the other
/// slots, in stacks of their usual size: as [`put`].
pub(super) fn take_out(
    items: &Items,
    ids: &mut ItemIds,
    inventory: &mut Inventory,
    of: &Of<'_>,
    (slot, inner, count): (u16, u16, u32),
) -> Result<Vec<ItemOp>, &'static str> {
    let (held, _) = holder(items, inventory, slot)?;
    let source = (held.inside.as_deref())
        .and_then(|inside| inside.get(&inner))
        .ok_or("the slot inside is empty")?;
    if count == 0 || count > u32::from(source.quantity.get()) {
        return Err("fewer are held");
    }
    let most = type_of(items, &source.name)?.max_stack;
    let (steps, left) = places(&inventory.stacks, (of.slots, of.takes), source, most, count);
    if left > 0 {
        return Err("no room for them");
    }
    let steps = (steps.into_iter())
        .map(|(slot, there, count)| (slot, there.map(|held| saved(of.owner, slot, held)), count))
        .collect();
    let from = saved(ItemOwner::Item(held.item), inner, source);
    let ops = operations(ids, from, of.owner, steps)?;
    for op in &ops {
        apply(inventory, slot, op);
    }
    Ok(ops)
}

/// The operations that put what fits of `from`, which is `held` and lies in the world, into the stacks of
/// `inventory` that collect it, carried or worn: those that hold some of it already first, then in the order
/// of the slots, `most` stacks inside them all together. Each with the slot of its holder, and nothing done.
/// What holds stacks itself goes into none.
pub(super) fn gather(
    items: &Items,
    ids: &mut ItemIds,
    inventory: &Inventory,
    (holders, most): (&HolderItems, usize),
    (held, mut from): (&HeldStack, SavedStack),
) -> Vec<(u16, ItemOp)> {
    let mut ops = Vec::new();
    if held.holds_stacks() || !holders.any_collects() {
        return ops;
    }
    let Ok(kind) = type_of(items, &held.name) else {
        return ops;
    };
    let collects = |slot: u16, holder: &HeldStack| {
        // Never into a grid.
        !(FIRST_GRID_SLOT..FIRST_WORN_SLOT).contains(&slot)
            && holder.quantity == NonZeroU16::MIN
            && holders.collects(&holder.name)
            && holders.accepts(&holder.name, &held.name)
    };
    let has_some = |holder: &HeldStack| {
        (holder.inside.iter()).any(|inside| inside.values().any(|stack| stack.stacks_with(held)))
    };
    let mut slots: Vec<(bool, u16)> = (inventory.all())
        .filter(|&(slot, holder)| collects(slot, holder))
        .map(|(slot, holder)| (!has_some(holder), slot))
        .collect();
    slots.sort_unstable();
    let mut room = most.saturating_sub(inventory.inside_total());
    let empty = BTreeMap::new();
    for (_, slot) in slots {
        let Ok((holder, holds)) = holder(items, inventory, slot) else {
            continue;
        };
        let inside = holder.inside.as_deref().unwrap_or(&empty);
        let into = ItemOwner::Item(holder.item);
        let (mut steps, _) = places(
            inside,
            (holds.slots, &|_, _| true),
            held,
            most_inside(holds, kind),
            from.quantity.get().into(),
        );
        steps.retain(|(_, there, _)| {
            let fits = there.is_some() || room > 0;
            if there.is_none() {
                room = room.saturating_sub(1);
            }
            fits
        });
        let gone =
            (steps.iter()).fold(0, |gone: u16, (.., count)| gone.saturating_add(count.get()));
        let steps = (steps.into_iter())
            .map(|(slot, there, count)| (slot, there.map(|held| saved(into, slot, held)), count))
            .collect();
        // No id is left: what was found so far goes in, the rest as anything else.
        let Ok(found) = operations(ids, from, into, steps) else {
            break;
        };
        ops.extend(found.into_iter().map(|op| (slot, op)));
        match NonZeroU16::new(from.quantity.get().saturating_sub(gone)) {
            Some(left) => from.quantity = left,
            None => break,
        }
    }
    ops
}

/// Whether `ops`, moves and swaps between two containers, would leave one of them with more
/// stacks inside its stacks than `most`: a stack that holds some carries them along.
pub(super) fn overfills(ops: &[ItemOp], sides: [(ItemOwner, &Inventory); 2], most: usize) -> bool {
    let inside = |at: ItemSlot| {
        (sides.iter())
            .find(|(owner, _)| *owner == at.owner)
            .and_then(|(_, inventory)| inventory.get(at.slot))
            .and_then(|held| held.inside.as_deref())
            .map_or(0, BTreeMap::len)
    };
    // What comes into each side, and what leaves it.
    let mut moved = [(0_usize, 0_usize); 2];
    let mut goes = |from: ItemSlot, to: ItemOwner| {
        if from.owner == to {
            return;
        }
        let carried = inside(from);
        for ((owner, _), (came, left)) in sides.iter().zip(&mut moved) {
            if *owner == to {
                *came = came.saturating_add(carried);
            }
            if *owner == from.owner {
                *left = left.saturating_add(carried);
            }
        }
    };
    for op in ops {
        match *op {
            ItemOp::Move { from, to } => goes(from.at, to.owner),
            ItemOp::Swap { a, b } => {
                goes(a.at, b.at.owner);
                goes(b.at, a.at.owner);
            }
            _ => {}
        }
    }
    (sides.iter().zip(moved)).any(|((_, inventory), (came, left))| {
        came > left && inventory.inside_total().saturating_add(came - left) > most
    })
}

#[cfg(test)]
mod tests;
