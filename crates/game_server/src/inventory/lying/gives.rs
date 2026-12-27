//! What comes out of the blocks that go (ADR 0092): the items `crate::loot` draws, and the stacks of a
//! container that is there no more (ADR 0088). Both lie where the block was, in the tick's batch with the
//! change of the block, or not at all when that reached no journal.
//!
//! What falls together is added up first, by item and by place: a structure of a thousand blocks is a few
//! stacks. What cannot be made at once (the chunk's stacks are being read, the tick has made enough) is owed,
//! for a while and up to a bound: a server that stops then has not made it.
//!
//! What mods kept on a block (`docs/specs/mod-data.md`) goes to one item of the block itself, when the
//! block gives one; else it is gone with the block.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher as _;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::ItemType;
use game_persistence::{ItemOp, ItemOwner, Stack as SavedStack};
use game_protocol::LyingEnd;
use game_sim::{Blocks, LyingBody, TICK_HZ, Tick, VoxelWorld, mining_outcome};
use game_voxel::{BlockPos, ChunkPos, ItemTypeId, mining::Mining};

use super::super::actions::apply;
use super::super::containers::Containers;
use super::super::system::ItemSystem;
use super::super::{Inventory, SelectedSlot};
use super::{Changing, Floor, ItemSlot, tossing};
use crate::edit::{Breaker, EditHolds, FrameEdits, Gives, PaidBuilding};
use crate::loot::{Asked, Drawn, LootRules};
use crate::world::{BlockBiomes, ChunkGenerator, ChunkSaves};

/// What goes within a cube of so many cells is one pile.
const PILE_CELLS: i32 = 4;
/// The most stacks made in a tick: the others wait for the next ones.
const MADE_PER_TICK: usize = 256;
/// The most piles owed at once, and the ticks one waits for its chunk's stacks to be read.
const MAX_OWED: usize = 4096;
const OWED_FOR: u32 = 30 * TICK_HZ;
/// The ticks before a container whose stacks did not all find a place is tried again.
const SPILLED_AGAIN: u32 = TICK_HZ;

/// So many of an item, to lie in a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pile {
    /// Where the first of the blocks it comes from was.
    cell: BlockPos,
    count: u32,
    /// The tick it is given up at.
    until: u32,
}

/// The cube of the blocks, the item, and its data.
type PileKey = ([i32; 3], ItemTypeId, Option<Arc<[u8]>>);

/// What is to be made still.
#[derive(Default, Debug)]
pub(crate) struct Owed {
    /// By the cube their blocks were in, and what their items carry.
    piles: BTreeMap<PileKey, Pile>,
    /// The cells whose container went before its stacks came out of it, and the tick each is tried again at.
    spilling: BTreeMap<BlockPos, u32>,
    /// Whether the operator was told of a full chunk, and of items that were lost.
    told_full: bool,
    told_lost: bool,
}

impl Owed {
    fn add(
        &mut self,
        cell: BlockPos,
        (item, data): (ItemTypeId, Option<Arc<[u8]>>),
        count: u32,
        until: u32,
    ) {
        let cube = [cell.x, cell.y, cell.z].map(|axis| axis.div_euclid(PILE_CELLS));
        let full = self.piles.len() >= MAX_OWED;
        let key = (cube, item, data);
        match self.piles.get_mut(&key) {
            Some(pile) => pile.count = pile.count.saturating_add(count),
            None if full => self.lost("too many are to be made at once"),
            None => {
                let pile = Pile { cell, count, until };
                self.piles.insert(key, pile);
            }
        }
    }

    /// Says once in a run that what blocks give was not made.
    fn lost(&mut self, why: &str) {
        if !std::mem::replace(&mut self.told_lost, true) {
            warn!(why, "items that blocks gave are lost");
        }
    }
}

/// What became of a pile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Made {
    All,
    /// Some of it is to be made at another tick.
    Waits,
    /// It lies nowhere.
    NoPlace,
}

