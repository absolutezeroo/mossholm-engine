//! What mods' scripts do with the stacks that lie (ADR 0050, ADR 0091), worked out on the copies of
//! [`Changes`] like all they ask of items: made with the rest of a transaction, or not at all. And what
//! their reads see of the ground.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;

use bevy::prelude::*;
use game_persistence::{
    ItemOp, ItemOwner, ItemSlot, MAX_INNER_STACKS, RealmId, Stack as SavedStack,
};
use game_protocol::{ItemId, LyingEnd, LyingId};
use game_sim::LyingBody;
use game_voxel::{BlockPos, ChunkPos, ItemTypeId, SubBlockPos};

use super::moved::middle_of;
use super::{Floor, LyingStacks, record_place, saved, tossing};
use crate::inventory::actions::{Sides, apply, apply_across};
use crate::inventory::movers::parted;
use crate::inventory::moves::{Receiver, pour};
use crate::inventory::system::{Changes, ContainerSlots, ItemSystem, Room, fill};
use crate::inventory::{HeldStack, Inventory, StackData};
use crate::lying::{Lies, Lying, LyingSource};

/// The stacks one command makes lie at most.
const MOST_DROPPED: u32 = 16;
/// The cells a side of the box a script looks in.
const MOST_SIDE: i32 = 16;
/// The stacks one look gives.
const MOST_SEEN: usize = 64;

const GONE: &str = "no stack lies under that id";
const NOT_READ: &str = "what lies there is being read";
const FULL: &str = "too many stacks lie there";

/// What becomes of the stacks that lie once the operations are journaled.
pub(in crate::inventory) enum LyingChange {
    /// A stack lies in a slot that none had.
    Came {
        at: (ChunkPos, u16),
        body: LyingBody,
        lifetime: Option<u64>,
    },
    /// Items of one are gone, `left` staying: to the middle of what has them, or destroyed.
    Left {
        id: LyingId,
        to: SubBlockPos,
        left: u16,
        destroyed: bool,
    },
    /// Blocks that gather pick it up, or not.
    Gathered { id: LyingId, gathered: bool },
}

/// The stacks that lie, lent to scripts' reads for the length of their calls.
#[derive(Default)]
pub(crate) struct GroundView {
    lying: Lying,
    stacks: LyingStacks,
}

/// A stack that lies, as a script sees it.
pub(crate) struct Lain<'a> {
    pub(crate) id: u32,
    pub(crate) cell: BlockPos,
    pub(crate) item: &'a str,
    pub(crate) count: u16,
    pub(crate) wear: u16,
    /// Whether blocks that gather pick it up.
    pub(crate) gathered: bool,
}

impl GroundView {
    fn held(&self, id: LyingId) -> Option<(&Lies, &HeldStack)> {
        let lies = self.lying.get(id)?;
        let (chunk, slot) = lies.at;
        Some((lies, self.stacks.0.get(&chunk)?.get(slot)?))
    }

    pub(crate) fn stack(&self, id: u32) -> Option<Lain<'_>> {
        let (lies, held) = self.held(LyingId(id))?;
        Some(Lain {
            id,
            cell: lies.body.cell(),
            item: &held.name,
            count: held.quantity.get(),
            wear: held.wear,
            gathered: lies.gathered.is_so(),
        })
    }

    /// Those in the cells from one corner to the other, by id, after `after`; none for a box too wide or
    /// past the world's edge.
    pub(crate) fn stacks(
        &self,
        one: BlockPos,
        other: BlockPos,
        after: Option<u32>,
    ) -> Vec<Lain<'_>> {
        let low = BlockPos::new(one.x.min(other.x), one.y.min(other.y), one.z.min(other.z));
        let high = BlockPos::new(one.x.max(other.x), one.y.max(other.y), one.z.max(other.z));
        let narrow = |low: i32, high: i32| high.saturating_sub(low) < MOST_SIDE;
        let fits = narrow(low.x, high.x) && narrow(low.y, high.y) && narrow(low.z, high.z);
        if !fits || !low.is_in_world() || !high.is_in_world() {
            return Vec::new();
        }
        let mut found = self.lying.within(low, high);
        found.sort_unstable();
        (found.into_iter())
            .filter(|id| after.is_none_or(|after| id.0 > after))
            .filter_map(|id| self.stack(id.0))
            .take(MOST_SEEN)
            .collect()
    }

    pub(crate) fn data(&self, pack: &str, id: u32) -> Option<Vec<u8>> {
        let (_, held) = self.held(LyingId(id))?;
        held.data.as_ref()?.compartment(pack).map(<[u8]>::to_vec)
    }
}

