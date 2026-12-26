//! The containers somebody needed (ADR 0088): a cell's stacks are read from the world database
//! when it is first mined, used, placed or broken, kept while its chunk is in memory, and told
//! to whoever has its screen open. A tick works on the reads that wait and the screens open,
//! never on the world nor on everything held.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use bevy::prelude::*;
use game_content::screens::SlotHolder;
use game_net::UiChannel;
use game_persistence::{DbError, PendingContainerLoad};
use game_protocol::{Container, UiToClient, WireStack};
use game_sim::{Blocks, Bodies, BodyState, Items, SimPos, VoxelWorld};
use game_voxel::{BlockId, BlockPos};
use lightyear::prelude::{ControlledBy, MessageSender};

use super::Inventory;
use super::sync::{differences, messages, shown};
use crate::edit::{EditHolds, reaches};
use crate::mechanisms::BlockContainers;
use crate::screens::{PackScreens, ScreenSession};
use crate::streaming::ChunkStream;
use crate::world::WorldLoads;

/// Cells held that are looked at in a tick, to forget those whose chunk left memory.
const PRUNED_PER_TICK: usize = 64;

/// The blocks that hold stacks, on the world's ids: the number of the screen each opens.
#[derive(Resource, Default, Debug)]
pub(crate) struct ContainerBlocks(BTreeMap<BlockId, u16>);

impl ContainerBlocks {
    /// Each block that holds stacks, with the screen it opens.
    pub(crate) fn screens(&self) -> impl Iterator<Item = (BlockId, u16)> {
        self.0.iter().map(|(&block, &screen)| (block, screen))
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

/// The containers held, by cell.
#[derive(Resource, Default)]
pub(crate) struct Containers {
    held: BTreeMap<BlockPos, Stored>,
    /// Those still to be asked for or read.
    pending: BTreeSet<BlockPos>,
    /// The last cell looked at to be forgotten.
    pruned: Option<BlockPos>,
}

impl Containers {
    /// The stacks of `cell`, once read.
    pub(crate) fn get(&self, cell: BlockPos) -> Option<&Inventory> {
        match self.held.get(&cell)? {
            Stored::Ready(inventory) => Some(inventory),
            Stored::Ask | Stored::Reading(_) | Stored::Unreadable => None,
        }
    }

    pub(crate) fn get_mut(&mut self, cell: BlockPos) -> Option<&mut Inventory> {
        match self.held.get_mut(&cell)? {
            Stored::Ready(inventory) => Some(inventory),
            Stored::Ask | Stored::Reading(_) | Stored::Unreadable => None,
        }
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

    pub(crate) fn want(&mut self, cell: BlockPos) {
        if let Entry::Vacant(free) = self.held.entry(cell) {
            free.insert(Stored::Ask);
            self.pending.insert(cell);
        }
    }

    /// Moves each read that waits one step on.
    fn read(&mut self, loads: Option<&WorldLoads>, holds: &mut EditHolds) {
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
                        .try_load_container(cell)
                        .map_or(Stored::Ask, Stored::Reading),
                },
                Stored::Reading(pending) => match pending.try_answer() {
                    Err(pending) => Stored::Reading(pending),
                    Ok(Ok(stacks)) => Stored::Ready(Inventory::from_stored(stacks)),
                    Ok(Err(error @ DbError::Corrupt { .. })) => {
                        warn!(?cell, %error, "a container cannot be read: it stays closed");
                        Stored::Unreadable
                    }
                    // Passing: asked again at the next need.
                    Ok(Err(_)) => continue,
                },
                other => other,
            };
            if matches!(stored, Stored::Ask | Stored::Reading(_)) {
                self.pending.insert(cell);
            }
            self.held.insert(cell, stored);
            self.note(cell, holds);
        }
    }

