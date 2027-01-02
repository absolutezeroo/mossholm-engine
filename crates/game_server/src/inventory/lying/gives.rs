//! What comes out of the blocks that go (ADR 0092): the items `crate::loot` draws, and the stacks of a
//! container that is there no more (ADR 0088). Both lie where the block was, in the tick's batch with the
//! change of the block, or not at all when that reached no journal.
//!
//! What falls together is added up first, by item and by place: a structure of a thousand blocks is a few
//! stacks. What cannot be made at once (the chunk's stacks are being read, the tick has made enough) is owed
//! (`owed`), up to a bound, and saved: a server that stops then makes it once it runs again.
//!
//! The mods' scripts may change what a block gives once it is drawn ([`GivesJudge`]).
//!
//! What mods kept on a block (`docs/specs/mod-data.md`) goes to one item of the block itself, when the
//! block gives one; else it is gone with the block.

mod asked;

use std::cell::OnceCell;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher as _;
use std::num::NonZeroU16;

use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{ItemOp, ItemOwner, RealmId, Stack as SavedStack};
use game_protocol::LyingEnd;
use game_sim::{Blocks, LyingBody, PlayModes, PlayerMode, TICK_HZ, Tick, mining_outcome};
use game_voxel::{BlockPos, ChunkPos, ItemTypeId, mining::Mining};

use super::super::actions::apply;
use super::super::containers::Containers;
use super::super::system::ItemSystem;
use super::super::{Inventory, SelectedSlot};
use super::owed::{NEVER, OwedGives, Pile};
use super::{Changing, Floor, ItemSlot, tossing};
use crate::edit::{Breaker, EditHolds, FrameEdits, Gives};
use crate::loot::{Asked, Drawn, LootRules};
use crate::lying::LyingSource;
use crate::realm::{RealmBlocks, Realms, Turns};
use crate::world::{BlockBiomes, ChunkGenerator, ChunkSaves, DataGone};

pub(crate) use asked::{Carrying, ChangesGives, GivesJudge, Giving};

/// The most stacks made in a tick: the others wait for the next ones.
const MADE_PER_TICK: usize = 256;
/// The ticks before a container whose stacks did not all find a place is tried again.
const SPILLED_AGAIN: u32 = TICK_HZ;

/// What became of a pile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Made {
    All,
    /// Some of it is to be made at another tick.
    Waits,
    /// It lies nowhere.
    NoPlace,
}

/// What blocks leave in a realm, and where.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct GivingLand {
    frame: &'static mut FrameEdits,
    world: Option<&'static mut RealmBlocks>,
    generator: Option<&'static ChunkGenerator>,
    containers: &'static mut Containers,
    holds: &'static EditHolds,
    owed: &'static mut OwedGives,
}

/// Who breaks a block: what is in its hand, and its mode.
type Breakers<'w, 's> = Query<'w, 's, (Option<&'static SelectedSlot>, Option<&'static PlayerMode>)>;

/// What says what blocks give, the same in every realm.
#[derive(SystemParam)]
pub(crate) struct GivesBy<'w, 's> {
    tick: Res<'w, Tick>,
    blocks: Option<Res<'w, Blocks>>,
    rules: Option<Res<'w, LootRules>>,
    modes: PlayModes<'w>,
    breakers: Breakers<'w, 's>,
}

/// Once the frame is journaled: the stacks of the containers it took away come out of them, and each block gone
/// gives what the packs say, but for those broken by a player whose mode has them give nothing (ADR 0099,
/// `drops`).
pub(crate) fn give_blocks(
    mut realms: Realms<'_, '_, GivingLand>,
    by: GivesBy<'_, '_>,
    mut judge: Option<ResMut<'_, GivesJudge>>,
    mut system: ItemSystem<'_, '_>,
    chances: Local<'_, RandomState>,
    mut turns: Local<'_, Turns>,
) {
    let now = by.tick.0;
    let mut calls = 0_u32;
    // From a seed no client knows, a new one at each start.
    let mut draw = |under: u32| {
        calls = calls.wrapping_add(1);
        let drawn = chances.hash_one((now, calls)) % u64::from(under.max(1));
        u32::try_from(drawn).unwrap_or(0)
    };
    let mut room = MADE_PER_TICK;
    for realm in turns.of(&realms) {
        if let Some(land) = realms.get_mut(realm) {
            // The scripts hear of the main realm alone.
            let judge = judge.as_deref_mut().filter(|_| realm == RealmId::MAIN);
            give_in(
                (land, realm),
                &by,
                judge,
                &mut system,
                (&mut room, &mut draw),
            );
        }
    }
}