/// The copy of what lies in `chunk` among the `copies` that changes work on: of them alone, so that the
/// operations are noted while it is held.
fn here<'c>(
    floor: &Floor<'_>,
    copies: &'c mut BTreeMap<ChunkPos, Inventory>,
    chunk: ChunkPos,
) -> &'c mut Inventory {
    (copies.entry(chunk)).or_insert_with(|| floor.stacks.get(&chunk).cloned().unwrap_or_default())
}

/// The slots of `chunk` where a stack lies now.
fn taken(floor: &Floor<'_>, chunk: ChunkPos) -> BTreeSet<u16> {
    floor.lying.in_chunk(chunk).map(|(slot, _)| slot).collect()
}

/// Where the stack `id` lies, if it does still once `changes` are made.
fn found(
    floor: &Floor<'_>,
    changes: &mut Changes,
    id: u32,
) -> Result<(Lies, HeldStack), &'static str> {
    let lies = *floor.lying.get(LyingId(id)).ok_or(GONE)?;
    let (chunk, slot) = lies.at;
    let held = here(floor, &mut changes.ground, chunk)
        .get(slot)
        .ok_or(GONE)?
        .clone();
    Ok((lies, held))
}

/// Takes note that the stack `id`, which was in the slot of `lies`, is as `changes` leave it.
fn left(changes: &mut Changes, id: u32, lies: &Lies, to: SubBlockPos, destroyed: bool) {
    let (chunk, slot) = lies.at;
    let left = changes.ground.get(&chunk).and_then(|here| here.get(slot));
    let left = left.map_or(0, |held| held.quantity.get());
    changes.lying.push(LyingChange::Left {
        id: LyingId(id),
        to,
        left,
        destroyed,
    });
}

impl ItemSystem<'_, '_> {
    /// The stacks that lie in `realm`, for scripts to read: given back by [`Self::give_back_ground`].
    pub(crate) fn lend_ground(&mut self, realm: RealmId) -> GroundView {
        let (lying, stacks) = self.ground.lend(realm);
        GroundView { lying, stacks }
    }

    /// The realm the stack `id` lies in, if it does: no other has its number.
    pub(crate) fn realm_of_lying(&self, id: u32) -> Option<RealmId> {
        self.ground.realm_of(LyingId(id))
    }

    pub(crate) fn give_back_ground(&mut self, realm: RealmId, view: GroundView) {
        self.ground.give_back(realm, view.lying, view.stacks);
    }

    /// The stacks that came to rest in `realm` since the last call: each with the cell its middle is in, its item and
    /// how many; none for one gone since.
    pub(crate) fn take_rested(&mut self, realm: RealmId) -> Vec<(u32, BlockPos, String, u16)> {
        let Some(mut floor) = self.ground.open(realm) else {
            return Vec::new();
        };
        let ids = (floor.rested.as_mut()).map_or_else(Vec::new, |rested| rested.take());
        let found = ids.into_iter().filter_map(|id| {
            let (lies, held) = floor.held(id)?;
            let cell = lies.body.cell();
            Some((id.0, cell, held.name.clone(), held.quantity.get()))
        });
        found.collect()
    }

