//! What a slot action does (ADR 0025): checked against the inventory as the server holds it,
//! then worked out in full as item operations before anything is journaled or changed, so a
//! refused action changes nothing. [`apply`] does to an inventory what the database does with
//! the same operation.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::num::NonZeroU16;

use game_content::items::ItemRegistry;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack};
use game_protocol::{Container, ItemId, Seen, SlotAction, SlotRef};

use super::{HeldStack, Inventory};

/// Why a slot action does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rejected {
    /// What the client saw is not what the server holds: it is sent the inventory again.
    Stale,
    /// A slot or a count out of range, a container no open screen has, or a slot that cannot
    /// take the stack.
    Invalid,
    /// Not answered yet: drop, quick stack and craft.
    NotYet,
    /// No id left for a new stack.
    NoIds,
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The entity holds no inventory: not a player, or gone (INV-27).
    NoInventory,
}

/// What an action comes to.
#[derive(PartialEq, Eq, Debug)]
pub(super) enum Planned {
    /// The operations to journal and apply, in order.
    Ops(Vec<ItemOp>),
    /// The hotbar slot the player now holds.
    Select(u16),
}

/// What an action is judged by.
pub(super) struct Rules<'a> {
    pub(super) items: &'a ItemRegistry,
    /// [`super::InventoryLimits::slots`].
    pub(super) slots: u16,
    /// The slot counts of the groups of the player's open screen, which follow one another from
    /// slot 0; empty with no screen open. The first is the one the held slot is in.
    pub(super) groups: &'a [u16],
    pub(super) owner: ItemOwner,
}

/// What `action` does to `inventory`. `new_id` gives the id of each stack it makes.
pub(super) fn plan(
    inventory: &Inventory,
    rules: &Rules<'_>,
    action: &SlotAction,
    mut new_id: impl FnMut() -> Option<ItemId>,
) -> Result<Planned, Rejected> {
    let judge = Judge { inventory, rules };
    let ops = match action {
        SlotAction::Move { from, to, count } => {
            let (held, from) = judge.source(from)?;
            let to = judge.target(*to)?;
            if to == from.at.slot || *count > from.quantity {
                return Err(Rejected::Invalid);
            }
            let op = match inventory.get(to) {
                None if *count == from.quantity => ItemOp::Move {
                    from,
                    to: judge.at(to),
                },
                None => ItemOp::Split {
                    from,
                    count: *count,
                    into: new_id().ok_or(Rejected::NoIds)?,
                    to: judge.at(to),
                },
                Some(other) if other.name == held.name => {
                    let count = judge.fitting(other, *count).ok_or(Rejected::Invalid)?;
                    ItemOp::Merge {
                        from,
                        into: judge.stack(to, other),
                        count,
                    }
                }
                Some(_) => return Err(Rejected::Invalid),
            };
            vec![op]
        }
        SlotAction::Split { from, over } => {
            let (held, from) = judge.source(from)?;
            judge.split(held, from, over.as_slice(), &mut new_id)?
        }
        SlotAction::Merge { into } => {
            let (held, into) = judge.source(into)?;
            judge.gather(held, into)?
        }
        SlotAction::Swap { from, to } => {
            let (_, from) = judge.source(from)?;
            let to = judge.target(*to)?;
            // A stack past the inventory's slots stays out of them: nothing goes there.
            if to == from.at.slot || from.at.slot >= rules.slots {
                return Err(Rejected::Invalid);
            }
            let op = match inventory.get(to) {
                Some(other) => ItemOp::Swap {
                    a: from,
                    b: judge.stack(to, other),
                },
                None => ItemOp::Move {
                    from,
                    to: judge.at(to),
                },
            };
            vec![op]
        }
        SlotAction::SelectHotbar { slot } => {
            let slot = u16::from(*slot);
            return (slot < rules.slots)
                .then_some(Planned::Select(slot))
                .ok_or(Rejected::Invalid);
        }
        SlotAction::QuickMove { from } => {
            let (held, from) = judge.source(from)?;
            judge.quick_move(held, from)?
        }
        SlotAction::Sort { container } => {
            // No screen holds a container yet.
            if *container != Container::Player {
                return Err(Rejected::Invalid);
            }
            judge.sort()?
        }
        SlotAction::Drop { .. } | SlotAction::QuickStack | SlotAction::Craft { .. } => {
            return Err(Rejected::NotYet);
        }
    };
    Ok(Planned::Ops(ops))
}

