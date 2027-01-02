//! The containers somebody needed (ADR 0088): a cell's stacks are read from the world database
//! when it is first mined, used, placed or broken, kept while its chunk is in memory, and told
//! to whoever has its screen open. A tick works on the reads that wait and the screens open,
//! never on the world nor on everything held.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use game_content::screens::SlotHolder;
use game_net::UiChannel;
use game_persistence::{DbError, PendingContainerLoad, RealmId};
use game_protocol::{Container, UiToClient, WireStack};
use game_sim::{
    Blocks, Bodies, BodyState, HandsChange, Items, PlayModes, PlayerMode, SimPos, Statuses, Tick,
    VoxelWorld, body_in, hands_of,
};
use game_voxel::{BlockId, BlockPos};
use lightyear::prelude::{ControlledBy, MessageSender};

use super::Inventory;
use super::opened::inside_of;
use super::sync::{differences, labels, leave_out, messages, shown};
use crate::edit::{EditHolds, reaches};
use crate::mechanisms::{BlockContainers, BlockScreens};
use crate::realm::{InRealm, RealmBlocks, Realms, Turns};
use crate::screens::{PackScreens, ScreenSession};
use crate::streaming::ChunkStream;
use crate::world::WorldLoads;

/// Cells held that are looked at in a tick, all realms together, to forget those whose chunk left memory.
const PRUNED_PER_TICK: usize = 64;

/// The blocks whose use opens a screen, on the world's ids: the number of the screen of each.
#[derive(Resource, Default, Debug)]
pub(crate) struct ContainerBlocks {
    /// Those that hold stacks, which the screen shows.
    holding: BTreeMap<BlockId, u16>,
    /// Those that hold nothing: a place to work at (ADR 0092).
    opening: BTreeMap<BlockId, u16>,
}

impl ContainerBlocks {
    fn of(
        rules: &BlockContainers,
        opens: Option<&BlockScreens>,
        blocks: &Blocks,
        screens: &PackScreens,
    ) -> Self {
        let of = |named: &BTreeMap<String, String>| -> BTreeMap<BlockId, u16> {
            let screen_of = |id| {
                let name = blocks.type_name(blocks.block_type(id)?)?;
                let screen = named.get(name)?;
                Some((id, screens.defs.number_of(screen)?))
            };
            blocks.ids().filter_map(screen_of).collect()
        };
        Self {
            holding: of(&rules.0),
            opening: opens.map_or_else(BTreeMap::new, |opens| of(&opens.0)),
        }
    }

    /// Each block that holds stacks, with the screen it opens.
    pub(crate) fn screens(&self) -> impl Iterator<Item = (BlockId, u16)> {
        (self.holding.iter()).map(|(&block, &screen)| (block, screen))
    }

    /// The screen that shows what `block` holds.
    pub(crate) fn screen_of(&self, block: BlockId) -> Option<u16> {
        self.holding.get(&block).copied()
    }
}

/// A cell's container, from the moment something needed it until it is found that its chunk
/// left memory: what it holds stays true meanwhile, only the item system changes it.
enum Stored {
    /// Still to be asked for (the load queue was full).
    Ask,
    Reading(PendingContainerLoad),
    Ready(Inventory),
    /// Rows this build cannot read: it is never taken for empty.
    Unreadable,
}

/// The containers of a realm that are held, by cell.
#[derive(Component, Default)]
pub(crate) struct Containers {
    held: BTreeMap<BlockPos, Stored>,
    /// Those still to be asked for or read.
    pending: BTreeSet<BlockPos>,
    /// The last cell looked at to be forgotten.
    pruned: Option<BlockPos>,
    /// Those read, or given to somebody to change, since the blocks that work were last looked at: with the
    /// revision before the first who might.
    touched: BTreeMap<BlockPos, Option<u32>>,
    /// Those read, or changed by anybody, since the blocks that move stacks were last told of it.
    stirred: BTreeSet<BlockPos>,
}

impl Containers {
    /// The stacks of `cell`, once read.
    pub(crate) fn get(&self, cell: BlockPos) -> Option<&Inventory> {
        match self.held.get(&cell)? {
            Stored::Ready(inventory) => Some(inventory),
            Stored::Ask | Stored::Reading(_) | Stored::Unreadable => None,
        }
    }

    /// The stacks of `cell`, for whoever changes them: a block that works there looks at them again.
    pub(crate) fn get_mut(&mut self, cell: BlockPos) -> Option<&mut Inventory> {
        if let Some(before) = self.get(cell).map(Inventory::revision) {
            self.touched.entry(cell).or_default().get_or_insert(before);
        }
        self.worked(cell)
    }

