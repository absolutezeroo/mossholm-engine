//! What scripts hear of blocks that changed: the script a block type names (`script(id: ..)`)
//! is told of each change of its blocks and of each change beside them, and of the signals that
//! reach them. A block that moves is heard going from one cell and coming to another: it keeps
//! nothing, so nothing tells the two apart. What changed while its chunk was away, or in a
//! chunk that was not loaded, is not told: a script reads the cell to be sure.

use bevy::log::warn_once;
use game_script::{
    BlocksChangedEvent, BlocksItemRestedEvent, BlocksMatchedEvent, BlocksNeighborChangedEvent,
    BlocksSignalledEvent, Event, NetworksChangedEvent,
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, Cell, Face};

use super::run::place_of;
use super::world::place_in_block;
use super::{Happened, Heard};
use crate::edit::{Built, CellChanged, Reached};
use crate::mechanisms::BlockScripts;
use crate::mechanisms::networks::ChangedNetwork;

/// The script the type of `block` names, with the block's name.
fn named<'a>(
    blocks: &'a Blocks,
    scripted: &'a BlockScripts,
    block: BlockId,
) -> Option<(&'a str, &'a str)> {
    let name = blocks.name(block)?;
    let kind = name.split_once('[').map_or(name, |(kind, _)| kind);
    let named = scripted.0.get(kind)?;
    Some((&named.script, name))
}

/// The stacks on scripted blocks told of at once at most.
const MOST_HEARD: usize = 64;

/// Tells of the stacks that came to rest, each to the block whose cell it is in, else to the one under.
pub(super) fn rested(
    heard: &mut Heard,
    blocks: &Blocks,
    world: &VoxelWorld,
    scripted: &BlockScripts,
    rested: Vec<(u32, BlockPos, String, u16)>,
) {
    let told = rested.into_iter().filter_map(|(id, cell, item, count)| {
        let under = BlockPos::new(cell.x, cell.y.saturating_sub(1), cell.z);
        let (at, script, name) = [cell, under].into_iter().find_map(|at| {
            let (script, name) = named(blocks, scripted, world.block(at)?)?;
            Some((at, script, name))
        })?;
        let event = Event::BlocksItemRested(BlocksItemRestedEvent {
            at: place_of(world, at),
            block: name.to_owned(),
            id,
            item,
            count: count.into(),
        });
        Some((script.to_owned(), event))
    });
    for (number, (script, event)) in told.enumerate() {
        if number == MOST_HEARD {
            warn_once!("more stacks come to rest at once on scripted blocks than scripts hear of");
            break;
        }
        heard.0.push(Happened::Told(script, event));
    }
}

/// The blocks of a cell: one, or two halves.
fn held(cell: Cell) -> impl Iterator<Item = BlockId> {
    [Some(cell.first), cell.is_mixed().then_some(cell.second)]
        .into_iter()
        .flatten()
}

/// The block of `cell` that `script` hears of, `other` being what the cell was or became: of
/// its own blocks there, one that is not in `other`, else any; with none, the first block.
fn own(
    blocks: &Blocks,
    scripted: &BlockScripts,
    (cell, other): (Cell, Cell),
    script: &str,
) -> BlockId {
    let its =
        |block: &BlockId| named(blocks, scripted, *block).is_some_and(|(named, _)| named == script);
    let came = held(cell).filter(its).find(|&block| !holds(other, block));
    came.or_else(|| held(cell).find(its)).unwrap_or(cell.first)
}

fn holds(cell: Cell, block: BlockId) -> bool {
    held(cell).any(|held| held == block)
}

/// Tells of `changed`, in the order made: each change to the scripts of what was and is there,
/// then to those of the blocks beside it.
pub(super) fn changes(
    heard: &mut Heard,
    blocks: &Blocks,
    world: &VoxelWorld,
    scripted: &BlockScripts,
    changed: &[CellChanged],
) {
    if scripted.0.is_empty() {
        return;
    }
    for &CellChanged {
        pos,
        was,
        now,
        revision,
        quiet,
        unnetworked: _,
    } in changed
    {
        if quiet {
            continue;
        }
        let mut told: Vec<&str> = Vec::new();
        for (script, _) in held(was)
            .chain(held(now))
            .filter_map(|block| named(blocks, scripted, block))
        {
            if told.contains(&script) {
                continue;
            }
            told.push(script);
            let before = own(blocks, scripted, (was, now), script);
            let after = own(blocks, scripted, (now, was), script);
            let (Some(was), Some(block)) = (blocks.name(before), blocks.name(after)) else {
                continue;
            };
            // Filed under the block that is the script's: the one that came, else the one
            // that went.
            let is_its = named(blocks, scripted, after).is_some_and(|(named, _)| named == script);
            let filed = if is_its { after } else { before };
            let (origin, part) = place_in_block(blocks, filed, pos);
            let event = Event::BlocksChanged(BlocksChangedEvent {
                at: place_of(world, pos),
                origin: place_of(world, origin),
                part: part.into(),
                was: was.to_owned(),
                block: block.to_owned(),
                revision: revision.0,
            });
            heard.0.push(Happened::Told(script.to_owned(), event));
        }
        beside(heard, blocks, world, scripted, (pos, was, now));
    }
}