/// The slots of one group of the open screen.
type Group = std::ops::Range<u16>;

struct Judge<'a> {
    inventory: &'a Inventory,
    rules: &'a Rules<'a>,
}

impl<'a> Judge<'a> {
    fn at(&self, slot: u16) -> ItemSlot {
        ItemSlot {
            owner: self.rules.owner,
            slot,
        }
    }

    fn stack(&self, slot: u16, held: &HeldStack) -> Stack {
        Stack {
            item: held.item,
            at: self.at(slot),
            quantity: held.quantity,
        }
    }

    /// The stack the client says it sees, if that is what the server holds there.
    fn source(&self, seen: &Seen) -> Result<(&'a HeldStack, Stack), Rejected> {
        // No screen holds a container yet.
        if seen.at.container != Container::Player {
            return Err(Rejected::Invalid);
        }
        let held = self
            .inventory
            .get(seen.at.slot)
            .filter(|held| {
                seen.revision == self.inventory.revision()
                    && held.item == seen.item
                    && held.quantity == seen.count
            })
            .ok_or(Rejected::Stale)?;
        Ok((held, self.stack(seen.at.slot, held)))
    }

    /// A slot a stack may be put in.
    fn target(&self, to: SlotRef) -> Result<u16, Rejected> {
        (to.container == Container::Player && to.slot < self.rules.slots)
            .then_some(to.slot)
            .ok_or(Rejected::Invalid)
    }

    /// The most a stack of the type of `held` counts; `None` for a type the content lost.
    fn max_stack(&self, held: &HeldStack) -> Option<u16> {
        let kind = self.rules.items.id_of(&held.name)?;
        Some(self.rules.items.get(kind)?.max_stack)
    }

    /// As much of `count` as `into` still takes, `None` for nothing.
    fn fitting(&self, into: &HeldStack, count: NonZeroU16) -> Option<NonZeroU16> {
        let room = self.max_stack(into)?.saturating_sub(into.quantity.get());
        NonZeroU16::new(room.min(count.get()))
    }

    /// `from` spread over `over`: each gets the same share, as much of it as it takes.
    fn split(
        &self,
        held: &HeldStack,
        mut from: Stack,
        over: &[SlotRef],
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let mut targets = Vec::with_capacity(over.len());
        let mut named = BTreeSet::from([from.at.slot]);
        for &to in over {
            let slot = self.target(to)?;
            if !named.insert(slot) {
                return Err(Rejected::Invalid);
            }
            let other = self.inventory.get(slot);
            if other.is_some_and(|other| other.name != held.name) {
                return Err(Rejected::Invalid);
            }
            targets.push((slot, other));
        }
        let share = u16::try_from(targets.len())
            .ok()
            .and_then(|over| from.quantity.get().checked_div(over))
            .and_then(NonZeroU16::new)
            .ok_or(Rejected::Invalid)?;
        let mut ops = Vec::with_capacity(targets.len());
        for (slot, other) in targets {
            let count = match other {
                Some(other) => {
                    let Some(count) = self.fitting(other, share) else {
                        continue;
                    };
                    ops.push(ItemOp::Merge {
                        from,
                        into: self.stack(slot, other),
                        count,
                    });
                    count
                }
                // All that is left goes there: the stack itself, with its id.
                None if share == from.quantity => {
                    ops.push(ItemOp::Move {
                        from,
                        to: self.at(slot),
                    });
                    break;
                }
                None => {
                    ops.push(ItemOp::Split {
                        from,
                        count: share,
                        into: new_id().ok_or(Rejected::NoIds)?,
                        to: self.at(slot),
                    });
                    share
                }
            };
            // Nothing left: `from` is gone, and the shares never add to more than it held.
            let Some(left) = NonZeroU16::new(from.quantity.get().saturating_sub(count.get()))
            else {
                break;
            };
            from.quantity = left;
        }
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }

