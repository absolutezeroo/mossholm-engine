//! The one item system (INV-23): every change to a stack goes through here, checked against the
//! inventory as the server holds it, applied to it, and recorded as the `ItemOp` of the tick's
//! batch.

use std::num::NonZeroU16;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::items::ItemType;
use game_content::screens::SlotHolder;
use game_net::PaysForBlocks;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, ModWrite, Stack as SavedStack};
use game_protocol::{ItemId, PlayerId, SlotAction};
use game_sim::{Blocks, Items};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ItemTypeId};

use super::actions::{self, Other, Planned, Rejected, Rules, Sides};
use super::moves::{self, Holder, SlotChange};
use super::{HeldStack, Inventory, InventoryLimits, ItemIds, SelectedSlot};
use crate::edit::{BlockStock, FrameEdits, PaidBuilding};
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

/// The container a player has open, as an action may change it.
pub(super) struct OpenContainer<'a> {
    /// The screen session that shows it.
    pub(super) session: u16,
    pub(super) cell: BlockPos,
    /// The slots its screen counts.
    pub(super) slots: u16,
    pub(super) inventory: &'a mut Inventory,
}

const NOT_SAVING: &str = "the world is not being saved";

/// A container as whoever asks for an item and a count changes it.
pub(crate) struct ContainerSlots<'a> {
    pub(crate) cell: BlockPos,
    /// The slots its screen counts.
    pub(crate) slots: u16,
    pub(crate) inventory: &'a mut Inventory,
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
    /// Does what `action` asks of the inventory of `player` and of the `container` it has
    /// open: journaled, then applied, or nothing at all. The hotbar slot now held, if it
    /// selects one.
    pub(super) fn act(
        &mut self,
        player: Entity,
        action: &SlotAction,
        groups: &[(SlotHolder, u16)],
        container: Option<OpenContainer<'_>>,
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
        let owner = ItemOwner::Player(session.player);
        let planned = {
            let rules = Rules {
                items,
                slots: self.limits.slots,
                groups,
                owner,
                other: container.as_ref().map(|open| Other {
                    session: open.session,
                    inventory: open.inventory,
                    owner: ItemOwner::Block(open.cell),
                    slots: open.slots,
                }),
            };
            actions::plan(&inventory, &rules, action, || ids.allocate())?
        };
        let ops = match planned {
            Planned::Select(slot) => return Ok(Some(slot)),
            Planned::Ops(ops) => ops,
        };
        let mut sides = Sides {
            own: (owner, &mut inventory),
            other: container.map(|open| (ItemOwner::Block(open.cell), open.inventory)),
        };
        // Which of the two the operations changed: each has its revision.
        let mut changed = (false, false);
        for op in ops {
            // Never refused here: the saves accept edits, and only a reply halts them.
            if !self.saves.record_item_op(op.clone()) {
                break;
            }
            actions::apply_across(&mut sides, &op);
            for holder in op.owners() {
                if holder == owner {
                    changed.0 = true;
                } else {
                    changed.1 = true;
                }
            }
        }
        if changed.0 {
            sides.own.1.revision = sides.own.1.revision.wrapping_add(1);
        }
        if let Some((_, theirs)) = sides.other.filter(|_| changed.1) {
            theirs.revision = theirs.revision.wrapping_add(1);
        }
        Ok(None)
    }

    /// What `action` would change in the slots of the `container` `player` has open, without
    /// doing it: empty for an action that would do nothing.
    pub(super) fn would_move(
        &self,
        player: Entity,
        action: &SlotAction,
        groups: &[(SlotHolder, u16)],
        container: (u16, BlockPos, u16, &Inventory),
    ) -> Option<(PlayerId, Vec<SlotChange>)> {
        let (session, inventory) = self.players.get(player).ok()?;
        let (number, cell, slots, held) = container;
        let owner = ItemOwner::Player(session.player);
        let rules = Rules {
            items: self.items.as_deref()?,
            slots: self.limits.slots,
            groups,
            owner,
            other: Some(Other {
                session: number,
                inventory: held,
                owner: ItemOwner::Block(cell),
                slots,
            }),
        };
        // Nothing is made of this plan: any id will do for a part cut off.
        let ids = || ItemId::new(u64::MAX);
        let Ok(Planned::Ops(ops)) = actions::plan(inventory, &rules, action, ids) else {
            return Some((session.player, Vec::new()));
        };
        let (mut mine, mut theirs) = (inventory.clone(), held.clone());
        let mut sides = Sides {
            own: (owner, &mut mine),
            other: Some((ItemOwner::Block(cell), &mut theirs)),
        };
        for op in &ops {
            actions::apply_across(&mut sides, op);
        }
        Some((session.player, moves::slot_changes(held, &theirs, slots)))
    }

    /// A tool of type `kind` did a piece of work (ADR 0023): one use more of the stack in
    /// `selected` if it is one, else of the first that is, destroyed at its last. Nothing for a
    /// player without one: what the hand holds is still the client's claim.
    pub(super) fn wear(&mut self, player: Entity, kind: ItemTypeId, selected: u16) {
        if !self.saves.accepts_edits() {
            return;
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return;
        };
        let Some(kind) = self.items.as_ref().and_then(|items| items.get(kind)) else {
            return;
        };
        let Some(uses) = kind.durability else {
            return;
        };
        let is_one = |held: &HeldStack| held.name == kind.name && held.quantity == NonZeroU16::MIN;
        let found = inventory
            .get(selected)
            .filter(|held| is_one(held))
            .map(|held| (selected, held))
            .or_else(|| inventory.iter().find(|(_, held)| is_one(held)));
        let Some((slot, held)) = found else {
            return;
        };
        let from = SavedStack {
            item: held.item,
            at: ItemSlot {
                owner: ItemOwner::Player(session.player),
                slot,
            },
            quantity: held.quantity,
        };
        let op = if held.wear.saturating_add(1) >= uses {
            ItemOp::Destroy {
                from,
                count: held.quantity,
            }
        } else {
            ItemOp::Wear {
                from,
                wear: held.wear,
            }
        };
        if self.saves.record_item_op(op.clone()) {
            actions::apply(&mut inventory, &op);
            inventory.revision = inventory.revision.wrapping_add(1);
        }
    }

    /// One item that places `block` leaves the inventory of `player`, who placed it: from the
    /// stack in `selected` if that one places it, else from the first that does.
    pub(super) fn take_placed(
        &mut self,
        blocks: &BlockRegistry,
        player: Entity,
        block: BlockId,
        selected: u16,
    ) {
        if !self.saves.accepts_edits() {
            return;
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return;
        };
        let Some(items) = &self.items else {
            return;
        };
        let places_it = |held: &HeldStack| placed_by(items, blocks, &held.name) == Some(block);
        let found = inventory
            .get(selected)
            .filter(|held| places_it(held))
            .map(|held| (selected, held))
            .or_else(|| inventory.iter().find(|(_, held)| places_it(held)));
        let Some((slot, held)) = found else {
            return;
        };
        let op = ItemOp::Destroy {
            from: SavedStack {
                item: held.item,
                at: ItemSlot {
                    owner: ItemOwner::Player(session.player),
                    slot,
                },
                quantity: held.quantity,
            },
            count: NonZeroU16::MIN,
        };
        if self.saves.record_item_op(op.clone()) {
            actions::apply(&mut inventory, &op);
            inventory.revision = inventory.revision.wrapping_add(1);
        }
    }

    /// The stack of `player` in `slot`.
    pub(crate) fn held(&self, player: Entity, slot: u16) -> Option<&HeldStack> {
        let (_, inventory) = self.players.get(player).ok()?;
        inventory.get(slot)
    }

    /// The player `player` consumed one of the stack `item` in `slot`: one less of it, or one use more
    /// of an item that wears, destroyed at its last. Once one is gone, the item named `leaves` comes in
    /// the slot it freed, else in a stack of it or a free slot. All of it or nothing; why not, in words.
    pub(crate) fn consume(
        &mut self,
        player: Entity,
        slot: u16,
        item: ItemId,
        leaves: Option<&str>,
    ) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the world has no items");
        };
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err("the player has no inventory");
        };
        let owner = ItemOwner::Player(session.player);
        let held = (inventory.get(slot))
            .filter(|held| held.item == item)
            .ok_or("the stack is gone")?;
        let named = |name: &str| items.id_of(name).and_then(|kind| items.get(kind));
        let from = SavedStack {
            item,
            at: ItemSlot { owner, slot },
            quantity: held.quantity,
        };
        let uses = named(&held.name).and_then(|kind| kind.durability);
        let one = match uses {
            Some(uses) if held.wear.saturating_add(1) < uses => ItemOp::Wear {
                from,
                wear: held.wear,
            },
            _ => ItemOp::Destroy {
                from,
                count: NonZeroU16::MIN,
            },
        };
        let goes = matches!(one, ItemOp::Destroy { .. });
        // Worked out on a copy: refused, nothing changed.
        let mut next = inventory.clone();
        actions::apply(&mut next, &one);
        let left = match leaves.filter(|_| goes) {
            None => None,
            Some(name) => {
                let kind = named(name).ok_or("no such item is left")?;
                let freed = next.get(slot).is_none().then_some(slot);
                let grown = (next.iter())
                    .find(|(_, held)| {
                        held.name == kind.name && held.quantity.get() < kind.max_stack
                    })
                    .filter(|_| freed.is_none())
                    .map(|(slot, held)| SavedStack {
                        item: held.item,
                        at: ItemSlot { owner, slot },
                        quantity: held.quantity,
                    });
                Some(match grown {
                    Some(into) => ItemOp::Add {
                        into,
                        count: NonZeroU16::MIN,
                    },
                    None => {
                        let slot = (freed.or_else(|| next.free_slot(self.limits.slots)))
                            .ok_or("no room for what it leaves")?;
                        let stack = SavedStack {
                            item: ids.allocate().ok_or("no id for what it leaves")?,
                            at: ItemSlot { owner, slot },
                            quantity: NonZeroU16::MIN,
                        };
                        let name = kind.name.clone();
                        ItemOp::Create { stack, name }
                    }
                })
            }
        };
        for op in std::iter::once(one).chain(left) {
            // Never refused here: the saves accept edits, and only a reply halts them.
            if !self.saves.record_item_op(op.clone()) {
                return Err(NOT_SAVING);
            }
            actions::apply(&mut inventory, &op);
        }
        inventory.revision = inventory.revision.wrapping_add(1);
        Ok(())
    }

    /// The saves, which this holds: for what is saved with a change of items, in the same batch.
    pub(crate) fn saves(&mut self) -> &mut ChunkSaves {
        &mut self.saves
    }

    /// Stops the saves, which this holds: what is in memory is no longer to be trusted.
    pub(crate) fn halt_saves(&mut self, why: &'static str) {
        self.saves.halt(why);
    }

    /// What mods noted of what they were told, saved with what they were given: one batch.
    pub(crate) fn record_mod_data(&mut self, writes: impl IntoIterator<Item = ModWrite>) {
        self.saves.record_mod_data(writes);
    }

    /// The inventory of `player`, moved out while the scripts read it: nothing else may run
    /// before [`Self::give_back`]. Moved, not copied, and marked as unchanged.
    pub(crate) fn lend(&mut self, player: Entity) -> Option<Inventory> {
        let (_, mut inventory) = self.players.get_mut(player).ok()?;
        Some(std::mem::take(inventory.bypass_change_detection()))
    }

    /// Puts back what [`Self::lend`] moved out.
    pub(crate) fn give_back(&mut self, player: Entity, lent: Inventory) {
        if let Ok((_, mut inventory)) = self.players.get_mut(player) {
            *inventory.bypass_change_detection() = lent;
        }
    }

    /// Takes `count` items of type `kind` from the player `player`, all of them or none: from
    /// its most worn stacks first, then from its last slots, which leaves the hand's to last.
    /// Why not, in words.
    pub(crate) fn take(
        &mut self,
        player: Entity,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err("the player has no inventory");
        };
        let Some(kind) = self.items.as_ref().and_then(|items| items.get(kind)) else {
            return Err("no such item");
        };
        let owner = ItemOwner::Player(session.player);
        let held = (owner, u16::MAX);
        destroy(&mut self.saves, &mut inventory, held, &kind.name, count)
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
        let into = Room {
            owner: ItemOwner::Player(session.player),
            merge_below: u16::MAX,
            free_below: self.limits.slots,
        };
        fill(&mut self.saves, ids, &mut inventory, into, kind, count)
    }

    /// Puts `count` items of type `kind` in a container, all of them or none.
    pub(crate) fn give_into(
        &mut self,
        into: ContainerSlots<'_>,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let Some(kind) = items.get(kind) else {
            return Err("no such item");
        };
        if moves::room(into.inventory, into.slots, &kind.name, kind.max_stack) < count {
            return Err("no room for them");
        }
        let room = Room {
            owner: ItemOwner::Block(into.cell),
            merge_below: into.slots,
            free_below: into.slots,
        };
        match fill(&mut self.saves, ids, into.inventory, room, kind, count) {
            Ok(given) if given == count => Ok(()),
            // Room was counted: only the ids can run out.
            _ => Err("no id is left for a new stack"),
        }
    }

    /// Takes `count` items of type `kind` out of a container, all of them or none, as
    /// [`Self::take`].
    pub(crate) fn take_from(
        &mut self,
        from: ContainerSlots<'_>,
        kind: ItemTypeId,
        count: u32,
    ) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let Some(kind) = self.items.as_ref().and_then(|items| items.get(kind)) else {
            return Err("no such item");
        };
        let held = (ItemOwner::Block(from.cell), from.slots);
        destroy(&mut self.saves, from.inventory, held, &kind.name, count)
    }

    /// Moves `count` items of type `kind` from the player `player` into a container, or back
    /// with `withdraw`: all of them or none, in one tick's batch, each stack moved whole
    /// keeping its id and its wear.
    pub(crate) fn transfer(
        &mut self,
        player: Entity,
        container: ContainerSlots<'_>,
        kind: ItemTypeId,
        count: u32,
        withdraw: bool,
    ) -> Result<(), &'static str> {
        if !self.saves.accepts_edits() {
            return Err(NOT_SAVING);
        }
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return Err("the player has no inventory");
        };
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let Some(kind) = items.get(kind) else {
            return Err("no such item");
        };
        // A player's stacks past the limit are still its own; new ones stay below it.
        let own = Holder {
            owner: ItemOwner::Player(session.player),
            inventory: &inventory,
            slots: if withdraw {
                self.limits.slots
            } else {
                u16::MAX
            },
        };
        let theirs = Holder {
            owner: ItemOwner::Block(container.cell),
            inventory: container.inventory,
            slots: container.slots,
        };
        let (from, to) = if withdraw {
            (theirs, own)
        } else {
            (own, theirs)
        };
        let ids = || ids.allocate();
        let (ops, from, to) = moves::plan(from, to, &kind.name, kind.max_stack, count, ids)?;
        for op in ops {
            // Only halted saves refuse, and only a reply halts them: never part of the way.
            if !self.saves.record_item_op(op) {
                return Err(NOT_SAVING);
            }
        }
        let (mine, theirs) = if withdraw { (to, from) } else { (from, to) };
        let revision = inventory.revision.wrapping_add(1);
        *inventory = Inventory { revision, ..mine };
        let revision = container.inventory.revision.wrapping_add(1);
        *container.inventory = Inventory { revision, ..theirs };
        Ok(())
    }
}