    /// As [`Self::get_mut`], for what the block of `cell` does itself.
    pub(super) fn worked(&mut self, cell: BlockPos) -> Option<&mut Inventory> {
        match self.held.get_mut(&cell)? {
            Stored::Ready(inventory) => {
                self.stirred.insert(cell);
                Some(inventory)
            }
            Stored::Ask | Stored::Reading(_) | Stored::Unreadable => None,
        }
    }

    /// The stacks of two cells, `one`'s first, as [`Self::get_mut`]. `None` unless both are read.
    pub(super) fn pair(&mut self, one: BlockPos, other: BlockPos) -> Option<[&mut Inventory; 2]> {
        if one == other || self.get(one).is_none() || self.get(other).is_none() {
            return None;
        }
        for cell in [one, other] {
            self.get_mut(cell)?;
        }
        // What two borrows of one map ask for: the lowest and the highest of the cells between the two.
        let mut between = self.held.range_mut(one.min(other)..=one.max(other));
        let (_, low) = between.next()?;
        let (_, high) = between.next_back()?;
        let (Stored::Ready(low), Stored::Ready(high)) = (low, high) else {
            return None;
        };
        Some(if one < other {
            [low, high]
        } else {
            [high, low]
        })
    }

    /// The cells read, or whose stacks somebody could change, since the last call.
    pub(super) fn take_stirred(&mut self) -> BTreeSet<BlockPos> {
        std::mem::take(&mut self.stirred)
    }

    /// Whether the stacks of `cell` are being read, `false` once they are; `None` when they
    /// cannot be, or were let go.
    pub(crate) fn reading(&self, cell: BlockPos) -> Option<bool> {
        match self.held.get(&cell)? {
            Stored::Ask | Stored::Reading(_) => Some(true),
            Stored::Ready(_) => Some(false),
            Stored::Unreadable => None,
        }
    }

    /// The cells read since the last call, or whose stacks somebody could change: `true` for those that did
    /// change.
    pub(super) fn take_touched(&mut self) -> BTreeMap<BlockPos, bool> {
        let touched = std::mem::take(&mut self.touched).into_iter();
        let changed = touched.map(|(cell, before)| {
            let now = self.get(cell).map(Inventory::revision);
            (cell, before.is_some() && before != now)
        });
        changed.collect()
    }

    /// Whether what `cell` holds cannot be read.
    pub(super) fn is_unreadable(&self, cell: BlockPos) -> bool {
        matches!(self.held.get(&cell), Some(Stored::Unreadable))
    }

    pub(crate) fn want(&mut self, cell: BlockPos) {
        if let Entry::Vacant(free) = self.held.entry(cell) {
            free.insert(Stored::Ask);
            self.pending.insert(cell);
        }
    }

    /// `inventory` as what `cell` holds, read.
    #[cfg(test)]
    pub(crate) fn hold(&mut self, cell: BlockPos, inventory: Inventory) {
        self.pending.remove(&cell);
        self.held.insert(cell, Stored::Ready(inventory));
    }

    /// Moves each read that waits one step on; `realm`: whose containers these are.
    fn read(&mut self, realm: RealmId, loads: Option<&WorldLoads>, holds: &mut EditHolds) {
        for cell in std::mem::take(&mut self.pending) {
            let Some(stored) = self.held.remove(&cell) else {
                continue;
            };
            let stored = match stored {
                Stored::Ask => match loads {
                    // No world database: nothing was ever kept.
                    None => Stored::Ready(Inventory::default()),
                    Some(loads) => loads
                        .0
                        .try_load_container(realm, cell)
                        .map_or(Stored::Ask, Stored::Reading),
                },
                Stored::Reading(pending) => match pending.try_answer() {
                    Err(pending) => Stored::Reading(pending),
                    Ok(Ok(stacks)) => Stored::Ready(Inventory::from_stored(stacks)),
                    Ok(Err(error @ DbError::Corrupt { .. })) => {
                        warn!(?cell, %error, "a container cannot be read: it stays closed");
                        Stored::Unreadable
                    }
                    // Passing: asked again at the next need, which the blocks that move stacks have.
                    Ok(Err(_)) => {
                        self.stirred.insert(cell);
                        continue;
                    }
                },
                other => other,
            };
            match stored {
                Stored::Ask | Stored::Reading(_) => {
                    self.pending.insert(cell);
                }
                Stored::Ready(_) => {
                    holds.known.insert(cell);
                    self.touched.entry(cell).or_default();
                    self.stirred.insert(cell);
                }
                Stored::Unreadable => {}
            }
            self.held.insert(cell, stored);
        }
    }

