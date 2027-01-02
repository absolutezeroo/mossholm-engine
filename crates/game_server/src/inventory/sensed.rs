//! What the containers around the blocks that count them hold (`senses`, its `held` and `fullness`). Which of
//! these blocks have to count, and what they show for it, is `mechanisms::senses`'; here the stacks are gone
//! through, the item system alone knowing them.

use crate::realm::{RealmBlocks, Realms, Turns};
use std::sync::Arc;

use bevy::prelude::*;
use game_content::blocks::Counted;
use game_content::items::ItemRegistry;
use game_content::screens::SlotHolder;
use game_sim::{Items, VoxelWorld};
use game_voxel::BlockPos;

use super::containers::{ContainerBlocks, Containers};
use super::{Inventory, MoversLimits};
use crate::mechanisms::BlockUpdates;
use crate::mechanisms::senses::{Sensor, Tally};
use crate::screens::PackScreens;

/// What a whole stack counts for in how full a container is.
const WHOLE: u64 = 1 << 16;

/// Counts what the containers around the blocks that ask for it hold, as many blocks in a tick, all realms together, as moves are made
/// in one (`moves_per_tick`). They show it at the next tick.
pub(super) fn count_held(
    limits: Res<'_, MoversLimits>,
    mut realms: Realms<
        '_,
        '_,
        (
            Option<&'static RealmBlocks>,
            Option<&'static mut BlockUpdates>,
            &'static mut Containers,
        ),
    >,
    (kept, screens): (Res<'_, ContainerBlocks>, Res<'_, PackScreens>),
    items: Option<Res<'_, Items>>,
    mut turns: Local<'_, Turns>,
) {
    let Some(items) = items else {
        return;
    };
    let mut room = limits.moves_per_tick;
    for realm in turns.of(&realms) {
        let Some((Some(world), Some(mut updates), mut containers)) = realms.get_mut(realm) else {
            continue;
        };
        let senses = &mut updates.senses;
        let rules = Arc::clone(&senses.rules);
        while room > 0
            && let Some(pos) = senses.ask()
        {
            room -= 1;
            let Some(sensor) = senses.state(pos).and_then(|block| rules.sensor(block)) else {
                continue;
            };
            let slots_of = |cell: BlockPos| {
                let screen = kept.screen_of(world.cell(cell)?.first)?;
                let (_, screen) = screens.defs.get(screen)?;
                Some(screen.slots_of(SlotHolder::Block))
            };
            let tally = held_in(sensor, pos, world, slots_of, &items.0, &mut containers);
            senses.tallied(pos, tally);
        }
    }
}

/// What the containers in the box of `sensor`, at `pos`, hold; `slots_of` says how many slots the one of a cell
/// has, if one is there. One that is not read yet is asked for: `sensor` counts again once it is.
fn held_in(
    sensor: &Sensor,
    pos: BlockPos,
    world: &VoxelWorld,
    slots_of: impl Fn(BlockPos) -> Option<u16>,
    items: &ItemRegistry,
    containers: &mut Containers,
) -> Tally {
    let mut tally = Tally::of(0_u64, true);
    let mut whole = 0_u64;
    let (low, high) = sensor.cells(pos);
    for x in low.x..=high.x {
        for y in low.y..=high.y {
            for z in low.z..=high.z {
                let cell = BlockPos::new(x, y, z);
                if world.chunk(cell.chunk()).is_none() {
                    // Beyond the world nothing is held, and nothing ever will be.
                    tally.known &= !cell.is_in_world();
                    continue;
                }
                let Some(slots) = slots_of(cell) else {
                    continue;
                };
                whole = whole.saturating_add(u64::from(slots) * WHOLE);
                let Some(inventory) = containers.get(cell) else {
                    tally.known = false;
                    if !containers.is_unreadable(cell) {
                        containers.want(cell);
                    }
                    continue;
                };
                let held = if sensor.counts == Counted::Fullness {
                    shares(inventory, items)
                } else {
                    let taken = inventory
                        .iter()
                        .filter(|(_, held)| sensor.takes(&held.name));
                    taken.map(|(_, held)| u64::from(held.quantity.get())).sum()
                };
                tally.count = tally.count.saturating_add(held);
            }
        }
    }
    if sensor.counts == Counted::Fullness {
        tally.whole = Some(whole);
    }
    tally
}

/// How much of whole stacks `inventory` holds, [`WHOLE`] for each. One of a type the content lost fills its slot.
fn shares(inventory: &Inventory, items: &ItemRegistry) -> u64 {
    let shares = inventory.iter().map(|(_, held)| {
        let item = items.id_of(&held.name).and_then(|id| items.get(id));
        let most = item.map_or(1, |item| u64::from(item.max_stack.max(1)));
        (u64::from(held.quantity.get()) * WHOLE / most).min(WHOLE)
    });
    shares.sum()
}

#[cfg(test)]
mod tests;
