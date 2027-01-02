//! The stacks that lie in the world, as the item system changes them (ADR 0091): thrown, picked up, joined
//! with one like them, given to the next chunk or gone, each an operation of the tick's batch before anything
//! moves (INV-23); and what blocks pick up and throw by themselves (`moved`). `crate::lying` says where they are; what they are is here, by chunk.
//!
//! One pass a tick ([`lie`]): it reads the stacks of the chunks that came, moves those that move, ends those
//! whose time is over, then gives each player what they walk over. What rests, far from everybody, costs it
//! nothing (INV-30).

mod asked;
mod death;
mod gives;
mod moved;
mod owed;
mod scripted;
mod shot;

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU8, NonZeroU16};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::items::{ItemRegistry, JOINS_WITHIN, TAKEN_WITHIN};
use game_persistence::{
    ChunkKey, DbError, ItemOp, ItemOwner, ItemSlot, MAX_INNER_STACKS, MAX_LYING_STACKS,
    PendingLyingLoad, RealmId, Stack as SavedStack, StoredLying,
};
use game_protocol::{FIRST_GRID_SLOT, ItemId, LyingEnd, LyingId, PlayerId};
use game_sim::{
    Blocks, Blow, Bodies, BodyMotion, BodyState, LyingBody, MoveState, PlayModes, PlayerMode,
    SimPos, TICK_HZ, VoxelWorld, struck,
};
use game_voxel::{
    Aabb, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos,
};

use super::actions::{Sides, apply, apply_across};
use super::asked::{Answer, PlayerParts, StackJudge};
use super::improved::is_improved;
use super::inside::{apply_gathered, gather};
use super::system::ItemSystem;
use super::{HeldStack, Inventory, SelectedSlot, StackData};
use crate::edit::FrameEdits;
use crate::gauges::Dead;
use crate::lying::{
    Gathered, Lies, Lying, LyingLimits, LyingRules, LyingSource, Stuck, Taking, step,
};
use crate::realm::{InRealm, RealmBlocks, Realms, Turns};
use crate::session::{Placing, SessionPlayer};
use crate::streaming::ChunkHolders;
use crate::world::{ChunkSaves, WorldClock, WorldLoads};

use asked::{Asking, Refusals};
pub(crate) use death::{DropsOnDeath, Footing, drops_somewhere, leave_stacks, remember_footing};
pub(crate) use gives::{
    Carrying, ChangesGives, GivesJudge, Giving, give_blocks, stop_if_cut_short,
};
pub(super) use moved::{Lifted, casting};
pub use owed::OwedGives;
pub(super) use scripted::LyingChange;
pub(crate) use scripted::{GroundView, Lain};
pub(crate) use shot::{Aloft, Ammunition};

/// How many whose time is over go in one tick.
const ENDED_PER_TICK: usize = 64;
/// The ticks before a read that failed is asked again.
const READ_AGAIN: u64 = TICK_HZ as u64;
/// The ticks before the way to a stack that something hid from a player is looked at again.
const LOOKED_AGAIN: u64 = TICK_HZ as u64 / 3;
/// How far that way is looked at, in units: past any body and what any item says.
const WAY: i32 = 16 * SUB_BLOCK_UNITS;

/// What the stacks of [`Lying`] are, by chunk and slot: only the item system changes it.
#[derive(Component, Default, Debug)]
pub(crate) struct LyingStacks(BTreeMap<ChunkPos, Inventory>);

#[cfg(test)]
impl LyingStacks {
    pub(super) fn is_empty(&self) -> bool {
        self.0.values().all(|there| there.all().next().is_none())
    }
}

/// The stacks that came to rest and that no script was told of yet.
#[derive(Component, Default, Debug)]
pub(crate) struct RestedStacks {
    ids: Vec<LyingId>,
    /// Whether the operator was told that some were not.
    told: bool,
}

/// The stacks noted between two runs of the scripts at most, on whatever they lie: past them, those that
/// come to rest are not heard.
const MOST_RESTED: usize = 1024;

impl RestedStacks {
    fn push(&mut self, id: LyingId) {
        if self.ids.contains(&id) {
            return;
        }
        if self.ids.len() < MOST_RESTED {
            self.ids.push(id);
        } else if !std::mem::replace(&mut self.told, true) {
            warn!("more stacks come to rest at once than scripts hear of");
        }
    }

    fn take(&mut self) -> Vec<LyingId> {
        std::mem::take(&mut self.ids)
    }
}

/// What of a realm the stacks that lie in it are.
type Ground = (
    Option<&'static mut Lying>,
    Option<&'static mut LyingStacks>,
    Option<&'static mut RestedStacks>,
);

/// What the item system needs of the stacks that lie somewhere; none of it where no stack can (tests).
#[derive(SystemParam)]
pub(super) struct Grounds<'w, 's> {
    realms: Realms<'w, 's, Ground>,
    limits: Option<Res<'w, LyingLimits>>,
    rules: Option<Res<'w, LyingRules>>,
    clock: Option<Res<'w, WorldClock>>,
}