/// Once the frame is journaled: the stacks of the containers it took away come out of them, whoever pays for
/// blocks or not; and, where they are paid for, each block gone gives what the packs say.
pub(crate) fn give_blocks(
    mut frame: ResMut<'_, FrameEdits>,
    (tick, world, blocks): (
        Res<'_, Tick>,
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
    ),
    (rules, generator, paid): (
        Option<Res<'_, LootRules>>,
        Option<Res<'_, ChunkGenerator>>,
        Option<Res<'_, PaidBuilding>>,
    ),
    (mut containers, holds): (ResMut<'_, Containers>, Res<'_, EditHolds>),
    selected: Query<'_, '_, &SelectedSlot>,
    mut system: ItemSystem<'_, '_>,
    mut owed: Local<'_, Owed>,
    chances: Local<'_, RandomState>,
) {
    let gone = frame.take_gone();
    let mut kept = frame.take_data_gone();
    // A frame that never reached the journal stops the saves: nothing more joins them.
    if frame.is_unjournaled() {
        return;
    }
    let owed = &mut *owed;
    if gone.is_empty() && owed.piles.is_empty() && owed.spilling.is_empty() {
        return;
    }
    let (Some(world), Some(blocks)) = (world, blocks) else {
        return;
    };
    let now = tick.0;
    let mut calls = 0_u32;
    // From a seed no client knows, a new one at each start.
    let mut draw = |under: u32| {
        calls = calls.wrapping_add(1);
        let drawn = chances.hash_one((now, calls)) % u64::from(under.max(1));
        u32::try_from(drawn).unwrap_or(0)
    };

    let rules = rules.filter(|_| paid.is_some());
    for went in &gone {
        if holds.blocks.contains(&went.block) {
            owed.spilling.insert(went.pos, now);
        }
        let table = match &went.gives {
            Gives::Nothing => continue,
            Gives::Own => None,
            Gives::Table(table) => Some(&**table),
        };
        let Some(rules) = &rules else {
            continue;
        };
        let tool = went.by.and_then(|by| {
            let slot = selected.get(by.player).map_or(0, |selected| selected.0);
            system.tool_of(by, slot, blocks.mining(went.block))
        });
        // The wrong tool gives nothing: asked of who breaks a block, never of one that falls.
        if went.by.is_some() {
            let items = system.items.as_deref();
            let kind = tool.and_then(|tool| items?.get(tool)?.tool.as_ref());
            if !mining_outcome(blocks.mining(went.block), kind).harvest {
                continue;
            }
        }
        let place = OnceCell::new();
        let biomes = || {
            *place.get_or_init(|| match &generator {
                Some(generator) => generator.biomes_at(went.pos),
                None => BlockBiomes::default(),
            })
        };
        let asked = Asked {
            registry: &blocks,
            block: went.block,
            way: went.way,
            tool,
            biomes: &biomes,
        };
        let mut drawn = Drawn::new();
        rules.draw(&asked, table, &mut draw, &mut drawn);
        let until = now.saturating_add(OWED_FOR);
        // Taken only by an item of the block itself: a rule that turns a block and then has it
        // give says two goings, the first of which gives nothing.
        let kind = blocks.block_type(went.block);
        if let Some(own) = rules.own_item(&blocks, went.block)
            && let Some(count) = drawn.get_mut(&own)
            && *count > 0
            && let Some(index) =
                (kept.iter()).position(|kept| kept.pos == went.pos && Some(kept.kind) == kind)
        {
            *count -= 1;
            owed.add(went.pos, (own, Some(kept.remove(index).data)), 1, until);
        }
        for (item, count) in drawn.into_iter().filter(|&(_, count)| count > 0) {
            owed.add(went.pos, (item, None), count, until);
        }
    }

    for (cell, at) in std::mem::take(&mut owed.spilling) {
        if at > now {
            owed.spilling.insert(cell, at);
            continue;
        }
        // Its chunk left memory, or a container stands there again: its stacks are that cell's still.
        let here = world.cell(cell).map(|here| here.first);
        if here.is_none_or(|here| holds.blocks.contains(&here)) {
            continue;
        }
        containers.want(cell);
        let again = match containers.reading(cell) {
            Some(true) => Some(now),
            Some(false) => (containers.get_mut(cell))
                .is_some_and(|inventory| !system.spill(cell, inventory))
                .then(|| now.saturating_add(SPILLED_AGAIN)),
            // They cannot be read: they stay where they are kept.
            None => None,
        };
        if let Some(at) = again {
            owed.spilling.insert(cell, at);
        }
    }

    let mut room = MADE_PER_TICK;
    for ((cube, item, data), mut pile) in std::mem::take(&mut owed.piles) {
        let made = if world.chunk(pile.cell.chunk()).is_none() {
            Made::NoPlace
        } else {
            let what = (item, data.as_deref());
            system.make(what, &mut pile, &mut room, &mut owed.told_full, &mut draw)
        };
        match made {
            Made::All => {}
            Made::Waits if now < pile.until => {
                owed.piles.insert((cube, item, data), pile);
            }
            Made::Waits => owed.lost("they could not be made in time"),
            Made::NoPlace => owed.lost("there is no place for them"),
        }
    }
}