    /// Forgets the cells whose chunk left memory, a few of those held at each call.
    fn prune(&mut self, world: &VoxelWorld, holds: &mut EditHolds) {
        let after = self.pruned.map_or(Bound::Unbounded, Bound::Excluded);
        let looked: Vec<BlockPos> = self
            .held
            .range((after, Bound::Unbounded))
            .map(|(&cell, _)| cell)
            .take(PRUNED_PER_TICK)
            .collect();
        // Past the last one, the next call starts again.
        self.pruned = looked.get(PRUNED_PER_TICK - 1).copied();
        for cell in looked {
            if world.chunk(cell.chunk()).is_none() {
                self.held.remove(&cell);
                self.pending.remove(&cell);
                holds.empty.remove(&cell);
            }
        }
    }

    /// Says in `holds` whether `cell` is known to hold nothing: to be called at once after any
    /// change of its stacks, the next edit reads it.
    pub(crate) fn note(&self, cell: BlockPos, holds: &mut EditHolds) {
        if self
            .get(cell)
            .is_some_and(|inventory| inventory.iter().next().is_none())
        {
            holds.empty.insert(cell);
        } else {
            holds.empty.remove(&cell);
        }
    }
}

/// Finds the ids of the blocks that hold stacks, when the world's content arrives.
pub(crate) fn follow_content(
    rules: Option<Res<'_, BlockContainers>>,
    blocks: Option<Res<'_, Blocks>>,
    screens: Res<'_, PackScreens>,
    mut kept: ResMut<'_, ContainerBlocks>,
    mut holds: ResMut<'_, EditHolds>,
) {
    let (Some(rules), Some(blocks)) = (rules, blocks) else {
        return;
    };
    if !(rules.is_changed() || blocks.is_changed() || screens.is_changed()) {
        return;
    }
    kept.0 = blocks
        .ids()
        .filter_map(|id| {
            let name = blocks.type_name(blocks.block_type(id)?)?;
            let screen = rules.0.get(name)?;
            let number = screens.defs.iter().position(|(known, _)| known == screen)?;
            Some((id, u16::try_from(number).ok()?))
        })
        .collect();
    holds.blocks = kept.0.keys().copied().collect();
}

/// Takes what the frame's edits asked and used, moves each read on, forgets some cells whose
/// chunk left, then opens the screens that waited and closes those that may not stay.
pub(crate) fn serve_containers(
    mut containers: ResMut<'_, Containers>,
    mut holds: ResMut<'_, EditHolds>,
    mut players: Query<'_, '_, (&mut ScreenSession, &SimPos, Option<&BodyState>)>,
    kept: Res<'_, ContainerBlocks>,
    world: Option<Res<'_, VoxelWorld>>,
    bodies: Option<Res<'_, Bodies>>,
    loads: Option<Res<'_, WorldLoads>>,
) {
    let holds = &mut *holds;
    for cell in holds.wanted.drain(..) {
        containers.want(cell);
    }
    for (player, cell) in holds.used.drain(..) {
        if let Ok((mut session, ..)) = players.get_mut(player) {
            session.set_opening(Some(cell));
            containers.want(cell);
        }
    }
    let (Some(world), Some(bodies)) = (world, bodies) else {
        return;
    };
    containers.prune(&world, holds);
    containers.read(loads.as_deref(), holds);
    for (mut session, at, body) in &mut players {
        let (open, opening) = (session.container(), session.opening());
        if open.is_none() && opening.is_none() {
            continue;
        }
        let motion = bodies.of(body);
        let screen_of = |cell| {
            world
                .cell(cell)
                .and_then(|held| kept.0.get(&held.first))
                .copied()
        };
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

/// Tells each player what changed in the container it has open: the whole of it at first, then
/// the slots that differ. After the screens, whose opening comes first.
pub(super) fn send_containers(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &ScreenSession,
            &ControlledBy,
            Option<&mut ContainerTold>,
        ),
    >,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&ChunkStream>)>,
    containers: Res<'_, Containers>,
    screens: Res<'_, PackScreens>,
    items: Option<Res<'_, Items>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(items) = items else {
        return;
    };
    for (player, session, controlled, told) in &mut players {
        let Some((number, cell)) = session.container() else {
            continue;
        };
        let (Some(inventory), Some((_, screen))) = (
            containers.get(cell),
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
        let slots = screen.slots_of(SlotHolder::Block);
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
        for message in messages(container, revision, whole, &changes) {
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