impl Grounds<'_, '_> {
    /// The ground of `realm`.
    pub(super) fn open(&mut self, realm: RealmId) -> Option<Floor<'_>> {
        let (lying, stacks, rested) = self.realms.get_mut(realm)?;
        Some(Floor {
            realm,
            lying: lying?.into_inner(),
            stacks: &mut stacks?.into_inner().0,
            limits: **self.limits.as_ref()?,
            rules: self.rules.as_deref(),
            now: self.clock.as_ref()?.ticks(),
            rested: rested.map(Mut::into_inner),
        })
    }

    /// The realm the stack `id` lies in.
    fn realm_of(&self, id: LyingId) -> Option<RealmId> {
        let is_in = |&realm: &RealmId| {
            let lying = self.realms.get(realm).and_then(|(lying, ..)| lying);
            lying.is_some_and(|lying| lying.get(id).is_some())
        };
        self.realms.numbers().iter().copied().find(is_in)
    }

    /// Takes the stacks that lie in `realm`, to be given back: scripts read them in between.
    fn lend(&mut self, realm: RealmId) -> (Lying, LyingStacks) {
        let Some((lying, stacks, _)) = self.realms.get_mut(realm) else {
            return Default::default();
        };
        (taken(lying), taken(stacks))
    }

    fn give_back(&mut self, realm: RealmId, lent: Lying, lent_stacks: LyingStacks) {
        let Some((lying, stacks, _)) = self.realms.get_mut(realm) else {
            return;
        };
        if let Some(mut lying) = lying {
            *lying.bypass_change_detection() = lent;
        }
        if let Some(mut stacks) = stacks {
            *stacks.bypass_change_detection() = lent_stacks;
        }
    }
}

/// What `state` is, lent: it does not say that it changed.
fn taken<T: Default>(state: Option<Mut<'_, T>>) -> T {
    state.map_or_else(T::default, |mut state| {
        std::mem::take(state.bypass_change_detection())
    })
}

/// Where stacks lie and what they are, at one moment.
pub(super) struct Floor<'a> {
    /// The realm it is of.
    pub(super) realm: RealmId,
    lying: &'a mut Lying,
    stacks: &'a mut BTreeMap<ChunkPos, Inventory>,
    limits: LyingLimits,
    /// What the packs say of them.
    rules: Option<&'a LyingRules>,
    /// Of the `WorldClock`.
    now: u64,
    /// Where those that come to rest are noted, for scripts.
    rested: Option<&'a mut RestedStacks>,
}