    /// The open screen's groups as slot ranges, cut to the inventory's slots.
    fn groups(&self) -> impl Iterator<Item = Group> + '_ {
        let slots = self.rules.slots;
        self.rules.groups.iter().scan(0_u16, move |first, &count| {
            let start = *first;
            *first = start.saturating_add(count);
            Some(start.min(slots)..(*first).min(slots))
        })
    }

    /// `from` sent to the other groups of the open screen, in their order: onto the stacks of
    /// its type with room, then what is left into the first empty slot.
    fn quick_move(&self, held: &HeldStack, mut from: Stack) -> Result<Vec<ItemOp>, Rejected> {
        if !self.groups().any(|group| group.contains(&from.at.slot)) {
            return Err(Rejected::Invalid);
        }
        let own = from.at.slot;
        let others = self
            .groups()
            .filter(|group| !group.contains(&own))
            .flatten();
        let others: Vec<u16> = others.collect();
        let empty = others
            .iter()
            .copied()
            .find(|&slot| self.inventory.get(slot).is_none());
        let mut ops = Vec::new();
        for slot in others {
            let Some(other) = self
                .inventory
                .get(slot)
                .filter(|other| other.name == held.name)
            else {
                continue;
            };
            let Some(count) = self.fitting(other, from.quantity) else {
                continue;
            };
            ops.push(ItemOp::Merge {
                from,
                into: self.stack(slot, other),
                count,
            });
            let Some(left) = NonZeroU16::new(from.quantity.get().saturating_sub(count.get()))
            else {
                return Ok(ops);
            };
            from.quantity = left;
        }
        match empty {
            // What is left goes there: the stack itself, with its id.
            Some(slot) => ops.push(ItemOp::Move {
                from,
                to: self.at(slot),
            }),
            None if ops.is_empty() => return Err(Rejected::Invalid),
            // Nowhere for the rest: it stays.
            None => {}
        }
        Ok(ops)
    }

    /// Each group of the open screen put in order, except the first when there are others (the
    /// held slots, which the player arranged): stacks of one type poured into one another, then
    /// laid from the group's first slot by type name, the fullest first.
    fn sort(&self) -> Result<Vec<ItemOp>, Rejected> {
        let skipped = usize::from(self.rules.groups.len() > 1);
        let mut inventory = self.inventory.clone();
        let mut ops = Vec::new();
        for group in self.groups().skip(skipped) {
            self.pour(&mut inventory, group.clone(), &mut ops);
            self.order(&mut inventory, group, &mut ops);
        }
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }

    /// The stacks of each type in `group` poured into the first ones, `inventory` kept as the
    /// operations leave it.
    fn pour(&self, inventory: &mut Inventory, group: Group, ops: &mut Vec<ItemOp>) {
        for into in group.clone() {
            for from in into.saturating_add(1)..group.end {
                let (Some(target), Some(source)) = (inventory.get(into), inventory.get(from))
                else {
                    continue;
                };
                if target.name != source.name {
                    continue;
                }
                let Some(count) = self.fitting(target, source.quantity) else {
                    break;
                };
                let op = ItemOp::Merge {
                    from: self.stack(from, source),
                    into: self.stack(into, target),
                    count,
                };
                apply(inventory, &op);
                ops.push(op);
            }
        }
    }

    /// The stacks of `group` moved and swapped into their order.
    fn order(&self, inventory: &mut Inventory, group: Group, ops: &mut Vec<ItemOp>) {
        let mut wanted: Vec<(String, Reverse<NonZeroU16>, u16, ItemId)> = group
            .clone()
            .filter_map(|slot| inventory.get(slot))
            .map(|held| {
                (
                    held.name.clone(),
                    Reverse(held.quantity),
                    held.wear,
                    held.item,
                )
            })
            .collect();
        wanted.sort();
        for (to, (.., item)) in group.clone().zip(wanted) {
            let Some(from) = group
                .clone()
                .find(|&slot| inventory.get(slot).is_some_and(|held| held.item == item))
            else {
                continue;
            };
            let Some(moved) = inventory.get(from).filter(|_| from != to) else {
                continue;
            };
            let moved = self.stack(from, moved);
            let op = match inventory.get(to) {
                Some(there) => ItemOp::Swap {
                    a: moved,
                    b: self.stack(to, there),
                },
                None => ItemOp::Move {
                    from: moved,
                    to: self.at(to),
                },
            };
            apply(inventory, &op);
            ops.push(op);
        }
    }

    /// The other stacks of the type of `into` poured into it, in slot order, until it is full.
    fn gather(&self, held: &HeldStack, mut into: Stack) -> Result<Vec<ItemOp>, Rejected> {
        let max = self.max_stack(held).ok_or(Rejected::Invalid)?;
        let mut ops = Vec::new();
        for (slot, other) in self.inventory.iter() {
            if slot == into.at.slot || other.name != held.name {
                continue;
            }
            let room = max.saturating_sub(into.quantity.get());
            let Some(count) = NonZeroU16::new(room.min(other.quantity.get())) else {
                break;
            };
            ops.push(ItemOp::Merge {
                from: self.stack(slot, other),
                into,
                count,
            });
            into.quantity = into.quantity.saturating_add(count.get());
        }
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }
}

