//! Stacks counted, and so many of an item taken as a whole from one holder to another, for who
//! asks for an item and a count rather than a slot.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack};
use game_protocol::ItemId;

use super::actions::{Sides, apply_across};
use super::{Inventory, StackData};

/// One side of a move: a holder, its stacks, and the slots that count, from 0.
#[derive(Clone, Copy)]
pub(super) struct Holder<'a> {
    /// Of its slots, those that take the items moved.
    pub(super) takes: &'a dyn Fn(u16) -> bool,
    pub(super) owner: ItemOwner,
    pub(super) inventory: &'a Inventory,
    pub(super) slots: u16,
}

/// The items named `name` in the first `slots` of `inventory` whose stacks have no data: what
/// is destroyed by name, and so what is counted to mods.
pub(crate) fn plain(inventory: &Inventory, slots: u16, name: &str) -> u32 {
    (inventory.iter())
        .filter(|(slot, stack)| *slot < slots && stack.name == name && stack.is_plain())
        .fold(0, |sum, (_, stack)| {
            sum.saturating_add(u32::from(stack.quantity.get()))
        })
}

/// The items named `name` in the first `slots` of `inventory`, whatever they carry: what a move
/// by name may take.
fn held(inventory: &Inventory, slots: u16, name: &str) -> u32 {
    (inventory.iter())
        .filter(|(slot, stack)| *slot < slots && stack.name == name)
        .fold(0, |sum, (_, stack)| {
            sum.saturating_add(u32::from(stack.quantity.get()))
        })
}

/// How many more new items named `name` with `data`, stacked by `max_stack` at most, those
/// slots take.
pub(crate) fn room(
    inventory: &Inventory,
    slots: u16,
    name: &str,
    data: Option<&StackData>,
    max_stack: u16,
) -> u32 {
    room_in(inventory, 0..slots, name, data, max_stack)
}

/// [`room`] in `slots` alone.
pub(super) fn room_in(
    inventory: &Inventory,
    slots: impl Iterator<Item = u16>,
    name: &str,
    data: Option<&StackData>,
    max_stack: u16,
) -> u32 {
    let free = slots
        .map(|slot| match inventory.get(slot) {
            None => max_stack,
            Some(stack) if stack.takes_new(name, data) => {
                max_stack.saturating_sub(stack.quantity.get())
            }
            Some(_) => 0,
        })
        .map(u32::from);
    free.fold(0, u32::saturating_add)
}

/// How many of each item the first `slots` of `inventory` hold.
pub(super) fn totals(inventory: &Inventory, slots: u16) -> BTreeMap<String, u32> {
    let mut totals = BTreeMap::new();
    for (_, stack) in inventory.iter().filter(|(slot, _)| *slot < slots) {
        let total: &mut u32 = totals.entry(stack.name.clone()).or_default();
        *total = total.saturating_add(u32::from(stack.quantity.get()));
    }
    totals
}

/// What is held otherwise `after` than `before`, as item, count and whether it came in: what
/// went out first, each way by name.
pub(super) fn changes(
    before: &BTreeMap<String, u32>,
    after: &BTreeMap<String, u32>,
) -> Vec<(String, u32, bool)> {
    let fewer = |one: &BTreeMap<String, u32>, other: &BTreeMap<String, u32>, came: bool| {
        (one.iter())
            .filter_map(|(name, &held)| {
                let left = other.get(name).copied().unwrap_or(0);
                let count = held.checked_sub(left).filter(|&count| count > 0)?;
                Some((name.clone(), count, came))
            })
            .collect::<Vec<_>>()
    };
    let mut changes = fewer(before, after, false);
    changes.extend(fewer(after, before, true));
    changes
}

/// What one slot of a container gains or loses.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct SlotChange {
    pub(super) slot: u16,
    pub(super) item: String,
    pub(super) count: u32,
    /// Put there, rather than taken out.
    pub(super) put: bool,
}

/// What each of the first `slots` holds more or fewer of `after` than `before`: what goes out
/// first, each way by slot.
pub(super) fn slot_changes(before: &Inventory, after: &Inventory, slots: u16) -> Vec<SlotChange> {
    let mut changes = Vec::new();
    for (one, other, put) in [(before, after, false), (after, before, true)] {
        for (slot, stack) in one.iter().filter(|(slot, _)| *slot < slots) {
            let left = (other.get(slot))
                // One that holds stacks goes with no other, yet is unchanged where it stayed.
                .filter(|left| {
                    left.stacks_with(stack) || (left.item == stack.item && left.same_kind(stack))
                })
                .map_or(0, |left| left.quantity.get());
            let count = stack.quantity.get().saturating_sub(left);
            if count > 0 {
                changes.push(SlotChange {
                    slot,
                    item: stack.name.clone(),
                    count: u32::from(count),
                    put,
                });
            }
        }
    }
    changes
}