impl Floor<'_> {
    /// Where one more may lie in `chunk`, those alike there made one first if it is full. `None`: nowhere.
    pub(super) fn slot(
        &mut self,
        chunk: ChunkPos,
        items: &ItemRegistry,
        saves: &mut ChunkSaves,
    ) -> Option<ItemSlot> {
        self.slot_among(chunk, self.limits.per_chunk, Changing { items, saves })
    }

    /// The same, in a chunk that holds `most`.
    fn slot_among(&mut self, chunk: ChunkPos, most: usize, with: Changing<'_>) -> Option<ItemSlot> {
        let Changing { items, saves } = with;
        if !chunk.is_in_world() || !self.lying.ready(chunk) {
            return None;
        }
        let mut slot = self.lying.free_slot(chunk, most);
        if slot.is_none() {
            self.gather(chunk, items, saves);
            slot = self.lying.free_slot(chunk, most);
        }
        Some(place_of(self.realm, chunk, slot?))
    }

    /// The stacks of `inventory`, which is `owner`'s, lie in `chunk` from now on, each moving and staying as
    /// `lies` says of it, and come from `source`. What finds no place stays where it was: past the settings'
    /// limit, so that only the engine's own makes a chunk full, or one whose stacks inside the chunk cannot
    /// take.
    fn take_all(
        &mut self,
        (owner, inventory): (ItemOwner, &mut Inventory),
        (chunk, source): (ChunkPos, Option<LyingSource>),
        with: Changing<'_>,
        lies: impl Fn(&Self, &HeldStack) -> (LyingBody, Option<u64>),
    ) {
        let Changing { items, saves } = with;
        let stacks = inventory.all();
        let stacks: Vec<(u16, HeldStack)> =
            stacks.map(|(slot, held)| (slot, held.clone())).collect();
        let mut left = false;
        for (slot, held) in stacks {
            if !self.takes_inside(chunk, &held) {
                continue;
            }
            let with = Changing {
                items,
                saves: &mut *saves,
            };
            let Some(to) = self.slot_among(chunk, MAX_LYING_STACKS, with) else {
                break;
            };
            let from = SavedStack {
                item: held.item,
                at: ItemSlot { owner, slot },
                quantity: held.quantity,
            };
            let op = ItemOp::Move { from, to };
            if !saves.record_item_op(op.clone()) {
                break;
            }
            let mut sides = Sides {
                own: (owner, &mut *inventory),
                other: None,
                ground: Some((to.owner, self.inventory(chunk))),
            };
            apply_across(&mut sides, &op);
            left = true;
            let (body, lifetime) = lies(self, &held);
            let at = (chunk, to.slot);
            self.comes(at, (body, None, lifetime), (source, None), items, saves);
        }
        if left {
            inventory.revision = inventory.revision.wrapping_add(1);
        }
    }

    /// Whether `held` may lie in `chunk` with the stacks inside it: those of a chunk's stacks
    /// stay within what a load reads.
    pub(super) fn takes_inside(&self, chunk: ChunkPos, held: &HeldStack) -> bool {
        let there = (self.stacks.get(&chunk)).map_or(0, Inventory::inside_total);
        !held.holds_stacks() || there.saturating_add(held.inside_len()) <= MAX_INNER_STACKS
    }

    /// What lies in `chunk`, to be changed by an operation.
    pub(super) fn inventory(&mut self, chunk: ChunkPos) -> &mut Inventory {
        self.stacks.entry(chunk).or_default()
    }

    /// The stack an operation has just put in `at` flies as `body` says, thrown by `thrower`: what lies there now.
    pub(super) fn thrown(
        &mut self,
        (chunk, slot): (ChunkPos, u16),
        body: LyingBody,
        thrower: PlayerId,
        items: &ItemRegistry,
        saves: &mut ChunkSaves,
    ) -> Option<Handled> {
        let held = self.stacks.get(&chunk)?.get(slot)?;
        let (item, count) = (held.name.clone(), held.quantity.get().into());
        let lifetime = self.lifetime(&item, self.limits.lifetime);
        let source = Some(LyingSource::Player);
        let from = (source, Some(thrower));
        let id = self.comes((chunk, slot), (body, None, lifetime), from, items, saves)?;
        let cell = body.cell();
        Some(Handled {
            id,
            cell,
            item,
            count,
            source,
        })
    }

    /// The stack `id`, just thrown, was no player's doing.
    pub(super) fn not_thrown(&mut self, id: LyingId) {
        self.lying.forget_source(id);
    }

    /// The stack an operation has just put in `at` moves as `body` says and goes after `lifetime` ticks, if it
    /// goes; it comes from `source`, and `thrower` waits longer than others to have it back. Its number.
    fn comes(
        &mut self,
        (chunk, slot): (ChunkPos, u16),
        (body, stuck, lifetime): (LyingBody, Option<Stuck>, Option<u64>),
        (source, thrower): (Option<LyingSource>, Option<PlayerId>),
        items: &ItemRegistry,
        saves: &mut ChunkSaves,
    ) -> Option<LyingId> {
        let now = self.now;
        let held = self.stacks.get(&chunk)?.get(slot)?;
        let taking = self.taking(&held.name);
        let lies = Lies {
            at: (chunk, slot),
            item: held.item,
            body,
            kind: items.id_of(&held.name),
            count: held.quantity,
            // One that holds stacks never goes: nothing destroys it.
            until: (lifetime.filter(|_| !held.holds_stacks()))
                .map(|ticks| now.saturating_add(ticks)),
            taken_from: now.saturating_add(taking.after),
            thrower: thrower.map(|thrower| (thrower, now.saturating_add(taking.thrower_after))),
            within: taking.within,
            source,
            stuck,
            improved: is_improved(held.data.as_ref(), items),
            gathered: Gathered {
                item: taking.gathered,
                said: None,
            },
        };
        let id = self.lying.put(lies, true);
        record_place((saves, self.realm), &lies, now);
        id
    }

    /// The ticks a stack of `item` lies before it goes, `otherwise` when its pack does not say.
    fn lifetime(&self, item: &str, otherwise: Option<u64>) -> Option<u64> {
        match self.rules {
            Some(rules) => rules.lifetime(item, otherwise),
            None => otherwise,
        }
    }

    /// The same for one a dead player leaves: the longer of the two.
    fn lifetime_after_death(&self, item: &str) -> Option<u64> {
        let after_death = self.limits.death_lifetime?;
        let own = self.lifetime(item, Some(after_death))?;
        Some(own.max(after_death))
    }

    /// When and from how far a stack of `item` is picked up.
    fn taking(&self, item: &str) -> Taking {
        (self.rules).map_or_else(Taking::default, |rules| rules.taking(item))
    }

    /// How far around a stack of `item` that comes to rest another like it is joined, if one is.
    fn joins_within(&self, item: &str) -> Option<i32> {
        (self.rules).map_or(Some(JOINS_WITHIN), |rules| rules.joins_within(item))
    }

    fn held(&self, id: LyingId) -> Option<(&Lies, &HeldStack)> {
        let lies = self.lying.get(id)?;
        let (chunk, slot) = lies.at;
        Some((lies, self.stacks.get(&chunk)?.get(slot)?))
    }

    /// Those of `chunk` that may be one stack made one, whatever lies between them.
    fn gather(&mut self, chunk: ChunkPos, items: &ItemRegistry, saves: &mut ChunkSaves) {
        // The last of each kind with room, and what it will be once the joins before are done.
        let mut last: BTreeMap<(&str, u16, Option<&[u8]>, Option<bool>), (LyingId, u32)> =
            BTreeMap::new();
        let mut joins = Vec::new();
        for (_, id) in self.lying.in_chunk(chunk) {
            let Some((lies, held)) = self.held(id) else {
                continue;
            };
            let data = held.data.as_ref().map(StackData::bytes);
            let kind = (held.name.as_str(), held.wear, data, lies.gathered.said);
            let count = u32::from(held.quantity.get());
            let most = max_stack(items, &held.name).map_or(0, u32::from);
            match last.get_mut(&kind) {
                Some((into, sum)) if sum.saturating_add(count) <= most => {
                    *sum += count;
                    joins.push((id, *into));
                }
                _ => {
                    last.insert(kind, (id, count));
                }
            }
        }
        drop(last);
        for (from, into) in joins {
            self.join(from, into, items, saves);
        }
    }

    /// `from` goes into `into`, both of one chunk, if they are alike, all of it fits, a script said the same of both, and no
    /// two players still wait for what they threw.
    fn join(
        &mut self,
        from: LyingId,
        into: LyingId,
        items: &ItemRegistry,
        saves: &mut ChunkSaves,
    ) -> bool {
        let (Some((gone, one)), Some((stays, other))) = (self.held(from), self.held(into)) else {
            return false;
        };
        let sum = (one.quantity).checked_add(other.quantity.get());
        let Some(sum) = sum.filter(|sum| max_stack(items, &one.name) >= Some(sum.get())) else {
            return false;
        };
        let alike = one.stacks_with(other) && gone.gathered == stays.gathered;
        if from == into || gone.at.0 != stays.at.0 || !alike {
            return false;
        }
        let Some(waits) = gone.waits_with(stays, self.now) else {
            return false;
        };
        let (chunk, until, source) = (gone.at.0, gone.until, gone.source);
        let op = ItemOp::Merge {
            from: saved(self.realm, gone, one),
            into: saved(self.realm, stays, other),
            count: one.quantity,
        };
        if !saves.record_item_op(op.clone()) {
            return false;
        }
        apply(self.inventory(chunk), &op);
        self.lying.remove(from, LyingEnd::Joined);
        self.lying.join(into, sum, (until, waits, source));
        if let Some(lies) = self.lying.get(into) {
            record_place((saves, self.realm), lies, self.now);
        }
        true
    }

    /// Those that came to rest: where each lies is written, and one like another beside it becomes one with it.
    fn settle(
        &mut self,
        rested: &[LyingId],
        land: (&VoxelWorld, &BlockRegistry),
        with: Changing<'_>,
    ) {
        let Changing { items, saves } = with;
        for &id in rested {
            let Some(&lies) = self.lying.get(id) else {
                continue;
            };
            record_place((saves, self.realm), &lies, self.now);
            // One that is stuck stays by itself.
            let within = (self.held(id).filter(|_| lies.stuck.is_none()))
                .and_then(|(_, held)| self.joins_within(&held.name));
            let around = grown(lies.body.aabb(), within.unwrap_or(0), 0);
            let others = within.map(|_| {
                let (low, high) = (around.min.block(), around.max.block());
                self.lying.within(low, high)
            });
            // The one it is from now on: itself, or the one it joined.
            let mut stays = id;
            for other in others.into_iter().flatten() {
                let beside = (self.lying.get(other)).is_some_and(|other| {
                    let there = other.body.aabb();
                    // Further than a stack is wide, something may be between them.
                    let far = within.is_some_and(|within| within > JOINS_WITHIN);
                    there.overlaps(around) && (!far || is_way_open(land, lies.body.middle(), there))
                });
                if beside && self.lying.is_still(other) && self.join(id, other, items, saves) {
                    stays = other;
                    break;
                }
            }
            if let Some(rested) = self.rested.as_mut() {
                rested.push(stays);
            }
        }
    }

    /// Those whose way led into another chunk are that chunk's, or stay on their side of its edge.
    fn cross(
        &mut self,
        crossings: Vec<crate::lying::Crossing>,
        world: &VoxelWorld,
        with: Changing<'_>,
    ) {
        let Changing { items, saves } = with;
        // Those with no room, as long as nothing left them: asked once.
        let mut full = BTreeSet::new();
        for crossing in crossings {
            let to = crossing.to;
            // What lies there is being read: it waits for that.
            if self.lying.wanted().contains(&to) {
                continue;
            }
            let slot = (world.chunk(to).is_some() && !full.contains(&to))
                .then(|| self.slot(to, items, saves))
                .flatten();
            if slot.is_none() {
                full.insert(to);
            }
            let moved = slot.and_then(|at| {
                let (lies, held) = self.held(crossing.id)?;
                if !self.takes_inside(to, held) {
                    return None;
                }
                let (chunk, op) = (
                    lies.at.0,
                    ItemOp::Move {
                        from: saved(self.realm, lies, held),
                        to: at,
                    },
                );
                if !saves.record_item_op(op.clone()) {
                    return None;
                }
                let mut from = self.stacks.remove(&chunk)?;
                let mut sides = Sides {
                    own: (ItemOwner::Lying(self.realm, chunk), &mut from),
                    other: Some((at.owner, self.inventory(to))),
                    ground: None,
                };
                apply_across(&mut sides, &op);
                self.keep(chunk, from);
                full.remove(&chunk);
                Some(at.slot)
            });
            match moved {
                Some(slot) => {
                    self.lying.cross(crossing, slot);
                    if let Some(lies) = self.lying.get(crossing.id) {
                        record_place((saves, self.realm), lies, self.now);
                    }
                }
                None => {
                    self.lying.stop(crossing);
                    if let Some(lies) = self.lying.get(crossing.id)
                        && self.lying.is_still(crossing.id)
                    {
                        record_place((saves, self.realm), lies, self.now);
                    }
                }
            }
        }
    }

    /// Those whose time is over go, as many as there is `room` for in the tick.
    fn end(&mut self, room: &mut usize, saves: &mut ChunkSaves) {
        for id in self.lying.ended(self.now, *room) {
            *room = room.saturating_sub(1);
            self.destroy(id, LyingEnd::Late, saves);
        }
    }

    /// Those of `stepped` that touch what destroys them go.
    fn burn(&mut self, stepped: &[LyingId], land: (&VoxelWorld, &Blocks), saves: &mut ChunkSaves) {
        let Some(rules) = self.rules else {
            return;
        };
        for &id in stepped {
            let destroyed = self.held(id).is_some_and(|(lies, held)| {
                let place = (lies.body.at, lies.body.aabb());
                rules.destroys((land.0, land.1), place, Some(&held.name))
            });
            if destroyed {
                self.destroy(id, LyingEnd::Destroyed, saves);
            }
        }
    }

    fn destroy(&mut self, id: LyingId, why: LyingEnd, saves: &mut ChunkSaves) {
        let Some((lies, held)) = self.held(id) else {
            return;
        };
        // The database refuses to delete one that holds stacks: it stays.
        if held.holds_stacks() {
            return;
        }
        let chunk = lies.at.0;
        let op = ItemOp::Destroy {
            from: saved(self.realm, lies, held),
            count: held.quantity,
        };
        if !saves.record_item_op(op.clone()) {
            return;
        }
        apply(self.inventory(chunk), &op);
        self.tidy(chunk);
        self.lying.remove(id, why);
    }

    /// The stacks `stored` of `chunk`, just read, lie there again.
    fn found(&mut self, chunk: ChunkPos, stored: Vec<StoredLying>, items: &ItemRegistry) {
        self.lying.read(chunk);
        let mut stacks = Vec::with_capacity(stored.len());
        for StoredLying { stack, place } in stored {
            // A place that was lost or is another chunk's: it falls from the middle of its own.
            let said = place.and_then(|place| place.gathered);
            let known = place
                .map(|place| (LyingBody::still(place.at), place.left))
                .filter(|(body, _)| body.cell().chunk() == chunk);
            let (body, left) = known.unwrap_or_else(|| {
                let left = self.lifetime(&stack.name, self.limits.lifetime);
                (LyingBody::still(middle(chunk)), left)
            });
            let taking = self.taking(&stack.name);
            let improved = is_improved(stack.data.clone().map(StackData::new).as_ref(), items);
            let lies = Lies {
                at: (chunk, stack.slot),
                item: stack.item,
                body,
                kind: items.id_of(&stack.name),
                count: stack.quantity,
                until: (left.filter(|_| stack.inside.is_empty()))
                    .map(|left| self.now.saturating_add(left)),
                taken_from: 0,
                thrower: None,
                within: taking.within,
                // Not written with it.
                source: None,
                stuck: None,
                improved,
                gathered: Gathered {
                    item: taking.gathered,
                    said,
                },
            };
            // Its slot is its own in the database, and nothing was put here before the read.
            if self.lying.put(lies, false).is_some() {
                stacks.push(stack);
            }
        }
        self.keep(chunk, Inventory::from_stored(stacks));
    }

    fn keep(&mut self, chunk: ChunkPos, inventory: Inventory) {
        if inventory.iter().next().is_some() {
            self.stacks.insert(chunk, inventory);
        }
    }

    fn tidy(&mut self, chunk: ChunkPos) {
        if let Some(inventory) = self.stacks.remove(&chunk) {
            self.keep(chunk, inventory);
        }
    }
}

