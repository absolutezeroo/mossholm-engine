//! Stacks that wait for a player (`ItemOwner::Waiting`, ADR 0109): taken into their slots, or gone once nobody took them. The
//! database's writer alone puts one there; `crate::waiting` says which wait, and until when.

use bevy::prelude::Entity;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack};
use game_protocol::PlayerId;

use super::moves::{Receiver, pour, room_in};
use super::system::NOT_SAVING;
use super::{HeldStack, Inventory, ItemSystem};

impl ItemSystem<'_, '_> {
    /// The stack in `slot` of what waits for `player`, `waits`, goes to their slots, as much of it as there is room for, in the tick's
    /// batch: how many items. One that holds stacks goes whole, or not at all.
    pub(crate) fn take_waiting(
        &mut self,
        player: Entity,
        waits: &mut Inventory,
        slot: u16,
    ) -> Result<u16, &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let stack = waits.get(slot).ok_or("nothing waits there")?;
        let (whose, mut inventory) = (self.players.get_mut(player)).map_err(|_| "no player")?;
        let slots = self.limits.slots;
        // One that no pack has any more is moved as it is.
        let most = (self.items.as_ref())
            .and_then(|items| items.get(items.id_of(&stack.name)?))
            .map_or(stack.quantity.get(), |kind| kind.max_stack);
        let room = if stack.holds_stacks() {
            u32::from(stack.quantity.get())
        } else {
            let data = stack.data.as_ref();
            room_in(&inventory, 0..slots, &stack.name, data, most)
        };
        let part = u16::try_from(room).unwrap_or(u16::MAX).min(most);
        if part == 0 {
            return Ok(0);
        }
        let ids = &mut self.ids;
        let mut ids = || ids.as_mut()?.allocate();
        let mut ops = Vec::new();
        let mut own = inventory.clone();
        let into = Receiver {
            owner: ItemOwner::Player(whose.player),
            inventory: &mut own,
            slots,
            takes: &|_| true,
        };
        let from = (ItemOwner::Waiting(whose.player), &mut *waits, slot);
        let moved = pour(&mut ops, from, into, (part, most), &mut ids);
        // What was done before it was cut short stays done: both sides have it.
        for op in ops {
            // Never refused here: the saves accept edits, and only a reply halts them.
            let _ = self.saves.record_item_op(op);
        }
        inventory.take_on(own);
        moved
    }

    /// The stack in `slot` of what waits for `whose`, `waits`, is gone with what it holds: nobody took it in time. `false`, and nothing
    /// done, while nothing can be saved.
    pub(crate) fn drop_waiting(
        &mut self,
        whose: PlayerId,
        waits: &mut Inventory,
        slot: u16,
    ) -> bool {
        if !self.saves.accepts_edits() {
            return false;
        }
        let Some(stack) = waits.stacks.remove(&slot) else {
            return true;
        };
        let gone = |stack: &HeldStack, owner, slot| ItemOp::Destroy {
            from: Stack {
                item: stack.item,
                at: ItemSlot { owner, slot },
                quantity: stack.quantity,
            },
            count: stack.quantity,
        };
        let inside = stack.inside.iter().flat_map(|inside| inside.iter());
        for (&place, held) in inside {
            let _ = (self.saves).record_item_op(gone(held, ItemOwner::Item(stack.item), place));
        }
        let _ = (self.saves).record_item_op(gone(&stack, ItemOwner::Waiting(whose), slot));
        true
    }
}

impl Inventory {
    /// This, with one stack more, in its slot.
    pub(crate) fn with_stored(&mut self, stored: game_persistence::StoredStack) {
        let (slot, stack) = super::held_stack(stored);
        self.stacks.insert(slot, stack);
    }
}