/// Where new items may go.
struct Room {
    owner: ItemOwner,
    /// The stacks of these slots are topped up.
    merge_below: u16,
    /// New stacks take the free ones of these slots.
    free_below: u16,
}

/// Into `inventory`, `count` items of `kind` as `room` allows: how many went in.
fn fill(
    saves: &mut ChunkSaves,
    ids: &mut ItemIds,
    inventory: &mut Inventory,
    room: Room,
    kind: &ItemType,
    count: u32,
) -> Result<u32, Refused> {
    let owner = room.owner;
    let mut left = count;
    for (&slot, stack) in &mut inventory.stacks {
        if slot >= room.merge_below || stack.name != kind.name {
            continue;
        }
        let space = kind.max_stack.saturating_sub(stack.quantity.get());
        let Some(added) = part(space, left) else {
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
        if !saves.record_item_op(ItemOp::Add { into, count: added }) {
            break;
        }
        stack.quantity = grown;
        left -= u32::from(added.get());
    }
    while let Some(quantity) = part(kind.max_stack, left) {
        let Some(slot) = inventory.free_slot(room.free_below) else {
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
        if !saves.record_item_op(ItemOp::Create { stack, name }) {
            break;
        }
        let name = kind.name.clone();
        let held = HeldStack {
            item,
            name,
            quantity,
            wear: 0,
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

/// Destroys `count` items named `name` among the slots of `held`, all of them or none.
fn destroy(
    saves: &mut ChunkSaves,
    inventory: &mut Inventory,
    (owner, slots): (ItemOwner, u16),
    name: &str,
    count: u32,
) -> Result<(), &'static str> {
    if moves::held(inventory, slots, name) < count {
        return Err("fewer are held");
    }
    let mut found: Vec<(u16, u16, NonZeroU16, ItemId)> = inventory
        .iter()
        .filter(|(slot, held)| *slot < slots && held.name == name)
        .map(|(slot, held)| (held.wear, slot, held.quantity, held.item))
        .collect();
    found.sort_unstable_by_key(|&(wear, slot, ..)| std::cmp::Reverse((wear, slot)));
    let mut left = count;
    for (_, slot, quantity, item) in found {
        let Some(taken) = part(quantity.get(), left) else {
            break;
        };
        let op = ItemOp::Destroy {
            from: SavedStack {
                item,
                at: ItemSlot { owner, slot },
                quantity,
            },
            count: taken,
        };
        // Never refused here: the saves accept edits, and only a reply halts them.
        if !saves.record_item_op(op.clone()) {
            break;
        }
        actions::apply(inventory, &op);
        left -= u32::from(taken.get());
    }
    inventory.revision = inventory.revision.wrapping_add(1);
    Ok(())
}

/// Wears the tools the frame's breaks used, in the tick's batch after their blocks.
pub(crate) fn wear_tools(
    mut frame: ResMut<'_, FrameEdits>,
    selected: Query<'_, '_, &SelectedSlot>,
    mut items: ItemSystem<'_, '_>,
) {
    let used = frame.take_tools_used();
    // A frame that never reached the journal stops the saves: nothing more joins them.
    if frame.is_unjournaled() {
        return;
    }
    for (player, kind) in used {
        let slot = selected.get(player).map_or(0, |selected| selected.0);
        items.wear(player, kind, slot);
    }
}

/// Takes the item of each block the frame placed out of an inventory, in the tick's batch with
/// the block (INV-24).
pub(crate) fn take_placed(
    mut frame: ResMut<'_, FrameEdits>,
    selected: Query<'_, '_, &SelectedSlot>,
    blocks: Option<Res<'_, Blocks>>,
    mut items: ItemSystem<'_, '_>,
) {
    let placed = frame.take_placed();
    let Some(blocks) = blocks else {
        return;
    };
    for (player, block) in placed {
        let slot = selected.get(player).map_or(0, |selected| selected.0);
        items.take_placed(&blocks, player, block, slot);
    }
}

/// The block the item `name` places.
fn placed_by(items: &Items, blocks: &BlockRegistry, name: &str) -> Option<BlockId> {
    let item = items.get(items.id_of(name)?)?;
    blocks.default_state(blocks.type_of(item.places.as_deref()?)?)
}

/// Tells each new player's client that placed blocks are paid for here.
pub(super) fn mark_paying(
    paid: Option<Res<'_, PaidBuilding>>,
    players: Query<'_, '_, Entity, Added<Inventory>>,
    mut commands: Commands<'_, '_>,
) {
    if paid.is_none() {
        return;
    }
    for player in &players {
        commands.entity(player).insert(PaysForBlocks);
    }
}

/// Counts anew what each player whose inventory changed may place.
pub(crate) fn count_stocks(
    items: Option<Res<'_, Items>>,
    blocks: Option<Res<'_, Blocks>>,
    mut players: Query<'_, '_, (&Inventory, &mut BlockStock), Changed<Inventory>>,
) {
    let (Some(items), Some(blocks)) = (items, blocks) else {
        return;
    };
    for (inventory, mut stock) in &mut players {
        stock.0.clear();
        for (_, held) in inventory.iter() {
            if let Some(block) = placed_by(&items, &blocks, &held.name) {
                let left = stock.0.entry(block).or_default();
                *left = left.saturating_add(u32::from(held.quantity.get()));
            }
        }
    }
}

/// As much of `left` as `room` holds, `None` for nothing.
fn part(room: u16, left: u32) -> Option<NonZeroU16> {
    NonZeroU16::new(u16::try_from(left).map_or(room, |left| left.min(room)))
}