/// Tells the scripts of the blocks against the faces of `pos`, which held `was` and holds
/// `now`: of the block that came there, else of the first.
fn beside(
    heard: &mut Heard,
    blocks: &Blocks,
    world: &VoxelWorld,
    scripted: &BlockScripts,
    (pos, was, now): (BlockPos, Cell, Cell),
) {
    let came = held(now).find(|&block| !holds(was, block));
    let Some(there) = blocks.name(came.unwrap_or(now.first)) else {
        return;
    };
    for face in Face::ALL {
        let at = face.neighbor(pos);
        let Some(cell) = world.cell(at) else {
            continue;
        };
        for id in held(cell) {
            let Some((script, block)) = named(blocks, scripted, id) else {
                continue;
            };
            let (origin, part) = place_in_block(blocks, id, at);
            let event = Event::BlocksNeighborChanged(BlocksNeighborChangedEvent {
                at: place_of(world, at),
                origin: place_of(world, origin),
                part: part.into(),
                block: block.to_owned(),
                beside: place_of(world, pos),
                there: there.to_owned(),
            });
            heard.0.push(Happened::Told(script.to_owned(), event));
        }
    }
}

/// Tells of the cores whose structure came or went.
pub(super) fn structures(
    heard: &mut Heard,
    blocks: &Blocks,
    world: &VoxelWorld,
    scripted: &BlockScripts,
    built: Vec<Built>,
) {
    for built in built {
        let Some((script, name)) = named(blocks, scripted, built.block) else {
            continue;
        };
        let Some(was) = blocks.name(built.was) else {
            continue;
        };
        let (origin, part) = place_in_block(blocks, built.block, built.pos);
        let (turns, mirrored) = built.stands.unwrap_or_default();
        let event = Event::BlocksMatched(BlocksMatchedEvent {
            at: place_of(world, built.pos),
            origin: place_of(world, origin),
            part: part.into(),
            block: name.to_owned(),
            was: was.to_owned(),
            revision: built.revision.0,
            stands: built.stands.is_some(),
            turns: turns.into(),
            mirrored,
        });
        heard.0.push(Happened::Told(script.to_owned(), event));
    }
}

/// Tells of the blocks a signal changed, with what each became.
pub(super) fn signals(
    heard: &mut Heard,
    blocks: &Blocks,
    world: &VoxelWorld,
    scripted: &BlockScripts,
    reached: Vec<Reached>,
) {
    for reached in reached {
        let Some((script, name)) = named(blocks, scripted, reached.block) else {
            continue;
        };
        let Some(was) = blocks.name(reached.was) else {
            continue;
        };
        let (origin, part) = place_in_block(blocks, reached.block, reached.pos);
        let event = Event::BlocksSignalled(BlocksSignalledEvent {
            at: place_of(world, reached.pos),
            origin: place_of(world, origin),
            part: part.into(),
            block: name.to_owned(),
            was: was.to_owned(),
            revision: reached.revision.0,
            strength: reached.signal.strength.into(),
            came: reached.signal.came,
        });
        heard.0.push(Happened::Told(script.to_owned(), event));
    }
}

/// Tells of the networks that changed: each to the scripts of its blocks, once each, with the
/// first cell of theirs in it.
pub(super) fn networks(
    heard: &mut Heard,
    blocks: &Blocks,
    world: &VoxelWorld,
    scripted: &BlockScripts,
    changed: Vec<ChangedNetwork>,
) {
    for ChangedNetwork {
        network,
        kind,
        mut cells,
    } in changed
    {
        cells.sort_unstable();
        let mut told: Vec<&str> = Vec::new();
        for pos in cells {
            let found = world.block(pos);
            let Some((script, _)) = found.and_then(|id| named(blocks, scripted, id)) else {
                continue;
            };
            if told.contains(&script) {
                continue;
            }
            told.push(script);
            let event = Event::NetworksChanged(NetworksChangedEvent {
                kind: kind.clone(),
                network,
                at: place_of(world, pos),
            });
            heard.0.push(Happened::Told(script.to_owned(), event));
        }
    }
}

#[cfg(test)]
mod tests;