    /// Makes `count` new items of type `kind` carrying `data` lie in `cell`, all of them or none.
    pub(crate) fn drop_down(
        &mut self,
        changes: &mut Changes,
        cell: BlockPos,
        (kind, count): (ItemTypeId, u32),
        data: Option<&StackData>,
    ) -> Result<(), &'static str> {
        let (Some(items), Some(ids), Some(floor)) =
            (&self.items, &mut self.ids, self.ground.open(changes.realm))
        else {
            return Err("nothing lies here");
        };
        let kind = items.get(kind).ok_or("no such item")?;
        if count == 0 || count > u32::from(kind.max_stack).saturating_mul(MOST_DROPPED) {
            return Err("too many at once, or none");
        }
        let chunk = cell.chunk();
        if !floor.lying.ready(chunk) {
            return Err(NOT_READ);
        }
        let occupied = taken(&floor, chunk);
        let per_chunk = u16::try_from(floor.limits.per_chunk).unwrap_or(u16::MAX);
        let copy = here(&floor, &mut changes.ground, chunk);
        let before: BTreeSet<u16> = copy.iter().map(|(slot, _)| slot).collect();
        let free = |slot: u16| !occupied.contains(&slot);
        let room = Room {
            owner: ItemOwner::Lying(changes.realm, chunk),
            merge_below: 0,
            free_below: per_chunk,
            takes: &free,
        };
        let mut new_id = || ids.allocate();
        let new = (kind, data);
        if fill(&mut changes.ops, &mut new_id, copy, room, new, count) != Ok(count) {
            return Err(FULL);
        }
        let came: Vec<(u16, ItemId)> = (copy.iter())
            .filter(|(slot, _)| !before.contains(slot))
            .map(|(slot, held)| (slot, held.item))
            .collect();
        let lifetime = floor.lifetime(&kind.name, floor.limits.lifetime);
        for (slot, item) in came {
            changes.lying.push(LyingChange::Came {
                at: (chunk, slot),
                body: LyingBody::tossed(cell, tossing(item)),
                lifetime,
            });
        }
        Ok(())
    }

    /// Destroys `count` items of the stack `id`.
    pub(crate) fn destroy_lying(
        &mut self,
        changes: &mut Changes,
        id: u32,
        count: u32,
    ) -> Result<(), &'static str> {
        let lies = self.destroyed(changes, id, count)?;
        left(changes, id, &lies, lies.body.at, true);
        Ok(())
    }

    /// Blocks that gather pick the stack `id` up from now on, or leave it there, whatever its item says; kept with the world
    /// for as long as it lies.
    pub(crate) fn say_gathered(
        &mut self,
        changes: &mut Changes,
        id: u32,
        gathered: bool,
    ) -> Result<(), &'static str> {
        let floor = self.ground.open(changes.realm).ok_or(GONE)?;
        found(&floor, changes, id)?;
        let id = LyingId(id);
        changes.lying.push(LyingChange::Gathered { id, gathered });
        Ok(())
    }

    /// One of the stack `id` of `realm` is eaten by who is at `to`: gone, once it is journaled.
    pub(crate) fn eat_lying(
        &mut self,
        realm: RealmId,
        id: LyingId,
        to: SubBlockPos,
    ) -> Result<(), &'static str> {
        let mut changes = Changes::of(realm);
        let lies = self.destroyed(&mut changes, id.0, 1)?;
        left(&mut changes, id.0, &lies, to, false);
        self.commit(&mut changes)
    }

    /// `count` of the stack `id` are to be no more in `changes`: what lies there until then.
    fn destroyed(
        &mut self,
        changes: &mut Changes,
        id: u32,
        count: u32,
    ) -> Result<Lies, &'static str> {
        let floor = self.ground.open(changes.realm).ok_or(GONE)?;
        let (lies, held) = found(&floor, changes, id)?;
        if held.holds_stacks() {
            return Err("it holds stacks");
        }
        let count = (u16::try_from(count).ok())
            .and_then(NonZeroU16::new)
            .filter(|count| *count <= held.quantity)
            .ok_or("fewer lie there")?;
        let op = ItemOp::Destroy {
            from: saved(changes.realm, &lies, &held),
            count,
        };
        apply(here(&floor, &mut changes.ground, lies.at.0), &op);
        changes.ops.push(op);
        Ok(lies)
    }

    /// Puts `count` items of the stack `id` into the container `into`, all of them or none.
    pub(crate) fn store_lying(
        &mut self,
        changes: &mut Changes,
        id: u32,
        into: ContainerSlots<'_>,
        count: u32,
    ) -> Result<(), &'static str> {
        let (Some(items), Some(ids), Some(floor)) =
            (&self.items, &mut self.ids, self.ground.open(changes.realm))
        else {
            return Err(GONE);
        };
        let (lies, held) = found(&floor, changes, id)?;
        let kind = items.id_of(&held.name).and_then(|kind| items.get(kind));
        let kind = kind.ok_or("no such item")?;
        let count = moved_whole(&held, count)?;
        let inside = (into.inventory.inside_total()).saturating_add(held.inside_len());
        if held.holds_stacks() && inside > self.limits.inner_stacks {
            return Err("no room for them");
        }
        let takes = |slot| into.takes.takes(slot, &kind.name, items);
        let receiver = Receiver {
            owner: ItemOwner::Block(changes.realm, into.cell),
            inventory: into.inventory,
            slots: into.slots,
            takes: &takes,
        };
        let (chunk, slot) = lies.at;
        let source = (
            ItemOwner::Lying(changes.realm, chunk),
            here(&floor, &mut changes.ground, chunk),
            slot,
        );
        let mut ops = Vec::new();
        let mut new_id = || ids.allocate();
        pour(
            &mut ops,
            source,
            receiver,
            (count, kind.max_stack),
            &mut new_id,
        )?;
        changes.ops.append(&mut ops);
        left(changes, id, &lies, middle_of(into.cell), false);
        Ok(())
    }

    /// Puts `count` items of the stack `id` into the inventory of `player`, all of them or none; `to`:
    /// where it is, for those who see the stack go.
    pub(crate) fn give_lying(
        &mut self,
        changes: &mut Changes,
        id: u32,
        (player, to): (Entity, SubBlockPos),
        count: u32,
    ) -> Result<(), &'static str> {
        let (owner, mut inventory) = {
            let (owner, copy) = self.copy(changes, player)?;
            (owner, std::mem::take(copy))
        };
        let given = self.give_from_ground(changes, id, (owner, &mut inventory), count);
        changes.players.insert(player, inventory);
        let lies = given?;
        left(changes, id, &lies, to, false);
        Ok(())
    }

    fn give_from_ground(
        &mut self,
        changes: &mut Changes,
        id: u32,
        (owner, inventory): (game_protocol::PlayerId, &mut Inventory),
        count: u32,
    ) -> Result<Lies, &'static str> {
        let (Some(items), Some(ids), Some(floor)) =
            (&self.items, &mut self.ids, self.ground.open(changes.realm))
        else {
            return Err(GONE);
        };
        let (lies, held) = found(&floor, changes, id)?;
        let kind = items.id_of(&held.name).and_then(|kind| items.get(kind));
        let kind = kind.ok_or("no such item")?;
        let count = moved_whole(&held, count)?;
        let inside = (inventory.inside_total()).saturating_add(held.inside_len());
        if held.holds_stacks() && inside > self.limits.inner_stacks {
            return Err("no room for them");
        }
        let all = |_: u16| true;
        let receiver = Receiver {
            owner: ItemOwner::Player(owner),
            inventory,
            slots: self.limits.slots,
            takes: &all,
        };
        let (chunk, slot) = lies.at;
        let source = (
            ItemOwner::Lying(changes.realm, chunk),
            here(&floor, &mut changes.ground, chunk),
            slot,
        );
        let mut ops = Vec::new();
        let mut new_id = || ids.allocate();
        pour(
            &mut ops,
            source,
            receiver,
            (count, kind.max_stack),
            &mut new_id,
        )?;
        changes.ops.append(&mut ops);
        Ok(lies)
    }

    /// Puts `count` items of the slot `slot` of the container `from` on the ground in `cell`.
    pub(crate) fn eject_container(
        &mut self,
        changes: &mut Changes,
        from: ContainerSlots<'_>,
        (slot, count): (u16, u32),
        cell: BlockPos,
    ) -> Result<(), &'static str> {
        if slot >= from.slots {
            return Err("no such slot");
        }
        let owner = ItemOwner::Block(changes.realm, from.cell);
        self.eject(changes, (owner, from.inventory, slot), count, cell)
    }

    /// The same from the inventory of `player`.
    pub(crate) fn eject_player(
        &mut self,
        changes: &mut Changes,
        player: Entity,
        (slot, count): (u16, u32),
        cell: BlockPos,
    ) -> Result<(), &'static str> {
        let (owner, mut inventory) = {
            let (owner, copy) = self.copy(changes, player)?;
            (owner, std::mem::take(copy))
        };
        let owner = ItemOwner::Player(owner);
        let done = self.eject(changes, (owner, &mut inventory, slot), count, cell);
        changes.players.insert(player, inventory);
        done
    }

    fn eject(
        &mut self,
        changes: &mut Changes,
        (owner, inventory, slot): (ItemOwner, &mut Inventory, u16),
        count: u32,
        cell: BlockPos,
    ) -> Result<(), &'static str> {
        let (Some(ids), Some(floor)) = (&mut self.ids, self.ground.open(changes.realm)) else {
            return Err("nothing lies here");
        };
        let held = inventory.get(slot).ok_or("no stack there")?.clone();
        let count = NonZeroU16::new(moved_whole(&held, count)?).ok_or("none of them")?;
        let chunk = cell.chunk();
        if !floor.lying.ready(chunk) {
            return Err(NOT_READ);
        }
        let occupied = taken(&floor, chunk);
        let per_chunk = u16::try_from(floor.limits.per_chunk).unwrap_or(u16::MAX);
        let copy = here(&floor, &mut changes.ground, chunk);
        if held.holds_stacks()
            && copy.inside_total().saturating_add(held.inside_len()) > MAX_INNER_STACKS
        {
            return Err(FULL);
        }
        let free =
            (0..per_chunk).find(|slot| !occupied.contains(slot) && copy.get(*slot).is_none());
        let to = ItemSlot {
            owner: ItemOwner::Lying(changes.realm, chunk),
            slot: free.ok_or(FULL)?,
        };
        let from = SavedStack {
            item: held.item,
            at: ItemSlot { owner, slot },
            quantity: held.quantity,
        };
        let op = parted(from, count, to, || ids.allocate())
            .map_err(|_| "no id is left for a new stack")?;
        let mut sides = Sides {
            own: (owner, inventory),
            other: None,
            ground: Some((to.owner, &mut *copy)),
        };
        apply_across(&mut sides, &op);
        changes.ops.push(op);
        if let Some(lain) = copy.get(to.slot) {
            let lifetime = floor.lifetime(&held.name, floor.limits.lifetime);
            let body = LyingBody::tossed(cell, tossing(lain.item));
            changes.lying.push(LyingChange::Came {
                at: (chunk, to.slot),
                body,
                lifetime,
            });
        }
        Ok(())
    }
}