/// The operations that take `count` items named `name` from `from` into `to`, and both as they
/// are after them; why not, having done nothing. A stack moved whole keeps its id and its wear:
/// onto the stacks with room first, then into free slots, `ids` numbering a part cut off.
pub(super) fn plan(
    from: Holder<'_>,
    to: Holder<'_>,
    name: &str,
    max_stack: u16,
    count: u32,
    mut ids: impl FnMut() -> Option<ItemId>,
) -> Result<(Vec<ItemOp>, Inventory, Inventory), &'static str> {
    if held(from.inventory, from.slots, name) < count {
        return Err("fewer are held");
    }
    let (mut out, mut into) = (from.inventory.clone(), to.inventory.clone());
    let mut ops = Vec::new();
    // The last slots first: a player's hand is left to last.
    let sources: Vec<u16> = (from.inventory.iter())
        .filter(|(slot, stack)| *slot < from.slots && stack.name == name)
        .map(|(slot, _)| slot)
        .collect();
    let mut left = count;
    for slot in sources.into_iter().rev() {
        let most = u16::try_from(left).unwrap_or(u16::MAX);
        if most == 0 {
            break;
        }
        let into = Receiver {
            owner: to.owner,
            inventory: &mut into,
            slots: to.slots,
            takes: to.takes,
        };
        let source = (from.owner, &mut out, slot);
        let moved = pour(&mut ops, source, into, (most, max_stack), &mut ids)?;
        left -= u32::from(moved);
    }
    Ok((ops, out, into))
}

/// Where [`pour`] puts what it takes.
pub(super) struct Receiver<'a> {
    pub(super) owner: ItemOwner,
    pub(super) inventory: &'a mut Inventory,
    pub(super) slots: u16,
    /// Of its slots, those that take the items moved.
    pub(super) takes: &'a dyn Fn(u16) -> bool,
}

/// Up to `most` items of the stack in `slot` of `out`, which is `owner`'s, into `into`: onto the stacks alike
/// first, then into a free slot. How many went, none from an empty slot; why none could be put, both left as
/// the operations done so far leave them.
pub(super) fn pour(
    ops: &mut Vec<ItemOp>,
    (owner, out, slot): (ItemOwner, &mut Inventory, u16),
    to: Receiver<'_>,
    (most, max_stack): (u16, u16),
    ids: &mut impl FnMut() -> Option<ItemId>,
) -> Result<u16, &'static str> {
    let Some(stack) = out.get(slot).cloned() else {
        return Ok(0);
    };
    let Some(part) = NonZeroU16::new(most.min(stack.quantity.get())) else {
        return Ok(0);
    };
    let mut done = |out: &mut Inventory, into: &mut Inventory, op: ItemOp| {
        let mut sides = Sides {
            own: (owner, out),
            other: Some((to.owner, into)),
            ground: None,
        };
        apply_across(&mut sides, &op);
        ops.push(op);
    };
    let into = to.inventory;
    let mut source = Stack {
        item: stack.item,
        at: ItemSlot { owner, slot },
        quantity: stack.quantity,
    };
    let mut moving = part.get();
    // Onto the stacks alike, a worn tool never losing its wear into another.
    let others: Vec<(u16, Stack)> = (into.iter())
        .filter(|(other, held)| *other < to.slots && (to.takes)(*other) && held.stacks_with(&stack))
        .map(|(other, held)| {
            let at = ItemSlot {
                owner: to.owner,
                slot: other,
            };
            let (item, quantity) = (held.item, held.quantity);
            (other, Stack { item, at, quantity })
        })
        .collect();
    for (_, other) in others {
        let room = max_stack.saturating_sub(other.quantity.get());
        let Some(count) = NonZeroU16::new(room.min(moving)) else {
            continue;
        };
        let merge = ItemOp::Merge {
            from: source,
            into: other,
            count,
        };
        done(out, into, merge);
        moving -= count.get();
        let Some(rest) = NonZeroU16::new(source.quantity.get() - count.get()) else {
            break;
        };
        source.quantity = rest;
    }
    if let Some(moved) = NonZeroU16::new(moving) {
        let free = (0..to.slots).find(|&free| (to.takes)(free) && into.get(free).is_none());
        let at = ItemSlot {
            owner: to.owner,
            slot: free.ok_or("no room for them")?,
        };
        let op = if moved == source.quantity {
            ItemOp::Move {
                from: source,
                to: at,
            }
        } else {
            ItemOp::Split {
                from: source,
                count: moved,
                into: ids().ok_or("no id is left for a new stack")?,
                to: at,
            }
        };
        done(out, into, op);
    }
    Ok(part.get())
}

#[cfg(test)]
mod tests;
