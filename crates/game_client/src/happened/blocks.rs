//! What happened to blocks, from the cells the world's changes wrote ([`BlocksWritten`]).

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use game_sim::Blocks;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell};

use super::Happened;
use crate::coords::block_min;
use crate::terrain::fall::StructureFell;
use crate::terrain::light::BlocksWritten;
use crate::terrain::moving::passages::CellWritten;

/// The most blocks told in a frame: the nearest.
const MOST_BLOCKS: usize = 24;

/// What happened to a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlockDid {
    Broken,
    Placed,
    /// It is still there, in another state: it was in this one.
    Changed(BlockId),
    /// It came from elsewhere in the same frame: pushed, or fallen this many blocks.
    Moved {
        down: u16,
    },
}

/// A block something happened to: the one that is there now, or that was there when it is broken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlockHappened {
    pub pos: BlockPos,
    pub block: BlockId,
    pub did: BlockDid,
}

/// What `written` did to blocks. Those of `apart` are told otherwise.
fn changes(
    written: &[CellWritten],
    apart: &HashSet<BlockPos>,
    blocks: &BlockRegistry,
) -> Vec<BlockHappened> {
    // Each cell as it was first and as it is last.
    let mut order = Vec::new();
    let mut cells: HashMap<BlockPos, (Cell, Cell)> = HashMap::default();
    for one in written {
        let cell = cells.entry(one.pos).or_insert_with(|| {
            order.push(one.pos);
            (one.old, one.new)
        });
        cell.1 = one.new;
    }
    let mut found = Vec::new();
    // Where the blocks of each kind went from and came to.
    let mut gone: HashMap<u16, Vec<BlockPos>> = HashMap::default();
    let mut come: HashMap<u16, usize> = HashMap::default();
    for pos in order {
        let Some((old, new)) = cells.get(&pos) else {
            continue;
        };
        let types = |cell: Cell| -> Vec<(BlockId, u16)> {
            (cell.parts())
                .filter(|&part| part != BlockId::AIR)
                .filter_map(|part| Some((part, blocks.block_type(part)?.0)))
                .collect()
        };
        let (old, new) = (types(*old), types(*new));
        let has = |all: &[(BlockId, u16)], kind: u16| {
            let mut all = all.iter();
            all.find(|&&(_, other)| other == kind)
                .map(|&(part, _)| part)
        };
        for &(block, kind) in &old {
            if has(&new, kind).is_none() {
                gone.entry(kind).or_default().push(pos);
                let did = BlockDid::Broken;
                found.push((kind, BlockHappened { pos, block, did }));
            }
        }
        for &(block, kind) in &new {
            let did = match has(&old, kind) {
                None => {
                    *come.entry(kind).or_default() += 1;
                    BlockDid::Placed
                }
                Some(was) if was != block => BlockDid::Changed(was),
                Some(_) => continue,
            };
            found.push((kind, BlockHappened { pos, block, did }));
        }
    }
    // One that went elsewhere in the same frame was neither broken nor placed.
    let told = found.into_iter().filter_map(|(kind, mut one)| {
        let (Some(from), true) = (gone.get(&kind), come.contains_key(&kind)) else {
            return Some(one);
        };
        match one.did {
            BlockDid::Broken => return None,
            BlockDid::Placed => {
                let over = from
                    .iter()
                    .filter(|from| (from.x, from.z) == (one.pos.x, one.pos.z));
                let down = over.filter_map(|from| u16::try_from(from.y - one.pos.y).ok());
                one.did = BlockDid::Moved {
                    down: down.min().unwrap_or(0),
                };
            }
            BlockDid::Changed(_) | BlockDid::Moved { .. } => {}
        }
        Some(one)
    });
    told.filter(|one| !apart.contains(&one.pos)).collect()
}

pub(super) fn watch(
    mut written: ResMut<'_, BlocksWritten>,
    mut fell: MessageReader<'_, '_, StructureFell>,
    blocks: Res<'_, Blocks>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut happened: ResMut<'_, Happened>,
) {
    if !happened.blocks.is_empty() {
        happened.blocks.clear();
    }
    // Those of a structure are seen falling.
    let apart: HashSet<BlockPos> = (fell.read())
        .flat_map(|fall| fall.cells.iter().map(|(pos, _)| *pos))
        .collect();
    if written.is_empty() {
        return;
    }
    let written = written.take();
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let mut all = changes(&written, &apart, &blocks.0);
    let away = |pos: BlockPos| (block_min(pos) + Vec3::splat(0.5)).distance_squared(eye);
    if all.len() > MOST_BLOCKS {
        all.sort_by(|a, b| away(a.pos).total_cmp(&away(b.pos)));
        all.truncate(MOST_BLOCKS);
    }
    happened.blocks = all;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, OTHER, registry};

    fn wrote(x: i32, y: i32, old: BlockId, new: BlockId) -> CellWritten {
        CellWritten {
            pos: BlockPos::new(x, y, 0),
            old: Cell::single(old),
            new: Cell::single(new),
        }
    }

    fn told(written: &[CellWritten]) -> Vec<(i32, BlockId, BlockDid)> {
        changes(written, &HashSet::default(), &registry())
            .into_iter()
            .map(|one| (one.pos.x, one.block, one.did))
            .collect()
    }

    const AIR: BlockId = BlockId::AIR;

    #[test]
    fn a_block_that_goes_or_comes() {
        assert_eq!(
            told(&[wrote(0, 0, BLOCK, AIR), wrote(1, 0, AIR, OTHER)]),
            [(0, BLOCK, BlockDid::Broken), (1, OTHER, BlockDid::Placed)]
        );
        // One in the place of another.
        assert_eq!(
            told(&[wrote(0, 0, BLOCK, OTHER)]),
            [(0, BLOCK, BlockDid::Broken), (0, OTHER, BlockDid::Placed)]
        );
    }

    /// Written there and back in a frame (a prediction the server refused), it did not change; the
    /// blocks of a structure are told otherwise.
    #[test]
    fn what_did_not_go_is_not_told() {
        assert!(told(&[wrote(0, 0, BLOCK, AIR), wrote(0, 0, AIR, BLOCK)]).is_empty());
        let apart = HashSet::from_iter([BlockPos::new(0, 0, 0)]);
        assert!(changes(&[wrote(0, 0, BLOCK, AIR)], &apart, &registry()).is_empty());
    }

    #[test]
    fn one_that_is_elsewhere_was_pushed_or_fell() {
        let pushed = told(&[wrote(0, 0, BLOCK, AIR), wrote(1, 0, AIR, BLOCK)]);
        assert_eq!(pushed, [(1, BLOCK, BlockDid::Moved { down: 0 })]);
        let fell = told(&[wrote(0, 9, BLOCK, AIR), wrote(0, 2, AIR, BLOCK)]);
        assert_eq!(fell, [(0, BLOCK, BlockDid::Moved { down: 7 })]);
    }

    #[test]
    fn another_state_of_the_same_block_is_a_change() {
        let now = BlockId(FLUID.0 + 1);
        assert_eq!(
            told(&[wrote(0, 0, FLUID, now)]),
            [(0, now, BlockDid::Changed(FLUID))]
        );
    }
}