/// What every operation on the ground asks for.
struct Changing<'a> {
    items: &'a ItemRegistry,
    saves: &'a mut ChunkSaves,
}

fn place_of(realm: RealmId, chunk: ChunkPos, slot: u16) -> ItemSlot {
    ItemSlot {
        owner: ItemOwner::Lying(realm, chunk),
        slot,
    }
}

/// `held`, which lies in `realm`, as it is saved.
fn saved(realm: RealmId, lies: &Lies, held: &HeldStack) -> SavedStack {
    let (chunk, slot) = lies.at;
    SavedStack {
        item: held.item,
        at: place_of(realm, chunk, slot),
        quantity: held.quantity,
    }
}

fn record_place((saves, realm): (&mut ChunkSaves, RealmId), lies: &Lies, now: u64) {
    saves
        .of_mut(realm)
        .record_lying(lies.at.0, lies.item, lies.place(now));
}

/// What `LyingBody::tossed` draws from for the stack `item`: those that leave a place together do not all go
/// one way.
fn tossing(item: ItemId) -> u32 {
    let [low, .., high] = (item.get().wrapping_mul(0x9E37_79B9_7F4A_7C15)).to_le_bytes();
    u32::from_le_bytes([high, low, 0, 0])
}

fn max_stack(items: &ItemRegistry, name: &str) -> Option<u16> {
    Some(items.get(items.id_of(name)?)?.max_stack)
}