/// [`give_blocks`] in one realm, `room` being how many stacks the tick may still make.
fn give_in(
    (land, realm): (GivingLandItem<'_, '_>, RealmId),
    by: &GivesBy<'_, '_>,
    mut judge: Option<&mut GivesJudge>,
    system: &mut ItemSystem<'_, '_>,
    (room, draw): (&mut usize, &mut impl FnMut(u32) -> u32),
) {
    let GivingLandItem {
        mut frame,
        world,
        generator,
        mut containers,
        holds,
        mut owed,
    } = land;
    let GivesBy {
        tick,
        blocks,
        rules,
        modes,
        breakers,
    } = by;
    let now = tick.0;
    let gone = frame.take_gone();
    let mut kept = frame.take_data_gone();
    // A frame that never reached the journal stops the saves: nothing more joins them.
    if frame.is_unjournaled() {
        return;
    }
    let owed = &mut *owed;
    if gone.is_empty() && owed.is_empty() {
        return;
    }
    let (Some(mut world), Some(blocks)) = (world, blocks) else {
        return;
    };
    for went in &gone {
        if holds.blocks.contains(&went.block) {
            owed.spills(went.pos, now);
        }
        let table = match &went.gives {
            Gives::Nothing => continue,
            Gives::Own => None,
            Gives::Table(table) => Some(&**table),
            // What a player had no room for: the block did not give it.
            Gives::One(item) => {
                owed.add(went.pos, None, (*item, None), 1);
                continue;
            }
        };
        let Some(rules) = &rules else {
            continue;
        };
        // Whoever left in this very frame broke it as one without a mode.
        let breaker = went.by.and_then(|by| breakers.get(by.player).ok());
        let (selected, mode) = breaker.unwrap_or_default();
        if went.by.is_some() && !modes.rules(mode).drops {
            continue;
        }
        let worked = went.by.and_then(|by| {
            let slot = selected.map_or(0, |selected| selected.0);
            system.tool_of(by, slot, blocks.mining(went.block))
        });
        let tool = worked.map(|(tool, _)| tool);
        // The wrong tool gives nothing: asked of who breaks a block, never of one that falls.
        if went.by.is_some() {
            let items = system.items.as_deref();
            let kind = tool.and_then(|tool| items?.get(tool));
            let tools = kind.map_or(&[][..], |kind| kind.tools.as_slice());
            if !mining_outcome(blocks.mining(went.block), tools).harvest {
                continue;
            }
        }
        let place = OnceCell::new();
        let biomes = || {
            *place.get_or_init(|| match generator {
                Some(generator) => generator.biomes_at(went.pos),
                None => BlockBiomes::default(),
            })
        };
        let asked = Asked {
            registry: blocks,
            block: went.block,
            way: went.way,
            tool,
            more: worked.map_or(0, |(_, more)| more),
            biomes: &biomes,
        };
        let mut drawn = Drawn::new();
        rules.draw(&asked, table, draw, &mut drawn);
        let kind = blocks.block_type(went.block);
        let is_its = |kept: &DataGone| kept.pos == went.pos && Some(kept.kind) == kind;
        let mut carrying = Vec::new();
        if let Some(judge) = judge.as_deref_mut().and_then(|judge| judge.0.as_mut()) {
            let breaker = went.by.and_then(|by| system.players.get(by.player).ok());
            let giving = Giving {
                at: went.pos,
                block: went.block,
                way: went.way,
                breaker: breaker.map(|(session, inventory)| (session.player, inventory)),
                tool,
                data: kept.iter().find(|kept| is_its(kept)).map(|kept| &kept.data),
            };
            carrying = judge.change_gives(&mut world, &giving, &mut drawn);
        }
        // Taken only by an item of the block itself: a rule that turns a block and then has it
        // give says two goings, the first of which gives nothing.
        if let Some(own) = rules.own_item(blocks, went.block)
            && let Some(count) = drawn.get_mut(&own)
            && *count > 0
            && let Some(index) = kept.iter().position(is_its)
        {
            *count -= 1;
            let data = Some(kept.remove(index).data);
            owed.add(went.pos, Some(LyingSource::Block), (own, data), 1);
        }
        owed.leaves((went.pos, LyingSource::Block), drawn, carrying);
    }

    owed.look(&world, now);
    owed.settling = true;
    let OwedGives { chunks, told, .. } = owed;
    for of in chunks.values_mut().filter(|of| of.here) {
        for (cell, at) in std::mem::take(&mut of.spilling) {
            if at > now {
                of.spilling.insert(cell, at);
                continue;
            }
            // A container stands there again: its stacks are that cell's still.
            let here = world.cell(cell).map(|here| here.first);
            if here.is_none_or(|here| holds.blocks.contains(&here)) {
                of.changed = true;
                continue;
            }
            containers.want(cell);
            let again = match containers.reading(cell) {
                Some(true) => Some(now),
                Some(false) => (containers.get_mut(cell))
                    .is_some_and(|inventory| !system.spill(realm, cell, inventory))
                    .then(|| now.saturating_add(SPILLED_AGAIN)),
                // They cannot be read: they stay where they are kept, for another time.
                None => Some(NEVER),
            };
            match again {
                Some(at) => {
                    of.spilling.insert(cell, at);
                }
                None => of.changed = true,
            }
        }
        for (key, mut pile) in std::mem::take(&mut of.piles) {
            let before = pile.count;
            let what = (key.1, key.2.as_deref());
            let of_pile = (&mut pile, key.3);
            let made = system.make(realm, what, of_pile, room, &mut told.full, draw);
            let stays = match made {
                Made::All => false,
                Made::Waits => true,
                Made::NoPlace => {
                    told.lost("there is no place for them");
                    false
                }
            };
            of.changed |= !stays || pile.count != before;
            if stays {
                of.piles.insert(key, pile);
            }
        }
    }
    if let Some(items) = &system.items {
        owed.record(items, &mut system.saves.of_mut(realm));
    }
    owed.settling = false;
}