    /// Forgets the cells whose chunk left memory, looking at `most` of those held at each call and taking them off.
    fn prune(&mut self, world: &VoxelWorld, holds: &mut EditHolds, most: &mut usize) {
        // All of them would do for having looked at none.
        let Some(last) = most.checked_sub(1) else {
            return;
        };
        let after = self.pruned.map_or(Bound::Unbounded, Bound::Excluded);
        let looked: Vec<BlockPos> = self
            .held
            .range((after, Bound::Unbounded))
            .map(|(&cell, _)| cell)
            .take(*most)
            .collect();
        // Past the last one, the next call starts again.
        self.pruned = looked.get(last).copied();
        *most -= looked.len();
        for cell in looked {
            if world.chunk(cell.chunk()).is_none() {
                self.held.remove(&cell);
                self.pending.remove(&cell);
                self.touched.remove(&cell);
                self.stirred.remove(&cell);
                holds.known.remove(&cell);
            }
        }
    }
}

/// Finds the ids of the blocks whose use opens a screen, when the world's content arrives; the edits of each realm are
/// told them, those of one that opens later as it does.
pub(crate) fn follow_content(
    (rules, opens): (
        Option<Res<'_, BlockContainers>>,
        Option<Res<'_, BlockScreens>>,
    ),
    blocks: Option<Res<'_, Blocks>>,
    screens: Res<'_, PackScreens>,
    mut kept: ResMut<'_, ContainerBlocks>,
    mut holds: Realms<'_, '_, &'static mut EditHolds>,
) {
    let (Some(rules), Some(blocks)) = (rules, blocks) else {
        return;
    };
    let opens_changed = opens.as_ref().is_some_and(DetectChanges::is_changed);
    let changed =
        rules.is_changed() || opens_changed || blocks.is_changed() || screens.is_changed();
    if changed {
        *kept = ContainerBlocks::of(&rules, opens.as_deref(), &blocks, &screens);
    }
    for &realm in &*holds.numbers() {
        let holds = holds.get_mut(realm);
        if let Some(mut holds) = holds.filter(|holds| changed || holds.is_added()) {
            holds.blocks = kept.holding.keys().copied().collect();
            holds.opening = kept.opening.keys().copied().collect();
        }
    }
}

/// The containers of a realm, and what its edits know of them.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct KeptLand {
    world: Option<&'static RealmBlocks>,
    containers: &'static mut Containers,
    holds: &'static mut EditHolds,
}

/// Takes what the frame's edits asked and used, moves each read on, forgets some cells whose
/// chunk left, then opens the screens that waited and closes those that may not stay.
pub(crate) fn serve_containers(
    mut realms: Realms<'_, '_, KeptLand>,
    mut players: Query<
        '_,
        '_,
        (
            &mut ScreenSession,
            &SimPos,
            Option<&BodyState>,
            Option<&PlayerMode>,
            Option<&Statuses>,
            &InRealm,
        ),
    >,
    kept: Res<'_, ContainerBlocks>,
    (bodies, modes): (Option<Res<'_, Bodies>>, PlayModes<'_>),
    loads: Option<Res<'_, WorldLoads>>,
    tick: Option<Res<'_, Tick>>,
    mut turns: Local<'_, Turns>,
) {
    let tick = tick.map(|tick| *tick);
    let mut pruned = PRUNED_PER_TICK;
    for realm in turns.of(&realms) {
        let Some(mut land) = realms.get_mut(realm) else {
            continue;
        };
        let (containers, holds) = (&mut *land.containers, &mut *land.holds);
        for cell in holds.wanted.drain(..) {
            containers.want(cell);
        }
        let used = std::mem::take(&mut holds.used);
        let (Some(world), true) = (land.world, bodies.is_some()) else {
            continue;
        };
        for (player, cell) in used {
            let Ok((mut session, ..)) = players.get_mut(player) else {
                continue;
            };
            // Reached and granted in this very frame.
            let block = world.cell(cell).map(|held| held.first);
            if let Some(&screen) = block.and_then(|block| kept.opening.get(&block)) {
                session.open_at(screen, cell);
            } else {
                session.set_opening(Some(cell));
                containers.want(cell);
            }
        }
        containers.prune(world, holds, &mut pruned);
        containers.read(realm, loads.as_deref(), holds);
    }
    let Some(bodies) = bodies else {
        return;
    };
    for (mut session, at, body, mode, statuses, &InRealm(realm)) in &mut players {
        let (open, opening) = (session.container(), session.opening());
        let at_block = session.block();
        if open.is_none() && opening.is_none() && at_block.is_none() {
            continue;
        }
        let Some(land) = realms.get(realm) else {
            continue;
        };
        let (Some(world), containers) = (land.world, land.containers) else {
            continue;
        };
        let block_at = |cell| world.cell(cell).map(|held| held.first);
        let hands = tick.map_or_else(HandsChange::default, |tick| hands_of(statuses, tick));
        let motion = hands.on(body_in(modes.rules(mode), bodies.of(body)));
        let screen_of = |cell| kept.holding.get(&block_at(cell)?).copied();
        if let Some(cell) = at_block
            && !(reaches(at.0, &motion, cell)
                && block_at(cell)
                    .and_then(|block| kept.opening.get(&block))
                    .copied()
                    == session.current())
        {
            session.dismiss();
            session.set_opening(opening);
        }
        // The open one first, whatever else waits to be opened: no action on it may follow.
        if let Some((_, cell)) = open
            && !(reaches(at.0, &motion, cell)
                && screen_of(cell).is_some_and(|screen| Some(screen) == session.current())
                && containers.get(cell).is_some())
        {
            session.dismiss();
            session.set_opening(opening);
        }
        let Some(cell) = opening else {
            continue;
        };
        let reached = reaches(at.0, &motion, cell);
        match (screen_of(cell), containers.held.get(&cell)) {
            (Some(screen), Some(Stored::Ready(_))) if reached => {
                session.open_container(screen, cell);
            }
            (Some(_), Some(Stored::Ask | Stored::Reading(_))) if reached => {}
            _ => session.set_opening(None),
        }
    }
}

