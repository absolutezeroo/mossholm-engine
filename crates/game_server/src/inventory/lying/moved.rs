//! What blocks pick up and throw by themselves (ADR 0095): the ground's side of the moves of
//! `inventory::movers`.

use std::collections::BTreeSet;
use std::num::NonZeroU16;

use game_persistence::{ItemOp, ItemOwner, ItemSlot, RealmId, Stack as SavedStack};
use game_protocol::{ItemId, LyingId};
use game_sim::LyingBody;
use game_voxel::{BlockPos, ChunkPos, Face, SUB_BLOCK_UNITS, SubBlockPos};

use super::{saved, tossing};
use crate::inventory::Inventory;
use crate::inventory::actions::{Sides, apply_across};
use crate::inventory::movers::{Filled, NotYet, parted};
use crate::inventory::system::ItemSystem;
use crate::lying::Watcher;
use crate::mechanisms::movers::Moving;

/// What a block finds to pick up.
pub(in crate::inventory) enum Lifted {
    /// This one, by this operation.
    One(LyingId, ItemOp),
    /// One that nobody may have before that date.
    Later(u64),
    Nothing,
}

/// How the stack `item` leaves the block of `cell` by its side `side`.
pub(in crate::inventory) fn casting(cell: BlockPos, side: Face, item: ItemId) -> LyingBody {
    LyingBody::cast(cell, side, tossing(item))
}

/// The middle of `cell`: where what a block picks up goes.
pub(super) fn middle_of(cell: BlockPos) -> SubBlockPos {
    let SubBlockPos { x, y, z } = SubBlockPos::from_block(cell);
    let half = SUB_BLOCK_UNITS / 2;
    SubBlockPos::new(
        x.saturating_add(half),
        y.saturating_add(half),
        z.saturating_add(half),
    )
}

impl ItemSystem<'_, '_> {
    /// The cells where what lies in `realm` changed since the last call and the chunks where it was read, for
    /// the blocks that pick it up; `watched`: whether there are some. `None` where nothing can lie.
    pub(in crate::inventory) fn stirred(
        &mut self,
        realm: RealmId,
        watched: bool,
    ) -> Option<(BTreeSet<BlockPos>, BTreeSet<ChunkPos>)> {
        let floor = self.ground.open(realm)?;
        Some(floor.lying.take_stirred(Watcher::Gathering, watched))
    }

    /// The first stack lying in the cells from `low` to `high` that `moving` picks up and that `filled` has room
    /// for, or some of it.
    pub(in crate::inventory) fn lying_for(
        &mut self,
        filled: &Filled<'_>,
        (low, high): (BlockPos, BlockPos),
        moving: &Moving,
    ) -> Result<Lifted, NotYet> {
        let (Some(items), Some(ids), Some(floor)) =
            (&self.items, &mut self.ids, self.ground.open(filled.realm))
        else {
            return Ok(Lifted::Nothing);
        };
        let mut later: Option<u64> = None;
        for id in floor.lying.within(low, high) {
            let Some((lies, held)) = floor.held(id) else {
                continue;
            };
            let Some(count) = NonZeroU16::new(held.quantity.get().min(moving.count)) else {
                continue;
            };
            if !moving.takes(&held.name) || !lies.gathered.is_so() {
                continue;
            }
            // As for a player: what was thrown is first seen to fly.
            if lies.taken_from > floor.now {
                let from = lies.taken_from;
                later = Some(later.map_or(from, |date| date.min(from)));
                continue;
            }
            let from = saved(filled.realm, lies, held);
            let op = filled.takes((held, from), count, items, || ids.allocate())?;
            if let Some(op) = op {
                return Ok(Lifted::One(id, op));
            }
        }
        Ok(later.map_or(Lifted::Nothing, Lifted::Later))
    }

    /// Does `op`, found by [`Self::lying_for`] for what lies as `id`, to `inventory`, that of the block of
    /// `cell` of `realm`: whether it was.
    pub(in crate::inventory) fn lift(
        &mut self,
        id: LyingId,
        op: &ItemOp,
        (realm, cell, inventory): (RealmId, BlockPos, &mut Inventory),
    ) -> bool {
        let Some(mut floor) = self.ground.open(realm) else {
            return false;
        };
        let Some(chunk) = floor.held(id).map(|(lies, _)| lies.at.0) else {
            return false;
        };
        // Never refused here: the saves accept edits, and only a reply halts them.
        if !self.saves.record_item_op(op.clone()) {
            return false;
        }
        let mut sides = Sides {
            own: (ItemOwner::Block(realm, cell), &mut *inventory),
            other: Some((ItemOwner::Lying(realm, chunk), floor.inventory(chunk))),
            ground: None,
        };
        apply_across(&mut sides, op);
        inventory.revision = inventory.revision.wrapping_add(1);
        let left = floor.held(id).map_or(0, |(_, held)| held.quantity.get());
        floor.lying.take(id, middle_of(cell), left);
        floor.tidy(chunk);
        true
    }

    /// Throws `count` items of the slot `slot` of the block of `cell` of `realm`, whose stacks are `inventory`, as `body`
    /// says.
    pub(in crate::inventory) fn cast(
        &mut self,
        (realm, cell): (RealmId, BlockPos),
        (slot, count): (u16, NonZeroU16),
        inventory: &mut Inventory,
        body: LyingBody,
    ) -> Result<(), NotYet> {
        let (Some(items), Some(ids), Some(mut floor)) =
            (&self.items, &mut self.ids, self.ground.open(realm))
        else {
            return Err(NotYet);
        };
        let held = inventory.get(slot).ok_or(NotYet)?;
        let chunk = body.cell().chunk();
        if !floor.takes_inside(chunk, held) {
            return Err(NotYet);
        }
        let owner = ItemOwner::Block(realm, cell);
        let from = SavedStack {
            item: held.item,
            at: ItemSlot { owner, slot },
            quantity: held.quantity,
        };
        let lifetime = floor.lifetime(&held.name, floor.limits.lifetime);
        let to = floor.slot(chunk, items, &mut self.saves).ok_or(NotYet)?;
        let op = parted(from, count, to, || ids.allocate())?;
        // Never refused here: the saves accept edits, and only a reply halts them.
        if !self.saves.record_item_op(op.clone()) {
            return Err(NotYet);
        }
        let mut sides = Sides {
            own: (owner, &mut *inventory),
            other: None,
            ground: Some((to.owner, floor.inventory(chunk))),
        };
        apply_across(&mut sides, &op);
        inventory.revision = inventory.revision.wrapping_add(1);
        // Neither gathered nor thrown by a player: nothing says how it came in the block.
        let of_nobody = (None, None);
        let at = (chunk, to.slot);
        floor.comes(
            at,
            (body, None, lifetime),
            of_nobody,
            items,
            &mut self.saves,
        );
        Ok(())
    }
}
