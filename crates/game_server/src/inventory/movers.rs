//! The stacks that blocks move without a player (ADR 0095): from a container to the one beside it, from the
//! world into one, from one into the world. Which block has something to do, and when, is
//! `mechanisms::movers`'; here one move is made, of one stack, as one operation of the tick's batch (INV-23).
//!
//! What a block brings to a slot in a tick is taken from there by no other block in that tick: a row of them
//! carries a thing one block at a time, whatever the order they are gone through.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, RealmId, Stack as SavedStack};
use game_protocol::ItemId;
use game_sim::{Blocks, VoxelWorld, overlaps_solid};
use game_voxel::{BlockId, BlockPos, Face};

use super::actions::{Sides, apply_across};
use super::containers::{ContainerBlocks, Containers};
use super::lying::{Lifted, casting};
use super::system::ItemSystem;
use super::takes::Takes;
use super::{HeldStack, Inventory};
use crate::mechanisms::movers::{Moving, Way, Went};
use crate::mechanisms::{BlockUpdates, BlockWorks, MoverRules};
use crate::protected::Areas;
use crate::realm::{RealmBlocks, Realms, Turns};
use crate::world::WorldClock;

/// Default and range of `moves_per_tick`.
pub(crate) const DEFAULT_MOVES_PER_TICK: u32 = 256;
pub(crate) const MOVES_PER_TICK_RANGE: RangeInclusive<u32> = 1..=4096;

/// The ticks before what could not be done, for want of ids or of room among what lies in a chunk, is tried
/// again.
const TRIED_AGAIN: u64 = 30;

/// The bound of what blocks move by themselves in one tick (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct MoversLimits {
    /// The moves, and the looks that find nothing, all blocks together: the others wait for the next tick.
    pub moves_per_tick: usize,
}

impl Default for MoversLimits {
    fn default() -> Self {
        Self {
            moves_per_tick: DEFAULT_MOVES_PER_TICK as usize,
        }
    }
}

/// It could be done and is to be tried again: there is no id for a stack that would be split, or no place left
/// among what lies in a chunk.
pub(super) struct NotYet;

/// A container that something goes into, and the slots it may go to.
pub(super) struct Filled<'a> {
    pub(super) realm: RealmId,
    pub(super) cell: BlockPos,
    inventory: &'a Inventory,
    /// Of the first of them that takes the thing at all, whether it has room or not.
    groups: &'a [Range<u16>],
    takes: &'a Takes,
    /// The stacks inside stacks it holds at most.
    inner_stacks: usize,
}

impl Filled<'_> {
    /// How up to `count` of `held`, saved as `from`, go in: onto the first stack that takes some, else into the
    /// first empty slot. `None`: not at all. One that holds stacks goes whole.
    pub(super) fn takes(
        &self,
        (held, from): (&HeldStack, SavedStack),
        count: NonZeroU16,
        items: &ItemRegistry,
        new_id: impl FnOnce() -> Option<ItemId>,
    ) -> Result<Option<ItemOp>, NotYet> {
        // One of a type the content lost stays where it is.
        let Some(most) = max_stack(items, &held.name) else {
            return Ok(None);
        };
        let whole = count >= from.quantity;
        if held.holds_stacks() && !whole {
            return Ok(None);
        }
        let allowed = |slot: &u16| self.takes.takes(*slot, &held.name, items);
        let group = (self.groups.iter()).find(|group| (*group).clone().any(|slot| allowed(&slot)));
        let Some(group) = group else {
            return Ok(None);
        };
        let slots = || group.clone().filter(allowed);
        let onto = slots().find_map(|slot| {
            let other = self.inventory.get(slot)?;
            let room = most.saturating_sub(other.quantity.get());
            let count = NonZeroU16::new(room.min(count.get()))?;
            held.stacks_with(other).then_some(ItemOp::Merge {
                from,
                into: saved((self.realm, self.cell), slot, other),
                count,
            })
        });
        if onto.is_some() {
            return Ok(onto);
        }
        let inside = (self.inventory.inside_total()).saturating_add(held.inside_len());
        if held.holds_stacks() && inside > self.inner_stacks {
            return Ok(None);
        }
        let Some(slot) = slots().find(|&slot| self.inventory.get(slot).is_none()) else {
            return Ok(None);
        };
        let to = ItemSlot {
            owner: ItemOwner::Block(self.realm, self.cell),
            slot,
        };
        parted(from, count, to, new_id).map(Some)
    }
}

/// The operation that puts `count` of `from` in the empty slot `to`: the stack itself when that is all of it.
pub(super) fn parted(
    from: SavedStack,
    count: NonZeroU16,
    to: ItemSlot,
    new_id: impl FnOnce() -> Option<ItemId>,
) -> Result<ItemOp, NotYet> {
    if count >= from.quantity {
        return Ok(ItemOp::Move { from, to });
    }
    Ok(ItemOp::Split {
        from,
        count,
        into: new_id().ok_or(NotYet)?,
        to,
    })
}