impl ItemSystem<'_, '_> {
    /// The tool a block of these `mining` rules was broken with: the one that did the work, if the player still
    /// has one. A block that goes at once has none at work: it is what the slot `selected` holds.
    fn tool_of(&self, by: Breaker, selected: u16, mining: Option<&Mining>) -> Option<ItemTypeId> {
        let (_, inventory) = self.players.get(by.player).ok()?;
        let items = self.items.as_deref()?;
        let holds = |kind: ItemTypeId| {
            let serves = |kind: &ItemType| {
                (inventory.iter())
                    .any(|(_, held)| held.name == kind.name && !kind.is_worn_out(held.wear))
            };
            items.get(kind).is_some_and(serves)
        };
        if let Some(kind) = by.tool {
            return Some(kind).filter(|&kind| holds(kind));
        }
        let held = inventory.get(selected)?;
        let kind = items.id_of(&held.name)?;
        // One worn out is a hand.
        let item = items
            .get(kind)
            .filter(|item| !item.is_worn_out(held.wear))?;
        let tool = item.tool.as_ref();
        (mining_outcome(mining, tool).ticks == 0).then_some(kind)
    }

    /// The stacks of `inventory`, the container that was in `cell`, lie there from now on; whether all do.
    fn spill(&mut self, cell: BlockPos, inventory: &mut Inventory) -> bool {
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open()) else {
            return false;
        };
        let saves = &mut *self.saves;
        if !saves.accepts_edits() {
            return false;
        }
        let owner = ItemOwner::Block(cell);
        let with = Changing { items, saves };
        floor.take_all(
            (owner, &mut *inventory),
            cell.chunk(),
            with,
            |floor, held| {
                let body = LyingBody::tossed(cell, tossing(held.item));
                (body, floor.lifetime(&held.name, floor.limits.lifetime))
            },
        );
        inventory.iter().next().is_none()
    }

    /// Makes the stacks of `pile`, which is of `item`, as many as there is `room` for in the tick.
    fn make(
        &mut self,
        (item, data): (ItemTypeId, Option<&[u8]>),
        pile: &mut Pile,
        room: &mut usize,
        told_full: &mut bool,
        draw: &mut impl FnMut(u32) -> u32,
    ) -> Made {
        let (Some(items), Some(ids), Some(mut floor)) =
            (&self.items, &mut self.ids, self.ground.open())
        else {
            return Made::NoPlace;
        };
        let saves = &mut *self.saves;
        let chunk = pile.cell.chunk();
        let Some(kind) = items.get(item) else {
            return Made::NoPlace;
        };
        if !saves.accepts_edits() || !floor.lying.ready(chunk) {
            return Made::Waits;
        }
        let lifetime = floor.lifetime(&kind.name, floor.limits.lifetime);
        loop {
            let count = pile.count.min(kind.max_stack.into());
            let Some(quantity) = u16::try_from(count).ok().and_then(NonZeroU16::new) else {
                return Made::All;
            };
            if *room == 0 {
                return Made::Waits;
            }
            // The next block of ids is on its way.
            let Some(id) = ids.allocate() else {
                return Made::Waits;
            };
            let slot = floor.slot(chunk, items, saves).or_else(|| {
                if !std::mem::replace(told_full, true) {
                    warn!(
                        ?chunk,
                        "a chunk is full of stacks that lie there: what blocks give takes the place \
                         of those that would go first"
                    );
                }
                floor.make_room(chunk, saves)
            });
            let Some(at) = slot else {
                return Made::NoPlace;
            };
            let stack = SavedStack {
                item: id,
                at,
                quantity,
            };
            let op = ItemOp::Create {
                stack,
                name: kind.name.clone(),
            };
            if !saves.record_item_op(op.clone()) {
                return Made::Waits;
            }
            apply(floor.inventory(chunk), &op);
            if let Some(data) = data {
                let carry = ItemOp::SetData {
                    from: stack,
                    data: Some(data.into()),
                };
                // Only halted saves refuse, and nothing more is saved then.
                if saves.record_item_op(carry.clone()) {
                    apply(floor.inventory(chunk), &carry);
                }
            }
            let body = LyingBody::tossed(pile.cell, draw(u32::MAX));
            floor.comes((chunk, at.slot), (body, lifetime, None), items, saves);
            pile.count -= count;
            *room -= 1;
        }
    }
}

impl Floor<'_> {
    /// The place of the stack of `chunk` that would go first, which goes now; `None` when none ever would.
    /// Never one of those past the settings' limit, which the dead and the containers left: its place could not
    /// be taken.
    fn make_room(&mut self, chunk: ChunkPos, saves: &mut ChunkSaves) -> Option<ItemSlot> {
        let ends = self.lying.in_chunk(chunk);
        let most = self.limits.per_chunk;
        let ends = ends.filter(|&(slot, _)| usize::from(slot) < most);
        let ends = ends.filter_map(|(_, id)| Some((self.lying.get(id)?.until?, id)));
        let (_, first) = ends.min()?;
        self.destroy(first, LyingEnd::Late, saves);
        let slot = self.lying.free_slot(chunk, most)?;
        Some(super::place_of(chunk, slot))
    }
}

#[cfg(test)]
mod tests;