fn middle(chunk: ChunkPos) -> SubBlockPos {
    let half = |chunk: i32| (chunk.saturating_mul(CHUNK_SIZE)).saturating_add(CHUNK_SIZE / 2);
    SubBlockPos::from_block(BlockPos::new(half(chunk.x), half(chunk.y), half(chunk.z)))
}

/// `box_` larger by `aside` on each side, and by `above` above and below.
fn grown(box_: Aabb, aside: i32, above: i32) -> Aabb {
    let Aabb { min, max } = box_;
    Aabb {
        min: SubBlockPos::new(
            min.x.saturating_sub(aside),
            min.y.saturating_sub(above),
            min.z.saturating_sub(aside),
        ),
        max: SubBlockPos::new(
            max.x.saturating_add(aside),
            max.y.saturating_add(above),
            max.z.saturating_add(aside),
        ),
    }
}

/// The operations that put `from`, which is `held`, in an inventory: onto the stacks that take it, each up to
/// `most`, then what is left in the slot `selected` if it is empty, else in the first empty one below `slots`.
/// None when nothing of it fits.
fn picked_up(
    inventory: &Inventory,
    (held, mut from): (&HeldStack, SavedStack),
    most: Option<u16>,
    (owner, slots, selected): (ItemOwner, u16, u16),
) -> Vec<ItemOp> {
    let mut ops = Vec::new();
    for (slot, other) in inventory
        .iter()
        // Never into a grid.
        .filter(|(slot, other)| *slot < FIRST_GRID_SLOT && held.stacks_with(other))
    {
        let room = most.unwrap_or(0).saturating_sub(other.quantity.get());
        let Some(count) = NonZeroU16::new(room.min(from.quantity.get())) else {
            continue;
        };
        let into = SavedStack {
            item: other.item,
            at: ItemSlot { owner, slot },
            quantity: other.quantity,
        };
        ops.push(ItemOp::Merge { from, into, count });
        let Some(left) = NonZeroU16::new(from.quantity.get() - count.get()) else {
            return ops;
        };
        from.quantity = left;
    }
    let in_hand = Some(selected).filter(|&slot| slot < slots && inventory.get(slot).is_none());
    if let Some(slot) = in_hand.or_else(|| inventory.free_slot(slots)) {
        ops.push(ItemOp::Move {
            from,
            to: ItemSlot { owner, slot },
        });
    }
    ops
}

