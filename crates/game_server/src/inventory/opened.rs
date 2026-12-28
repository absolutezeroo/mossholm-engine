//! The screen of a stack that holds stacks (`docs/specs/item-components.md`, ADR 0088 amended): its player uses it
//! in hand, and sees and moves what is inside as it does a container's.
//!
//! What is inside belongs to the holder and the holder to its player, whose inventory's revision is the one the
//! client is told: whatever changes one raises it. An action works on what is inside taken apart
//! ([`OpenedHolder`]), judged by the same rules as a container's, then puts it back ([`put_back`]).
//!
//! The screen stays open as long as the same stack lies in the same slot: moved, thrown, put aside or left at death,
//! it closes at the end of the tick, and no action finds it meanwhile.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::prelude::*;
use game_persistence::{ItemOp, ItemOwner};
use game_protocol::ItemId;

use super::system::{ItemSystem, OpenContainer, Shown};
use super::{HeldStack, Inventory, Takes};
use crate::screens::PackScreens;

/// What is inside a stack, as the open screen shows it.
pub(super) struct OpenedHolder {
    item: ItemId,
    inventory: Inventory,
    takes: Takes,
    /// The slots both the screen and the item count.
    slots: u16,
    /// The most one of them holds.
    per_slot: u16,
}

impl OpenedHolder {
    /// As the screen session `session` shows it.
    pub(super) fn shown(&self, session: u16) -> Shown<'_> {
        Shown {
            session,
            owner: ItemOwner::Item(self.item),
            slots: self.slots,
            inventory: &self.inventory,
            takes: Some(&self.takes),
            per_slot: Some(self.per_slot),
        }
    }

    /// The same, to be changed.
    pub(super) fn open(&mut self, session: u16) -> OpenContainer<'_> {
        OpenContainer {
            session,
            owner: ItemOwner::Item(self.item),
            slots: self.slots,
            inventory: &mut self.inventory,
            takes: Some(&self.takes),
            per_slot: Some(self.per_slot),
        }
    }
}

/// The stack `item` of `inventory`, if it still lies alone in `slot`.
fn still_there(inventory: &Inventory, (slot, item): (u16, ItemId)) -> Option<&HeldStack> {
    (inventory.get(slot)).filter(|held| held.item == item && held.quantity == NonZeroU16::MIN)
}

/// What is inside the stack `item` in `slot`, at the revision of the inventory it lies in.
pub(super) fn inside_of(inventory: &Inventory, at: (u16, ItemId)) -> Option<Inventory> {
    let inside = still_there(inventory, at)?.inside.as_deref();
    Some(Inventory {
        stacks: inside.cloned().unwrap_or_default(),
        revision: inventory.revision(),
    })
}

/// `stacks` are all that is inside the stack `item` from now on.
pub(super) fn put_back(inventory: &mut Inventory, item: ItemId, stacks: BTreeMap<u16, HeldStack>) {
    if let Some(holder) = (inventory.stacks.values_mut()).find(|held| held.item == item) {
        holder.inside = (!stacks.is_empty()).then(|| Arc::new(stacks));
    }
}

/// How many stacks more `ops` leave to `owner`.
pub(super) fn grows(ops: &[ItemOp], owner: ItemOwner) -> isize {
    let is = |other: ItemOwner| isize::from(other == owner);
    ops.iter()
        .map(|op| match op {
            ItemOp::Move { from, to } => is(to.owner) - is(from.at.owner),
            ItemOp::Split { to, .. } => is(to.owner),
            ItemOp::Create { stack, .. } => is(stack.at.owner),
            ItemOp::Merge { from, count, .. } | ItemOp::Destroy { from, count }
                if *count == from.quantity =>
            {
                -is(from.at.owner)
            }
            _ => 0,
        })
        .sum()
}

impl ItemSystem<'_, '_> {
    /// What is inside the stack `at` of `player`, whose screen shows its first `slots`. None once it is not there,
    /// or opens nothing any more.
    pub(super) fn opened(
        &self,
        player: Entity,
        at: (u16, ItemId),
        slots: u16,
    ) -> Option<OpenedHolder> {
        let (_, inventory) = self.players.get(player).ok()?;
        let held = still_there(inventory, at)?;
        let (items, holders) = (self.items.as_deref()?, self.holders.as_deref()?);
        holders.0.screen(&held.name)?;
        let holds = items.get(items.id_of(&held.name)?)?.holds?;
        Some(OpenedHolder {
            item: at.1,
            inventory: inside_of(inventory, at)?,
            takes: Takes::of_holder(holders, &held.name),
            slots: slots.min(holds.slots),
            per_slot: holds.per_slot,
        })
    }

    /// The number of the screen that the use of the stack `at` of `player` opens, while it is there.
    pub(crate) fn screen_of_use(
        &self,
        player: Entity,
        at: (u16, ItemId),
        screens: &PackScreens,
    ) -> Option<u16> {
        let (_, inventory) = self.players.get(player).ok()?;
        let held = still_there(inventory, at)?;
        screens
            .defs
            .number_of(self.holders.as_deref()?.0.screen(&held.name)?)
    }

    /// Whether the stack `at` of `player` still lies alone where it was opened.
    pub(super) fn is_there(&self, player: Entity, at: (u16, ItemId)) -> bool {
        (self.players.get(player)).is_ok_and(|(_, inventory)| still_there(inventory, at).is_some())
    }
}

#[cfg(test)]
mod tests;