/// What a player's link was last told of the container it has open.
#[derive(Component, Debug)]
pub(super) struct ContainerTold {
    session: u16,
    /// `None` once forgotten: the whole container is sent again.
    revision: Option<u32>,
    slots: BTreeMap<u16, WireStack>,
}

impl ContainerTold {
    pub(super) fn forget(&mut self) {
        self.revision = None;
    }
}

/// Tells each player what changed in the container it has open, or inside the stack: the whole of it at first,
/// then the slots that differ. After the screens, whose opening comes first.
pub(super) fn send_containers(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &ScreenSession,
            &ControlledBy,
            &InRealm,
            Option<&Inventory>,
            Option<&mut ContainerTold>,
        ),
    >,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&ChunkStream>)>,
    containers: Realms<'_, '_, &'static Containers>,
    screens: Res<'_, PackScreens>,
    items: Option<Res<'_, Items>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(items) = items else {
        return;
    };
    for (player, session, controlled, &InRealm(realm), own, told) in &mut players {
        // What is inside a stack, worked out only when its player's inventory changed.
        let inside;
        let (number, inventory, holder) = if let Some((number, cell)) = session.container() {
            let held = containers.get(realm).and_then(|held| held.get(cell));
            (number, held, SlotHolder::Block)
        } else if let Some((number, slot, item)) = session.holder() {
            let known = (told.as_deref()).is_some_and(|told| {
                told.session == number && told.revision == own.map(Inventory::revision)
            });
            if known {
                continue;
            }
            inside = own.and_then(|own| inside_of(own, (slot, item)));
            (number, inside.as_ref(), SlotHolder::Held)
        } else {
            continue;
        };
        let (Some(inventory), Some((_, screen))) = (
            inventory,
            session
                .current()
                .and_then(|screen| screens.defs.get(screen)),
        ) else {
            continue;
        };
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        // A stack past the slots the screen counts is kept and not shown.
        let slots = screen.slots_of(holder);
        let mut now = shown(inventory, &items);
        now.retain(|&slot, _| slot < slots);
        let revision = inventory.revision();
        let known = told
            .as_deref()
            .filter(|told| told.session == number && told.revision.is_some());
        if known.is_some_and(|told| told.revision == Some(revision) && told.slots == now) {
            continue;
        }
        let whole = known.is_none();
        let changes = known.map_or_else(
            || differences(&BTreeMap::new(), &now),
            |told| differences(&told.slots, &now),
        );
        let container = Container::Screen { session: number };
        let mut labels = labels(inventory, &items);
        let held = told.as_deref().filter(|told| told.session == number);
        leave_out(&mut labels, held.map(|told| &told.slots));
        for message in messages((container, revision), whole, &changes, &labels) {
            sender.send::<UiChannel>(message);
        }
        let now = ContainerTold {
            session: number,
            revision: Some(revision),
            slots: now,
        };
        match told {
            Some(mut told) => *told = now,
            None => {
                commands.entity(player).insert(now);
            }
        }
    }
}

#[cfg(test)]
mod tests;