/// Where `op` puts something, and how much of it.
pub(super) fn brought(op: &ItemOp) -> Option<(ItemSlot, NonZeroU16)> {
    match *op {
        ItemOp::Move { from, to } => Some((to, from.quantity)),
        ItemOp::Split { count, to, .. } => Some((to, count)),
        ItemOp::Merge { into, count, .. } => Some((into.at, count)),
        ItemOp::Create { .. }
        | ItemOp::Destroy { .. }
        | ItemOp::Swap { .. }
        | ItemOp::Add { .. }
        | ItemOp::Wear { .. }
        | ItemOp::SetData { .. }
        | ItemOp::Turn { .. }
        | ItemOp::Mend { .. } => None,
    }
}

/// `held`, in the slot `slot` of the container of `cell` of `realm`, as it is saved.
fn saved((realm, cell): (RealmId, BlockPos), slot: u16, held: &HeldStack) -> SavedStack {
    SavedStack {
        item: held.item,
        at: ItemSlot {
            owner: ItemOwner::Block(realm, cell),
            slot,
        },
        quantity: held.quantity,
    }
}

fn max_stack(items: &ItemRegistry, name: &str) -> Option<u16> {
    Some(items.get(items.id_of(name)?)?.max_stack)
}

impl Moving {
    /// Whether it moves items of the type `name`.
    pub(super) fn takes(&self, name: &str) -> bool {
        (self.takes.as_ref()).is_none_or(|names| names.contains(name))
    }
}

/// What stands beside a block that moves stacks.
enum Beside {
    /// Its chunk is not loaded.
    Unknown,
    /// Nothing that holds stacks.
    Nothing,
    /// A container that nothing passes into or out of from there, or whose stacks cannot be read.
    Closed,
    /// One whose stacks are being read.
    Reading,
    Container {
        screen: u16,
        groups: Vec<Range<u16>>,
    },
}

/// What the moves of a tick in a realm go by.
struct Turn<'a> {
    now: u64,
    realm: RealmId,
    world: &'a VoxelWorld,
    kept: &'a ContainerBlocks,
    works: Option<&'a BlockWorks>,
    areas: Option<&'a Areas>,
    rules: &'a MoverRules,
    containers: &'a mut Containers,
    /// What this tick's moves brought to each slot of a container.
    came: BTreeMap<(BlockPos, u16), u16>,
}

/// What blocks move stacks in.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct MovedLand {
    world: Option<&'static RealmBlocks>,
    areas: Option<&'static Areas>,
    updates: Option<&'static mut BlockUpdates>,
    containers: &'static mut Containers,
}

/// What their moves go by, the same in every realm.
type MovesBy<'w> = (
    Option<Res<'w, Blocks>>,
    Res<'w, ContainerBlocks>,
    Option<Res<'w, BlockWorks>>,
);

/// One tick of the blocks that gather and throw: those something woke are given their time, then those whose
/// time has come make a move each, as many as the tick has room for, all realms together.
pub(super) fn run_movers(
    (clock, limits): (Res<'_, WorldClock>, Res<'_, MoversLimits>),
    mut realms: Realms<'_, '_, MovedLand>,
    by: MovesBy<'_>,
    mut system: ItemSystem<'_, '_>,
    mut turns: Local<'_, Turns>,
) {
    let mut room = limits.moves_per_tick;
    for realm in turns.of(&realms) {
        if let Some(land) = realms.get_mut(realm) {
            move_in((land, realm), &by, clock.ticks(), &mut system, &mut room);
        }
    }
}

/// [`run_movers`] in one realm, `room` being how many moves the tick may still make.
fn move_in(
    (land, realm): (MovedLandItem<'_, '_>, RealmId),
    (blocks, kept, works): &MovesBy<'_>,
    now: u64,
    system: &mut ItemSystem<'_, '_>,
    room: &mut usize,
) {
    let mut containers = land.containers;
    // Taken whether anything follows it or not, so that it never grows.
    let stirred = containers.take_stirred();
    let (Some(world), Some(blocks), Some(mut updates)) = (land.world, blocks, land.updates) else {
        return;
    };
    // Told here for both, those stirred being taken once.
    updates.senses.contents(stirred.iter().copied());
    if updates.movers.rules.is_empty() {
        return;
    }
    let movers = &mut updates.movers;
    for cell in stirred {
        movers.changed(cell);
    }
    let gathers = movers.has_boxes();
    if let Some((cells, chunks)) = system.stirred(realm, gathers) {
        movers.stirred(cells);
        for chunk in chunks {
            movers.known(chunk);
        }
    }
    // Nothing moves that could not be journaled: what is due then is done once it can be.
    if !system.saves.accepts_edits() {
        return;
    }
    movers.plan(now);
    let rules = Arc::clone(&movers.rules);
    let mut turn = Turn {
        now,
        realm,
        world,
        kept,
        works: works.as_deref(),
        areas: land.areas,
        rules: &rules,
        containers: &mut containers,
        came: BTreeMap::new(),
    };
    while *room > 0
        && let Some((pos, way)) = movers.due(now)
    {
        *room -= 1;
        let state = movers.state(pos);
        let went = state.map_or(Went::Nothing, |block| {
            system.move_at(&mut turn, blocks, (pos, block), way)
        });
        movers.went((pos, way), went, now);
    }
}

