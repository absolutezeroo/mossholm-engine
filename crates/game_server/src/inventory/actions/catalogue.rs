//! Items taken out of nothing, and made to go for good (ADR 0099): only for a player whose mode has the
//! catalogue, asked of its rules at every action. The client names a type and a count; what the stack is, the
//! server says: new, unworn and without data. Only the player's own slots change.

use std::num::NonZeroU16;

use game_persistence::{ItemOp, Stack};
use game_protocol::{Container, ItemId, Seen, SlotRef};
use game_voxel::ItemTypeId;

use super::{HeldStack, Judge, Rejected};

impl Judge<'_> {
    /// Refused to whoever has no catalogue.
    fn may_take_any(&self) -> Result<(), Rejected> {
        (self.rules.catalogue)
            .then_some(())
            .ok_or(Rejected::Invalid)
    }

    /// Refused once the player's inventory is not what its client saw at `revision`: another mode may have
    /// brought other stacks there since, which nobody asked to destroy.
    fn as_seen(&self, revision: u32) -> Result<(), Rejected> {
        (self.inventory.revision() == revision)
            .then_some(())
            .ok_or(Rejected::Stale)
    }

    /// `count` new items of a type, in the slot `to`, with the revision its client saw, or where there is room.
    pub(super) fn take_new(
        &self,
        (item, count): (ItemTypeId, NonZeroU16),
        to: Option<(SlotRef, u32)>,
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        self.may_take_any()?;
        let kind = (self.rules.items.get(item))
            .filter(|kind| count.get() <= kind.max_stack)
            .ok_or(Rejected::Invalid)?;
        match to {
            Some(to) => self.take_to(&kind.name, count, to, new_id),
            None => self.take_anywhere(&kind.name, count, new_id),
        }
    }

    /// A new stack of `count` items `name` in `slot`.
    fn created(
        &self,
        name: &str,
        count: NonZeroU16,
        slot: u16,
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<ItemOp, Rejected> {
        Ok(ItemOp::Create {
            stack: Stack {
                item: new_id().ok_or(Rejected::NoIds)?,
                at: self.own().at(slot),
                quantity: count,
            },
            name: name.to_owned(),
        })
    }

    fn free_slot(&self) -> Option<u16> {
        (0..self.rules.slots).find(|&slot| self.inventory.get(slot).is_none())
    }

    /// Onto the stack of these items in `to`, up to a full one; or in the place of what lies there, which goes to
    /// a free slot and, without one, for good.
    fn take_to(
        &self,
        name: &str,
        count: NonZeroU16,
        (to, revision): (SlotRef, u32),
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        if to.container != Container::Player {
            return Err(Rejected::Invalid);
        }
        let (own, slot) = self.target(to)?;
        let Some(there) = self.inventory.get(slot) else {
            return Ok(vec![self.created(name, count, slot, new_id)?]);
        };
        let stack = own.stack(slot, there);
        if there.takes_new(name, None) {
            let count = self.fitting(&own, there, count).ok_or(Rejected::NoRoom)?;
            return Ok(vec![ItemOp::Add { into: stack, count }]);
        }
        let away = match self.free_slot() {
            Some(free) => ItemOp::Move {
                from: stack,
                to: own.at(free),
            },
            None => {
                self.as_seen(revision)?;
                gone(stack, there, stack.quantity)?
            }
        };
        Ok(vec![away, self.created(name, count, slot, new_id)?])
    }

    /// Onto the stacks of these items with room, then what is left in the first free slot. As much as there is room
    /// for.
    fn take_anywhere(
        &self,
        name: &str,
        count: NonZeroU16,
        new_id: &mut impl FnMut() -> Option<ItemId>,
    ) -> Result<Vec<ItemOp>, Rejected> {
        let own = self.own();
        let mut ops = Vec::new();
        let mut left = Some(count);
        for (slot, there) in self.inventory.iter() {
            let Some(wanted) = left else {
                break;
            };
            if slot >= own.slots || !there.takes_new(name, None) {
                continue;
            }
            if let Some(count) = self.fitting(&own, there, wanted) {
                let into = own.stack(slot, there);
                ops.push(ItemOp::Add { into, count });
                left = NonZeroU16::new(wanted.get().saturating_sub(count.get()));
            }
        }
        if let Some((count, slot)) = left.zip(self.free_slot()) {
            ops.push(self.created(name, count, slot, new_id)?);
        }
        if ops.is_empty() {
            return Err(Rejected::NoRoom);
        }
        Ok(ops)
    }

    /// `count` of what the client saw are gone.
    pub(super) fn discard(&self, from: &Seen, count: NonZeroU16) -> Result<Vec<ItemOp>, Rejected> {
        self.may_take_any()?;
        if from.at.container != Container::Player {
            return Err(Rejected::Invalid);
        }
        let (_, held, from) = self.source(from)?;
        Ok(vec![gone(from, held, count)?])
    }

    /// Every stack of the player is gone, those in its grid too; one with stacks inside stays.
    pub(super) fn discard_all(&self, revision: u32) -> Result<Vec<ItemOp>, Rejected> {
        self.may_take_any()?;
        self.as_seen(revision)?;
        let own = self.own();
        let ops: Vec<ItemOp> = (self.inventory.iter())
            .filter_map(|(slot, held)| gone(own.stack(slot, held), held, held.quantity).ok())
            .collect();
        if ops.is_empty() {
            return Err(Rejected::Invalid);
        }
        Ok(ops)
    }
}

/// `count` of `from` are gone. Never a stack that holds others: nothing destroys these (ADR 0024).
fn gone(from: Stack, held: &HeldStack, count: NonZeroU16) -> Result<ItemOp, Rejected> {
    if held.holds_stacks() || count > from.quantity {
        return Err(Rejected::Invalid);
    }
    Ok(ItemOp::Destroy { from, count })
}

#[cfg(test)]
mod tests;