/// How many of `held` go when `count` are asked: no fewer, and one that holds stacks goes whole.
fn moved_whole(held: &HeldStack, count: u32) -> Result<u16, &'static str> {
    let count = u16::try_from(count).ok().filter(|&count| count > 0);
    let count = (count.filter(|&count| count <= held.quantity.get())).ok_or("fewer are there")?;
    if held.holds_stacks() && count < held.quantity.get() {
        return Err("it holds stacks: it goes whole");
    }
    Ok(count)
}

impl Floor<'_> {
    /// Makes of the stacks that lie what `changes` hold, its operations being journaled.
    pub(in crate::inventory) fn apply_changes(
        &mut self,
        changes: &mut Changes,
        items: &game_content::items::ItemRegistry,
        saves: &mut crate::world::ChunkSaves,
    ) {
        for (chunk, copy) in std::mem::take(&mut changes.ground) {
            self.stacks.remove(&chunk);
            self.keep(chunk, copy);
        }
        for change in std::mem::take(&mut changes.lying) {
            match change {
                LyingChange::Came { at, body, lifetime } => {
                    let source = Some(LyingSource::Script);
                    self.comes(at, (body, None, lifetime), (source, None), items, saves);
                }
                LyingChange::Left {
                    id,
                    to,
                    left,
                    destroyed,
                } => {
                    if destroyed && left == 0 {
                        self.lying.remove(id, LyingEnd::Destroyed);
                    } else {
                        self.lying.take(id, to, left);
                    }
                }
                LyingChange::Gathered { id, gathered } => {
                    if let Some(lies) = self.lying.say_gathered(id, gathered) {
                        record_place((saves, self.realm), lies, self.now);
                    }
                }
            }
        }
    }
}