impl Turn<'_> {
    /// What stands beside the block of `pos`, on its side `side`, for one that would `put` there, or else take.
    fn beside(&mut self, pos: BlockPos, side: Face, put: bool) -> Beside {
        let cell = side.neighbor(pos);
        if !cell.is_in_world() {
            return Beside::Nothing;
        }
        let Some(held) = self.world.cell(cell) else {
            return Beside::Unknown;
        };
        let Some(screen) = self.kept.screen_of(held.first) else {
            return Beside::Nothing;
        };
        let groups = self.rules.slots(held.first, side.opposite(), put);
        let closed = self
            .areas
            .is_some_and(|areas| !areas.lets_through(pos, cell));
        if groups.is_empty() || closed {
            return Beside::Closed;
        }
        match self.read(cell) {
            None => Beside::Container { screen, groups },
            Some(Went::Waits) => Beside::Reading,
            Some(_) => Beside::Closed,
        }
    }

    /// `None` once the stacks of `cell` are read, which is asked for; else what comes of a move that needs them.
    fn read(&mut self, cell: BlockPos) -> Option<Went> {
        if self.containers.get(cell).is_some() {
            return None;
        }
        if self.containers.is_unreadable(cell) {
            return Some(Went::Nothing);
        }
        self.containers.want(cell);
        Some(Went::Waits)
    }

    /// How many of `held`, in the slot `slot` of `cell`, a block that moves up to `most` at once may take:
    /// none of those that came there in this tick.
    fn may_go(
        &self,
        (cell, slot): (BlockPos, u16),
        held: &HeldStack,
        most: u16,
    ) -> Option<NonZeroU16> {
        let came = self.came.get(&(cell, slot)).copied().unwrap_or(0);
        NonZeroU16::new(held.quantity.get().saturating_sub(came).min(most))
    }

    fn came(&mut self, op: &ItemOp) {
        if let Some((at, count)) = brought(op)
            && let ItemOwner::Block(_, cell) = at.owner
        {
            let came = self.came.entry((cell, at.slot)).or_default();
            *came = came.saturating_add(count.get());
        }
    }
}

impl ItemSystem<'_, '_> {
    /// The move of the block `block` of `pos`, that `way`.
    fn move_at(
        &mut self,
        turn: &mut Turn<'_>,
        blocks: &Blocks,
        (pos, block): (BlockPos, BlockId),
        way: Way,
    ) -> Went {
        let rules = turn.rules;
        let (Some(moving), Some(screen)) = (rules.moving(block, way), turn.kept.screen_of(block))
        else {
            return Went::Nothing;
        };
        if let Some(went) = turn.read(pos) {
            return went;
        }
        let moved = match way {
            Way::Gathers => self.gather(turn, (pos, screen), moving),
            Way::Throws => self.throw(turn, blocks, pos, moving),
        };
        moved.unwrap_or(Went::Later(turn.now.saturating_add(TRIED_AGAIN)))
    }

    /// The block of `pos`, whose container `screen` shows, takes from those beside it, the first side first,
    /// then from what lies in its box.
    fn gather(
        &mut self,
        turn: &mut Turn<'_>,
        (pos, screen): (BlockPos, u16),
        moving: &Moving,
    ) -> Result<Went, NotYet> {
        let own = [moving.slots.clone()];
        for &side in &moving.sides {
            // One that is not known yet wakes this one once it is.
            let Beside::Container { groups, .. } = turn.beside(pos, side, false) else {
                continue;
            };
            let from = (side.neighbor(pos), groups.as_slice());
            if self.pass(turn, from, (pos, screen, &own), moving)? {
                return Ok(Went::Moved);
            }
        }
        let Some(cells) = moving.cells(pos) else {
            return Ok(Went::Nothing);
        };
        let takes = Takes::of(turn.works, Some(screen));
        let inner_stacks = self.limits.inner_stacks;
        let filled = turn.containers.get(pos).map(|inventory| Filled {
            realm: turn.realm,
            cell: pos,
            inventory,
            groups: &own,
            takes: &takes,
            inner_stacks,
        });
        let Some(filled) = filled else {
            return Ok(Went::Nothing);
        };
        let (id, op) = match self.lying_for(&filled, cells, moving)? {
            Lifted::One(id, op) => (id, op),
            Lifted::Later(date) => return Ok(Went::Later(date)),
            Lifted::Nothing => return Ok(Went::Nothing),
        };
        let Some(inventory) = turn.containers.get_mut(pos) else {
            return Ok(Went::Nothing);
        };
        if !self.lift(id, &op, (turn.realm, pos, inventory)) {
            return Ok(Went::Nothing);
        }
        turn.came(&op);
        Ok(Went::Moved)
    }