/// A panic in [`give_blocks`] is caught and this runs all the same: stacks may be recorded and the lists they
/// were made of not. Both in the tick's batch, the next run would make them again: the saves stop instead.
pub(crate) fn stop_if_cut_short(
    realms: Realms<'_, '_, &'static OwedGives>,
    mut saves: ResMut<'_, ChunkSaves>,
) {
    let owed = |&realm: &RealmId| realms.get(realm).is_some_and(|owed| owed.settling);
    if realms.numbers().iter().any(owed) {
        saves.halt("what blocks leave was cut short");
    }
}

impl ItemSystem<'_, '_> {
    /// The tool a block of these `mining` rules was broken with: the one that did the work, if the player still
    /// has one, the one in its hand first, as it is the one worn by it. A block that goes at once has none at work: it is
    /// what the slot `selected` holds. And how much more what that stack carries has blocks give.
    fn tool_of(
        &self,
        by: Breaker,
        selected: u16,
        mining: Option<&Mining>,
    ) -> Option<(ItemTypeId, u32)> {
        let (_, inventory) = self.players.get(by.player).ok()?;
        let items = self.items.as_deref()?;
        let in_hand = inventory.get(selected);
        if let Some(id) = by.tool {
            let kind = items.get(id)?;
            let carried = inventory.iter().map(|(_, held)| held);
            let held = (in_hand.into_iter().chain(carried))
                .find(|held| held.name == kind.name && !kind.is_worn_out(held.wear))?;
            return Some((id, self.betters(held).given));
        }
        let held = in_hand?;
        let kind = items.id_of(&held.name)?;
        // One worn out is a hand.
        let item = items
            .get(kind)
            .filter(|item| !item.is_worn_out(held.wear))?;
        (by.at_once || mining_outcome(mining, &item.tools).ticks == 0)
            .then(|| (kind, self.betters(held).given))
    }

    /// The stacks of `inventory`, the container that was in `cell` of `realm`, lie there from now on; whether all do.
    fn spill(&mut self, realm: RealmId, cell: BlockPos, inventory: &mut Inventory) -> bool {
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open(realm)) else {
            return false;
        };
        let saves = &mut *self.saves;
        if !saves.accepts_edits() {
            return false;
        }
        let owner = ItemOwner::Block(realm, cell);
        let with = Changing { items, saves };
        floor.take_all(
            (owner, &mut *inventory),
            (cell.chunk(), Some(LyingSource::Container)),
            with,
            |floor, held| {
                let body = LyingBody::tossed(cell, tossing(held.item));
                (body, floor.lifetime(&held.name, floor.limits.lifetime))
            },
        );
        inventory.iter().next().is_none()
    }

    /// Makes in `realm` the stacks of `pile`, which is of `item` and which `source` gave, as many as there is `room` for in
    /// the tick.
    fn make(
        &mut self,
        realm: RealmId,
        (item, data): (ItemTypeId, Option<&[u8]>),
        (pile, source): (&mut Pile, Option<LyingSource>),
        room: &mut usize,
        told_full: &mut bool,
        draw: &mut impl FnMut(u32) -> u32,
    ) -> Made {
        let (Some(items), Some(ids), Some(mut floor)) =
            (&self.items, &mut self.ids, self.ground.open(realm))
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
            let place = (chunk, at.slot);
            floor.comes(place, (body, None, lifetime), (source, None), items, saves);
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
        Some(super::place_of(self.realm, chunk, slot))
    }
}

#[cfg(test)]
mod tests;