/// Does `op` to `inventory`, as the world database does it. The operation was worked out from
/// this inventory: one naming a stack it does not hold changes nothing.
pub(super) fn apply(inventory: &mut Inventory, op: &ItemOp) {
    match *op {
        ItemOp::Create {
            ref stack,
            ref name,
        } => {
            let held = HeldStack {
                item: stack.item,
                name: name.clone(),
                quantity: stack.quantity,
                wear: 0,
            };
            inventory.stacks.insert(stack.at.slot, held);
        }
        ItemOp::Destroy { from, count } => take(inventory, from.at.slot, count),
        ItemOp::Move { from, to } => {
            if let Some(held) = inventory.stacks.remove(&from.at.slot) {
                inventory.stacks.insert(to.slot, held);
            }
        }
        ItemOp::Split {
            from,
            count,
            into,
            to,
        } => {
            let Some((name, wear)) = inventory
                .stacks
                .get(&from.at.slot)
                .map(|held| (held.name.clone(), held.wear))
            else {
                return;
            };
            take(inventory, from.at.slot, count);
            let held = HeldStack {
                item: into,
                name,
                quantity: count,
                wear,
            };
            inventory.stacks.insert(to.slot, held);
        }
        ItemOp::Merge { from, into, count } => {
            grow(inventory, into.at.slot, count);
            take(inventory, from.at.slot, count);
        }
        // Each taken out before either is put back: one missing loses nothing.
        ItemOp::Swap { a, b } => {
            let first = inventory.stacks.remove(&a.at.slot);
            let second = inventory.stacks.remove(&b.at.slot);
            inventory.stacks.extend(first.map(|held| (b.at.slot, held)));
            inventory
                .stacks
                .extend(second.map(|held| (a.at.slot, held)));
        }
        ItemOp::Add { into, count } => grow(inventory, into.at.slot, count),
        ItemOp::Wear { from, wear } => {
            if let Some(held) = inventory.stacks.get_mut(&from.at.slot) {
                held.wear = wear.saturating_add(1);
            }
        }
    }
}

/// Takes `count` from the stack in `slot`, gone when that is all of it.
fn take(inventory: &mut Inventory, slot: u16, count: NonZeroU16) {
    let Some(held) = inventory.stacks.get_mut(&slot) else {
        return;
    };
    match NonZeroU16::new(held.quantity.get().saturating_sub(count.get())) {
        Some(left) => held.quantity = left,
        None => {
            inventory.stacks.remove(&slot);
        }
    }
}

fn grow(inventory: &mut Inventory, slot: u16, count: NonZeroU16) {
    if let Some(held) = inventory.stacks.get_mut(&slot) {
        held.quantity = held.quantity.saturating_add(count.get());
    }
}

#[cfg(test)]
mod tests;
