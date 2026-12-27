//! What scripts hear of blocks that changed: the script a block type names (`script(id: ..)`)
//! is told of each change of its blocks and of each change beside them, and of the signals that
//! reach them. A block that moves is heard going from one cell and coming to another: it keeps
//! nothing, so nothing tells the two apart. What changed while its chunk was away, or in a
//! chunk that was not loaded, is not told: a script reads the cell to be sure.

use game_script::{
    BlocksChangedEvent, BlocksNeighborChangedEvent, BlocksSignalledEvent, Event, Pos,
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, Cell, Face};

use super::{Happened, Heard};
use crate::edit::CellChanged;
use crate::mechanisms::BlockScripts;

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

fn script_pos(pos: BlockPos) -> Pos {
    Pos {
        x: pos.x,
        y: pos.y,
        z: pos.z,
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
) -> Option<String> {
    let its =
        |block: &BlockId| named(blocks, scripted, *block).is_some_and(|(named, _)| named == script);
    let came = held(cell).filter(its).find(|&block| !holds(other, block));
    let block = came.or_else(|| held(cell).find(its)).unwrap_or(cell.first);
    blocks.name(block).map(str::to_owned)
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
    for &CellChanged { pos, was, now } in changed {
        let mut told: Vec<&str> = Vec::new();
        for (script, _) in held(was)
            .chain(held(now))
            .filter_map(|block| named(blocks, scripted, block))
        {
            if told.contains(&script) {
                continue;
            }
            told.push(script);
            let (Some(was), Some(block)) = (
                own(blocks, scripted, (was, now), script),
                own(blocks, scripted, (now, was), script),
            ) else {
                continue;
            };
            let at = script_pos(pos);
            let event = Event::BlocksChanged(BlocksChangedEvent { at, was, block });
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
        for (script, block) in held(cell).filter_map(|block| named(blocks, scripted, block)) {
            let event = Event::BlocksNeighborChanged(BlocksNeighborChangedEvent {
                at: script_pos(at),
                block: block.to_owned(),
                beside: script_pos(pos),
                there: there.to_owned(),
            });
            heard.0.push(Happened::Told(script.to_owned(), event));
        }
    }
}

/// Tells of the blocks a signal changed, with what each became.
pub(super) fn signals(
    heard: &mut Heard,
    blocks: &Blocks,
    scripted: &BlockScripts,
    reached: Vec<(BlockPos, BlockId)>,
) {
    for (cell, block) in reached {
        let Some((script, block)) = named(blocks, scripted, block) else {
            continue;
        };
        let at = script_pos(cell);
        let block = block.to_owned();
        let event = Event::BlocksSignalled(BlocksSignalledEvent { at, block });
        heard.0.push(Happened::Told(script.to_owned(), event));
    }
}

#[cfg(test)]
mod tests;
