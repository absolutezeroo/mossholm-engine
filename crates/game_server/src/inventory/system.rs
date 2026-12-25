//! The one item system (INV-23): every change to a stack goes through here, checked against the
//! inventory as the server holds it, applied to it, and recorded as the `ItemOp` of the tick's
//! batch.

use std::num::NonZeroU16;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack as SavedStack};
use game_protocol::SlotAction;
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::actions::{self, Planned, Rejected, Rules};
use super::{HeldStack, Inventory, InventoryLimits, ItemIds};
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

/// Why an operation did nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Refused {
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The entity holds no inventory: not a player, or gone (INV-27).
    NoInventory,
    /// Every slot is taken.
    Full,
    /// No id left for a new stack: the database reserved no new block.
    NoIds,
}

/// The players' inventories and what changing one needs.
#[derive(SystemParam)]
pub(crate) struct ItemSystem<'w, 's> {
    players: Query<'w, 's, (&'static SessionPlayer, &'static mut Inventory)>,
    items: Option<Res<'w, Items>>,
    ids: Option<ResMut<'w, ItemIds>>,
    limits: Res<'w, InventoryLimits>,
    saves: ResMut<'w, ChunkSaves>,
}

impl ItemSystem<'_, '_> {
    /// Does what `action` asks of the inventory of `player`: journaled, then applied, or
    /// nothing at all. The hotbar slot now held, if it selects one.
    pub(super) fn act(
        &mut self,
        player: Entity,
        action: &SlotAction,
    ) -> Result<Option<u16>, Rejected> {
        if !self.saves.accepts_edits() {
            return Err(Rejected::NotSaving);
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err(Rejected::NoInventory);
        };
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err(Rejected::NoInventory);
        };
        let rules = Rules {
            items,
            slots: self.limits.slots,
            owner: ItemOwner::Player(session.player),
        };
        match actions::plan(&inventory, &rules, action, || ids.allocate())? {
            Planned::Select(slot) => Ok(Some(slot)),
            Planned::Ops(ops) => {
                for op in ops {
                    // Never refused here: the saves accept edits, and only a reply halts them.
                    if !self.saves.record_item_op(op.clone()) {
                        break;
                    }
                    actions::apply(&mut inventory, &op);
                }
                inventory.revision = inventory.revision.wrapping_add(1);
                Ok(None)
            }
        }
    }

    /// Gives `count` items of type `kind` to the player `player`: into its stacks of the type
    /// with room first, then into free slots. How many were given, fewer than `count` once the
    /// inventory is full.
    pub(crate) fn give(
        &mut self,
        player: Entity,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<u32, Refused> {
        if !self.saves.accepts_edits() {
            return Err(Refused::NotSaving);
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err(Refused::NoInventory);
        };
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err(Refused::NoInventory);
        };
        let Some(kind) = items.get(kind) else {
            return Err(Refused::NoInventory);
        };
        let owner = ItemOwner::Player(session.player);
        let mut left = count;
        for (&slot, stack) in &mut inventory.stacks {
            if stack.name != kind.name {
                continue;
            }
            let room = kind.max_stack.saturating_sub(stack.quantity.get());
            let Some(added) = part(room, left) else {
                continue;
            };
            let Some(grown) = stack.quantity.checked_add(added.get()) else {
                continue;
            };
            let into = SavedStack {
                item: stack.item,
                at: ItemSlot { owner, slot },
                quantity: stack.quantity,
            };
            if !self
                .saves
                .record_item_op(ItemOp::Add { into, count: added })
            {
                break;
            }
            stack.quantity = grown;
            left -= u32::from(added.get());
        }
        while let Some(quantity) = part(kind.max_stack, left) {
            let Some(slot) = inventory.free_slot(self.limits.slots) else {
                break;
            };
            let Some(item) = ids.allocate() else {
                if left == count {
                    return Err(Refused::NoIds);
                }
                break;
            };
            let stack = SavedStack {
                item,
                at: ItemSlot { owner, slot },
                quantity,
            };
            let name = kind.name.clone();
            if !self.saves.record_item_op(ItemOp::Create { stack, name }) {
                break;
            }
            let name = kind.name.clone();
            let held = HeldStack {
                item,
                name,
                quantity,
            };
            inventory.stacks.insert(slot, held);
            left -= u32::from(quantity.get());
        }
        match count - left {
            0 => Err(Refused::Full),
            given => {
                inventory.revision = inventory.revision.wrapping_add(1);
                Ok(given)
            }
        }
    }
}

/// As much of `left` as `room` holds, `None` for nothing.
fn part(room: u16, left: u32) -> Option<NonZeroU16> {
    NonZeroU16::new(u16::try_from(left).map_or(room, |left| left.min(room)))
}