impl ItemSystem<'_, '_> {
    /// Gives `player`, whose middle is at `to` and who holds the slot `selected`, what fits of `id`, first into
    /// its stacks that collect it: what did, `None` when nothing does.
    fn pick_up(
        &mut self,
        player: Entity,
        id: LyingId,
        (selected, to): (u16, SubBlockPos),
    ) -> Option<Handled> {
        let realm = self.realm_of(player);
        let (session, mut inventory) = self.players.get_mut(player).ok()?;
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open(realm)) else {
            return None;
        };
        let owner = ItemOwner::Player(session.player);
        let (lies, held) = floor.held(id)?;
        // Its stacks come with it, within what the holders of one inventory hold.
        let inside = inventory.inside_total().saturating_add(held.inside_len());
        if held.holds_stacks() && inside > self.limits.inner_stacks {
            return None;
        }
        let chunk = lies.at.0;
        let there = held.quantity.get();
        let (cell, item, source) = (lies.body.cell(), held.name.clone(), lies.source);
        let gathered = match (&self.holders, &mut self.ids) {
            (Some(holders), Some(ids)) => gather(
                items,
                ids,
                &inventory,
                (&*holders.0, self.limits.inner_stacks),
                (held, saved(realm, lies, held)),
            ),
            _ => Vec::new(),
        };
        let mut taken = false;
        for (slot, op) in gathered {
            // As below, never refused here. Nothing in the operation names its player.
            if !self.saves.record_inside(op.clone(), session.player) {
                break;
            }
            apply_gathered(floor.inventory(chunk), &mut inventory, (slot, &op));
            taken = true;
        }
        // What is left of it, if anything is.
        let ops = floor.held(id).map_or_else(Vec::new, |(lies, held)| {
            picked_up(
                &inventory,
                (held, saved(realm, lies, held)),
                max_stack(items, &held.name),
                (owner, self.limits.slots, selected),
            )
        });
        if ops.is_empty() && !taken {
            return None;
        }
        let mut sides = Sides {
            own: (owner, &mut inventory),
            other: Some((ItemOwner::Lying(realm, chunk), floor.inventory(chunk))),
            ground: None,
        };
        for op in ops {
            // Never refused here: the saves accept edits, and only a reply halts them.
            if !self.saves.record_item_op(op.clone()) {
                break;
            }
            apply_across(&mut sides, &op);
        }
        sides.own.1.revision = sides.own.1.revision.wrapping_add(1);
        let left = floor.held(id).map_or(0, |(_, held)| held.quantity.get());
        floor.lying.take(id, to, left);
        floor.tidy(chunk);
        Some(Handled {
            id,
            cell,
            item,
            count: there.saturating_sub(left).into(),
            source,
        })
    }

    fn revision(&self, player: Entity) -> Option<u32> {
        let (_, inventory) = self.players.get(player).ok()?;
        Some(inventory.revision())
    }
}

/// The read of a chunk's stacks.
enum Reading {
    Waits(PendingLyingLoad),
    /// It failed for a passing reason, or could not be asked: again at that time.
    Again(u64),
}

/// The reads on their way, by chunk.
#[derive(Default)]
pub(crate) struct Reads(BTreeMap<ChunkPos, Reading>);

impl Reads {
    /// Moves the read of each loaded chunk with stacks one step on.
    fn go_on(&mut self, floor: &mut Floor<'_>, loads: Option<&WorldLoads>, items: &ItemRegistry) {
        for chunk in floor.lying.take_left() {
            floor.stacks.remove(&chunk);
        }
        self.0
            .retain(|chunk, _| floor.lying.wanted().contains(chunk));
        let wanted: Vec<ChunkPos> = floor.lying.wanted().iter().copied().collect();
        for chunk in wanted {
            let again = Reading::Again(floor.now.saturating_add(READ_AGAIN));
            let reading = match self.0.remove(&chunk) {
                Some(Reading::Again(at)) if at > floor.now => Some(Reading::Again(at)),
                Some(Reading::Waits(pending)) => match pending.try_answer() {
                    Err(pending) => Some(Reading::Waits(pending)),
                    Ok(Ok(stored)) => {
                        floor.found(chunk, stored, items);
                        None
                    }
                    Ok(Err(error @ DbError::Corrupt { .. })) => {
                        warn!(?chunk, %error, "the stacks lying in a chunk cannot be read: they stay there");
                        floor.lying.unreadable(chunk);
                        None
                    }
                    Ok(Err(_)) => Some(again),
                },
                None | Some(Reading::Again(_)) => match (loads, ChunkKey::of(floor.realm, chunk)) {
                    (Some(loads), Some(key)) => {
                        Some(loads.0.try_load_lying(key).map_or(again, Reading::Waits))
                    }
                    // No world database: nothing was ever kept.
                    _ => {
                        floor.lying.read(chunk);
                        None
                    }
                },
            };
            self.0.extend(reading.map(|reading| (chunk, reading)));
        }
    }
}

