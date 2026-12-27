//! Moving items into a stack that holds stacks, and out of it (`docs/specs/mod-data.md`): each
//! one a move of real stacks between two slots, one of them inside, so that nothing is made or
//! lost and a stack keeps its wear and its data inside. All of the count, or nothing: everything
//! is checked before the first change.
//!
//! Every operation here has one end in the inventory's own slots, which is what marks the player
//! or the container as waiting for the write.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use game_content::items::{Holds, ItemType};
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack as SavedStack};
use game_sim::Items;

use super::system::part;
use super::{HeldStack, Inventory, ItemIds};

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
}

const EMPTY: &str = "the slot is empty";
const HOLDS_NONE: &str = "that stack holds none";

/// The most one stack of `kind` holds inside `holds`: an item that stacks to 1 stays alone.
fn most_inside(holds: Holds, kind: &ItemType) -> u16 {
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

/// Where `count` items like `like` go among `stacks`: onto those alike that have room, then into
/// the free slots below `slots`, `most` a stack, those alone that take them. Each step as the slot, what is there and how
/// many; `None` when they do not all fit.
fn places<'a>(
    stacks: &'a BTreeMap<u16, HeldStack>,
    (slots, takes): (u16, &dyn Fn(u16, &str) -> bool),
    like: &HeldStack,
    most: u16,
    count: u32,
) -> Option<Vec<(u16, Option<&'a HeldStack>, NonZeroU16)>> {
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
    (left == 0).then_some(steps)
}

/// The operations that take what `steps` say out of the stack `source` into the stacks of
/// `into`, `ids` numbering each part cut off.
fn operations(
    ids: &mut ItemIds,
    mut source: SavedStack,
    into: ItemOwner,
    steps: Vec<(u16, Option<SavedStack>, NonZeroU16)>,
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

/// Does `op`, one of [`operations`], to `inventory`, `holder` the slot of the stack that holds.
fn apply(inventory: &mut Inventory, holder: u16, op: &ItemOp) {
    let (from, count, to, item) = match *op {
        ItemOp::Move { from, to } => (from, from.quantity, to, from.item),
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => (from, count, to, into),
        ItemOp::Merge { from, into, count } => (from, count, into.at, into.item),
        _ => return,
    };
    let Some(mut taken) = take(inventory, holder, from.at, count) else {
        return;
    };
    taken.item = item;
    let merge = matches!(op, ItemOp::Merge { .. });
    with_stacks(inventory, holder, to.owner, |stacks| {
        match stacks.get_mut(&to.slot).filter(|_| merge) {
            Some(there) => there.quantity = there.quantity.saturating_add(count.get()),
            None => {
                stacks.insert(to.slot, taken);
            }
        }
    });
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
    if count == 0 || count > u32::from(source.quantity.get()) {
        return Err("fewer are held");
    }
    let most = most_inside(holds, type_of(items, &source.name)?);
    let empty = BTreeMap::new();
    let inside = held.inside.as_deref().unwrap_or(&empty);
    let into = ItemOwner::Item(held.item);
    let steps =
        places(inside, (holds.slots, &|_, _| true), source, most, count).ok_or("no room inside")?;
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
    let steps = places(&inventory.stacks, (of.slots, of.takes), source, most, count)
        .ok_or("no room for them")?;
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