    /// The block of `pos` puts what it throws into the containers beside it, the first side first, or into the
    /// world.
    fn throw(
        &mut self,
        turn: &mut Turn<'_>,
        blocks: &Blocks,
        pos: BlockPos,
        moving: &Moving,
    ) -> Result<Went, NotYet> {
        let own = [moving.slots.clone()];
        for &side in &moving.sides {
            match turn.beside(pos, side, true) {
                // What goes by the first sides is not to go by the last ones for want of knowing them.
                Beside::Unknown | Beside::Reading => return Ok(Went::Waits),
                Beside::Closed => {}
                Beside::Container { screen, groups } => {
                    let to = (side.neighbor(pos), screen, groups.as_slice());
                    if self.pass(turn, (pos, &own), to, moving)? {
                        return Ok(Went::Moved);
                    }
                }
                Beside::Nothing if !moving.on_ground => {}
                Beside::Nothing => {
                    let thrown = turn.containers.get(pos).and_then(|inventory| {
                        moving.slots.clone().find_map(|slot| {
                            let held = inventory.get(slot)?;
                            let count = turn.may_go((pos, slot), held, moving.count)?;
                            let known = self.items.as_ref()?.id_of(&held.name).is_some();
                            let whole = count >= held.quantity || !held.holds_stacks();
                            (known && whole && moving.takes(&held.name))
                                .then_some((slot, held.item, count))
                        })
                    });
                    let Some((slot, item, count)) = thrown else {
                        // Nor do the other sides have anything to be given.
                        return Ok(Went::Nothing);
                    };
                    let body = casting(pos, side, item);
                    if overlaps_solid(turn.world, blocks, body.aabb()) {
                        continue;
                    }
                    // Only now that it goes: whoever has it to change wakes the blocks around.
                    let Some(inventory) = turn.containers.get_mut(pos) else {
                        return Ok(Went::Nothing);
                    };
                    self.cast((turn.realm, pos), (slot, count), inventory, body)?;
                    return Ok(Went::Moved);
                }
            }
        }
        Ok(Went::Nothing)
    }

    /// Moves the first thing it can from the slots `groups` of the container of `one` to those of the container
    /// of `other`, which `screen` shows: whether it could.
    fn pass(
        &mut self,
        turn: &mut Turn<'_>,
        (one, groups): (BlockPos, &[Range<u16>]),
        (other, screen, into): (BlockPos, u16, &[Range<u16>]),
        moving: &Moving,
    ) -> Result<bool, NotYet> {
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Ok(false);
        };
        let (Some(from), Some(to)) = (turn.containers.get(one), turn.containers.get(other)) else {
            return Ok(false);
        };
        let takes = Takes::of(turn.works, Some(screen));
        let filled = Filled {
            realm: turn.realm,
            cell: other,
            inventory: to,
            groups: into,
            takes: &takes,
            inner_stacks: self.limits.inner_stacks,
        };
        let mut found = None;
        for slot in groups.iter().cloned().flatten() {
            let Some(held) = from.get(slot).filter(|held| moving.takes(&held.name)) else {
                continue;
            };
            let Some(count) = turn.may_go((one, slot), held, moving.count) else {
                continue;
            };
            let from = saved((turn.realm, one), slot, held);
            found = filled.takes((held, from), count, items, || ids.allocate())?;
            if found.is_some() {
                break;
            }
        }
        let Some(op) = found else {
            return Ok(false);
        };
        let Some([from, to]) = turn.containers.pair(one, other) else {
            return Ok(false);
        };
        // Never refused here: the saves accept edits, and only a reply halts them.
        if !self.saves.record_item_op(op.clone()) {
            return Ok(false);
        }
        let mut sides = Sides {
            own: (ItemOwner::Block(turn.realm, one), from),
            other: Some((ItemOwner::Block(turn.realm, other), to)),
            ground: None,
        };
        apply_across(&mut sides, &op);
        let both = [Some(sides.own.1), sides.other.map(|(_, to)| to)];
        for inventory in both.into_iter().flatten() {
            inventory.revision = inventory.revision.wrapping_add(1);
        }
        turn.came(&op);
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