/// What of a stack that lies there a player threw or picked up.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Handled {
    pub(crate) id: LyingId,
    pub(crate) cell: BlockPos,
    /// The item's name.
    pub(crate) item: String,
    pub(crate) count: u32,
    /// Where it came from, when that is sure.
    pub(crate) source: Option<LyingSource>,
}

/// The player `player` threw a stack or picked one up by itself, for whoever listens. Nothing of what a script, a
/// death or a grid that closes does.
#[derive(Event, Clone, PartialEq, Eq, Debug)]
pub(crate) struct GroundUsed {
    pub(crate) player: Entity,
    pub(crate) what: Handled,
    /// Thrown, rather than picked up.
    pub(crate) thrown: bool,
}

/// A player that may pick stacks up.
type Picker = (
    Entity,
    &'static SessionPlayer,
    &'static SimPos,
    Option<&'static BodyState>,
    &'static MoveState,
    Option<&'static SelectedSlot>,
    Option<&'static PlayerMode>,
    &'static InRealm,
);

/// A stack that lies in a realm: its number is that realm's.
type LyingAt = (RealmId, LyingId);

/// A stack a player walks over: the nearest player first, then the first that ever came.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Reached {
    realm: RealmId,
    id: LyingId,
    distance: i64,
    player: PlayerId,
}

/// Who would pick it up.
#[derive(Clone, Copy, Debug)]
struct Picks {
    player: Entity,
    /// The slot in their hand.
    selected: u16,
    middle: SubBlockPos,
    /// The box of the stack when it is past what is picked up by walking over it: nothing solid may be on the way to it.
    far: Option<Aabb>,
}

/// The stacks that something hid from a player who would pick them up, each with when the way is looked at again. Only
/// those they are still near.
pub(crate) type Hidden = BTreeMap<(Entity, LyingAt), u64>;

/// What a stack that lies does in the land of its realm.
type Land = (
    Option<&'static mut RealmBlocks>,
    Option<&'static ChunkHolders>,
);

impl Floor<'_> {
    /// One tick of the stacks of a realm, in the chunks that somebody holds: they fall, cross into other chunks, burn, rest and
    /// go. `moved` and `ended`: how many more may move, and be gone for their time, in the tick.
    fn go_on(
        &mut self,
        (world, blocks, held): (&VoxelWorld, &Blocks, impl Fn(ChunkPos) -> bool),
        (items, saves): (&ItemRegistry, &mut ChunkSaves),
        (moved, ended): (&mut usize, &mut usize),
    ) {
        let stepped = step(self.lying, (world, blocks, items), held, moved);
        let with = Changing {
            items,
            saves: &mut *saves,
        };
        self.cross(stepped.crossings, world, with);
        self.burn(&stepped.stepped, (world, blocks), saves);
        let with = Changing {
            items,
            saves: &mut *saves,
        };
        self.settle(&stepped.rested, (world, blocks), with);
        self.end(ended, saves);
    }
}

/// What did not fit in the inventory of each player, as it was at that revision, and what they still walk
/// over: not tried again until one of the two changes.
pub(crate) type NotTaken = BTreeMap<Entity, (u32, BTreeSet<LyingAt>)>;

/// One tick of the stacks that lie in the realms (module doc). Nothing moves while the saves refuse. The blocks are
/// taken to be written because whoever is asked of what is picked up is lent it, and gives it back as it was.
pub(crate) fn lie(
    mut system: ItemSystem<'_, '_>,
    mut lands: Realms<'_, '_, Land>,
    (blocks, bodies): (Option<Res<'_, Blocks>>, Option<Res<'_, Bodies>>),
    (loads, modes): (Option<Res<'_, WorldLoads>>, PlayModes<'_>),
    players: Query<'_, '_, Picker, (Without<Placing>, Without<Dead>)>,
    (judge, asked_about): (Option<ResMut<'_, StackJudge>>, Query<'_, '_, PlayerParts>),
    (mut reads, mut turns): (Local<'_, BTreeMap<RealmId, Reads>>, Local<'_, Turns>),
    (mut not_taken, mut refusals): (Local<'_, NotTaken>, Local<'_, Refusals>),
    mut hidden: Local<'_, Hidden>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(blocks), Some(bodies)) = (blocks, bodies) else {
        return;
    };
    lands.forget_closed(&mut reads);
    // Of a tick, for all the realms.
    let mut ended = ENDED_PER_TICK;
    let mut moved = None;
    let mut now = None;
    for realm in turns.of(&lands) {
        let Some((Some(world), holders)) = lands.get(realm) else {
            continue;
        };
        let system = &mut system;
        let (Some(items), Some(mut floor)) = (&system.items, system.ground.open(realm)) else {
            continue;
        };
        let reads = reads.entry(realm).or_default();
        reads.go_on(&mut floor, loads.as_deref(), items);
        if !system.saves.accepts_edits() {
            continue;
        }
        let held = |chunk| holders.is_some_and(|holders| holders.is_held(chunk));
        let room = (moved.get_or_insert(floor.limits.moved_per_tick), &mut ended);
        floor.go_on((world, &blocks, held), (items, &mut system.saves), room);
        now = Some(floor.now);
    }
    let Some(now) = now else {
        return;
    };
    let reached = reached(&mut system, (&bodies, &modes), &players);
    let before = std::mem::take(&mut *not_taken);
    let mut judge = judge.filter(|_| !reached.is_empty());
    let judge = judge.as_mut().and_then(|judge| judge.0.as_mut());
    let mut asking = Asking::of(judge, &mut refusals, now);
    let looked = std::mem::take(&mut *hidden);
    for (Reached { realm, id, .. }, picks) in reached {
        let player = picks.player;
        let Some((Some(mut world), _)) = lands.get_mut(realm) else {
            continue;
        };
        let world = world.bypass_change_detection();
        let Some(revision) = system.revision(player) else {
            continue;
        };
        let known = (before.get(&player))
            .is_some_and(|(at, refused)| *at == revision && refused.contains(&(realm, id)));
        let asks = !known;
        // Refused lately, it lies there for whoever else walks over it.
        if asks && asking.is_refused(player, id) {
            continue;
        }
        if !known && let Some(stack) = picks.far {
            let waits = looked
                .get(&(player, (realm, id)))
                .filter(|again| now < **again);
            let again = waits.copied().or_else(|| {
                let open = is_way_open((world, &blocks), picks.middle, stack);
                (!open).then(|| now.saturating_add(LOOKED_AGAIN))
            });
            if let Some(again) = again {
                hidden.insert((player, (realm, id)), again);
                continue;
            }
        }
        // Once nothing else is in the way.
        let asked = (player, id, picks.selected);
        if asks && asking.lets(&mut system, world, &asked_about, asked) != Answer::Lets {
            continue;
        }
        let picked = if known {
            None
        } else {
            system.pick_up(player, id, (picks.selected, picks.middle))
        };
        if let Some(what) = picked {
            // Nothing is, once the saves refuse.
            if what.count > 0 {
                commands.trigger(GroundUsed {
                    player,
                    what,
                    thrown: false,
                });
            }
        } else {
            let (at, refused) = not_taken.entry(player).or_default();
            if *at != revision {
                refused.clear();
                *at = revision;
            }
            refused.insert((realm, id));
        }
    }
}

/// Whether nothing solid, and no chunk that is not loaded, is between `from` and the box `stack`: the way of a blow
/// that turns all around.
fn is_way_open(
    (world, blocks): (&VoxelWorld, &BlockRegistry),
    from: SubBlockPos,
    stack: Aabb,
) -> bool {
    let blow = Blow {
        eyes: from,
        yaw: 0,
        pitch: 0,
        reach: WAY,
        arc: 360,
    };
    !struck(world, blocks, &blow, [((), stack)], NonZeroU8::MIN).is_empty()
}

/// The stacks each player walks over, by stack and then in the order they are served; with each, who would pick it
/// up.
fn reached(
    system: &mut ItemSystem<'_, '_>,
    (bodies, modes): (&Bodies, &PlayModes<'_>),
    players: &Query<'_, '_, Picker, (Without<Placing>, Without<Dead>)>,
) -> Vec<(Reached, Picks)> {
    let mut found = Vec::new();
    for (entity, session, at, body, movement, selected, mode, &InRealm(realm)) in players {
        if movement.noclipping() || !modes.rules(mode).picks_up {
            continue;
        }
        let Some(floor) = system.ground.open(realm) else {
            continue;
        };
        let furthest = (floor.rules).map_or_else(|| Taking::default().within, LyingRules::furthest);
        let body: BodyMotion = bodies.of(body);
        let own = Aabb::from_feet(at.0, body.half_width, body.height);
        let near = |within: i32| grown(own, within, within / 2);
        let around = near(furthest);
        let middle = SubBlockPos::new(at.0.x, at.0.y.saturating_add(body.height / 2), at.0.z);
        for id in (floor.lying).within(around.min.block(), around.max.block()) {
            let taken = (floor.lying.get(id)).filter(|lies| {
                lies.may_be_taken_by(session.player, floor.now)
                    && lies.body.aabb().overlaps(near(lies.within))
            });
            if let Some(lies) = taken {
                let reached = Reached {
                    realm,
                    id,
                    distance: distance(at.0, lies.body.at),
                    player: session.player,
                };
                let stack = lies.body.aabb();
                let picks = Picks {
                    player: entity,
                    selected: selected.map_or(0, |selected| selected.0),
                    middle,
                    far: (lies.within > TAKEN_WITHIN && !stack.overlaps(near(TAKEN_WITHIN)))
                        .then_some(stack),
                };
                found.push((reached, picks));
            }
        }
    }
    found.sort_unstable_by_key(|&(reached, _)| reached);
    found
}

/// The square of the distance between two points, in units.
fn distance(one: SubBlockPos, other: SubBlockPos) -> i64 {
    let axis = |one: i32, other: i32| {
        let apart = i64::from(one) - i64::from(other);
        apart.saturating_mul(apart)
    };
    axis(one.x, other.x)
        .saturating_add(axis(one.y, other.y))
        .saturating_add(axis(one.z, other.z))
}

/// Those that rest beside a cell the frame changed, or where it changed what draws them, move again.
pub(crate) fn wake(
    mut realms: Realms<
        '_,
        '_,
        (
            &'static FrameEdits,
            Option<&'static RealmBlocks>,
            Option<&'static mut Lying>,
        ),
    >,
) {
    for &realm in &*realms.numbers() {
        let Some((frame, world, Some(mut lying))) = realms.get_mut(realm) else {
            continue;
        };
        lying.wake_around(frame.changed_cells());
        if let Some(world) = world {
            lying.wake_drawn(world, frame.changed_cells());
        }
    }
}

#[cfg(test)]
mod tests;
