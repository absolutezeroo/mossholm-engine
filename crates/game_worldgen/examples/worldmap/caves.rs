//! What `--entrances` says after its list: the mouths the edge cuts, and the caves a body can walk from
//! them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos};
use game_worldgen::{Generated, WorldGenerator};

use super::mouths::Mouth;

/// Cells a body stands in that one walk looks at, at most.
const BUDGET: usize = 6000;
/// A cave is worth the name from so many blocks under its mouth.
const DEEP: i32 = 20;
/// How far under the land's top the first place to stand in a mouth is looked for.
const DOOR: i32 = 48;

/// What a body finds from a mouth.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Walk {
    /// Blocks from where it came in down to the lowest place it stood.
    deepest: i32,
    /// The cells it stood in.
    cells: usize,
    /// Whether it can come back from the lowest one.
    returns: bool,
    /// `false` when the budget ended it, and not the cave.
    ended: bool,
    /// The blocks beside, under and over it, each counted once.
    seen: BTreeMap<BlockId, usize>,
}

/// What a cell is for a body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cell {
    Free,
    /// It would have to swim.
    Fluid,
    Full(BlockId),
}

/// The cells a body of 2 blocks can go to from `at`, its feet: to a side, up a block, or down three at
/// most.
fn steps(at: BlockPos, land: &mut impl FnMut(BlockPos) -> Cell) -> Vec<BlockPos> {
    let up = |pos: BlockPos, by: i32| BlockPos::new(pos.x, pos.y + by, pos.z);
    let mut free = |pos: BlockPos| land(pos) == Cell::Free;
    let can_climb = free(up(at, 2));
    let mut found = Vec::new();
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let to = BlockPos::new(at.x + dx, at.y, at.z + dz);
        if !free(up(to, 1)) {
            continue;
        }
        if !free(to) {
            if can_climb && free(up(to, 2)) {
                found.push(up(to, 1));
            }
            continue;
        }
        // Down to the first floor.
        found.extend(
            (0..=3)
                .map(|by| up(to, -by))
                .find(|&pos| !free(up(pos, -1))),
        );
    }
    // A fluid carries no one.
    found.retain(|&pos| matches!(land(up(pos, -1)), Cell::Full(_)));
    found
}

/// Every place a body goes to from `from`, in the order it finds them, up to `budget`, and whether that
/// was all. It ends at `until`.
fn reached(
    from: BlockPos,
    budget: usize,
    until: Option<BlockPos>,
    land: &mut impl FnMut(BlockPos) -> Cell,
) -> (Vec<BlockPos>, bool) {
    let mut known = BTreeSet::from([(from.x, from.y, from.z)]);
    let mut waiting = VecDeque::from([from]);
    let mut stood = Vec::new();
    while let Some(at) = waiting.pop_front() {
        if stood.len() == budget {
            return (stood, false);
        }
        stood.push(at);
        if until == Some(at) {
            break;
        }
        let next = steps(at, land);
        waiting.extend(
            next.into_iter()
                .filter(|to| known.insert((to.x, to.y, to.z))),
        );
    }
    (stood, true)
}

/// The walk of a body that comes in at `from`.
fn walk(from: BlockPos, budget: usize, land: &mut impl FnMut(BlockPos) -> Cell) -> Walk {
    let (stood, ended) = reached(from, budget, None, land);
    let mut beside = BTreeSet::new();
    let mut seen: BTreeMap<BlockId, usize> = BTreeMap::new();
    for at in &stood {
        let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        let sides = sides
            .into_iter()
            .flat_map(|(dx, dz)| [(dx, 0, dz), (dx, 1, dz)]);
        for (dx, dy, dz) in sides.chain([(0, -1, 0), (0, 2, 0)]) {
            let (x, y, z) = (at.x + dx, at.y + dy, at.z + dz);
            if let Cell::Full(block) = land(BlockPos::new(x, y, z))
                && beside.insert((x, y, z))
            {
                *seen.entry(block).or_default() += 1;
            }
        }
    }
    let lowest = stood.iter().min_by_key(|at| at.y).copied().unwrap_or(from);
    let (back, _) = reached(lowest, budget, Some(from), land);
    Walk {
        deepest: from.y - lowest.y,
        cells: stood.len(),
        returns: back.last() == Some(&from),
        ended,
        seen,
    }
}

/// The lines after the list of the entrances: how many of the `mouths` the edge cuts, and what a body
/// finds in them. `sought`: the blocks worth a walk.
pub(super) fn walked(
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    sought: &[BlockId],
    mouths: &[Mouth],
) -> String {
    let mut walks = Vec::new();
    for mouth in mouths {
        let mut chunks: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
        let mut land = |pos: BlockPos| {
            let (chunk, local) = pos.split();
            let held = chunks
                .entry(chunk)
                .or_insert_with(|| generator.generate(chunk));
            let block = held.blocks.get(local);
            let fluid = held.fluids.as_ref().map(|fluids| fluids.get(local));
            if !registry.collision(block).is_empty() {
                Cell::Full(block)
            } else if fluid.is_some_and(|fluid| fluid != BlockId::AIR) {
                Cell::Fluid
            } else {
                Cell::Free
            }
        };
        let (x, z) = mouth.at;
        let top = generator.column(x, z).height + 1;
        let door = (top - DOOR..=top)
            .rev()
            .map(|y| BlockPos::new(x, y, z))
            .find(|at| {
                let mut is = |by: i32| land(BlockPos::new(at.x, at.y + by, at.z));
                is(0) == Cell::Free && is(1) == Cell::Free && matches!(is(-1), Cell::Full(_))
            });
        // No place to stand in its middle: a hole one falls in.
        walks.push(
            door.map(|from| walk(from, BUDGET, &mut land))
                .unwrap_or_default(),
        );
    }
    lines(mouths, &walks, sought)
}

fn lines(mouths: &[Mouth], walks: &[Walk], sought: &[BlockId]) -> String {
    let deep = || walks.iter().filter(|walk| walk.deepest >= DEEP);
    let cells: usize = walks.iter().map(|walk| walk.cells).sum();
    let found = walks.iter().flat_map(|walk| &walk.seen);
    let found = found.filter(|(block, _)| sought.contains(block));
    let found: usize = found.map(|(_, count)| count).sum();
    let mut depths: Vec<i32> = walks.iter().map(|walk| walk.deepest).collect();
    depths.sort_unstable();
    format!(
        "{} go on past the edge, {} cells open in the middle one\n\
         {} lead {DEEP} blocks down or more, {} of them let one come back; {} walks were cut short\n\
         {} blocks down in the middle of them, {} at most\n\
         {cells} cells walked, {:.1} ores seen for each 100\n",
        mouths.iter().filter(|mouth| mouth.censored).count(),
        middle(mouths.iter().map(|mouth| mouth.cells).collect()),
        deep().count(),
        deep().filter(|walk| walk.returns).count(),
        walks.iter().filter(|walk| !walk.ended).count(),
        middle(depths.clone()),
        depths.last().copied().unwrap_or(0),
        100.0 * found as f64 / cells.max(1) as f64,
    )
}

/// The value in the middle of `all`, 0 for none.
fn middle<T: Ord + Copy + Default>(mut all: Vec<T>) -> T {
    all.sort_unstable();
    all.get(all.len() / 2).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROCK: BlockId = BlockId(1);
    const ORE: BlockId = BlockId(2);

    /// A cave one block wide, drawn from the side, its first row at `y = 0`, its first column at `x = 0`:
    /// `#` rock, `o` ore, `~` a fluid. All around it is rock.
    fn cave(rows: &'static [&'static str]) -> impl FnMut(BlockPos) -> Cell {
        move |pos: BlockPos| {
            let row = usize::try_from(-pos.y).ok().and_then(|y| rows.get(y));
            let cell = usize::try_from(pos.x).ok().zip(row);
            match cell
                .and_then(|(x, row)| row.chars().nth(x))
                .filter(|_| pos.z == 0)
            {
                Some('.') => Cell::Free,
                Some('~') => Cell::Fluid,
                Some('o') => Cell::Full(ORE),
                _ => Cell::Full(ROCK),
            }
        }
    }

    #[test]
    fn a_stair_is_walked_down_and_back() {
        let mut land = cave(&["..###", "...##", "#...#", "##..o", "###.#"]);
        let walk = walk(BlockPos::new(0, -1, 0), 100, &mut land);
        assert_eq!((walk.deepest, walk.cells), (3, 4));
        assert!(walk.returns && walk.ended);
        // Beside the body, once, whatever the number of places it is seen from.
        assert_eq!(walk.seen.get(&ORE), Some(&1));
    }

    #[test]
    fn a_shaft_lets_no_one_back() {
        let mut land = cave(&["..#", "..#", "#.#", "#.#"]);
        let walk = walk(BlockPos::new(0, -1, 0), 100, &mut land);
        assert_eq!((walk.deepest, walk.returns), (2, false));
        // Four blocks are too many to jump down.
        let mut land = cave(&["..#", "..#", "#.#", "#.#", "#.#", "#.#"]);
        let walk = super::walk(BlockPos::new(0, -1, 0), 100, &mut land);
        assert_eq!((walk.deepest, walk.cells), (0, 1));
    }

    #[test]
    fn a_body_does_not_swim_nor_crouch() {
        let mut land = cave(&[".....", ".~~..", "#####"]);
        assert_eq!(walk(BlockPos::new(0, -1, 0), 100, &mut land).cells, 1);
        let mut land = cave(&[".#...", ".....", "#####"]);
        assert_eq!(walk(BlockPos::new(0, -1, 0), 100, &mut land).cells, 1);
    }

    #[test]
    fn a_spent_budget_is_not_a_closed_cave() {
        let mut land = cave(&["......", "......"]);
        let from = BlockPos::new(0, -1, 0);
        let whole = walk(from, 6, &mut land);
        assert!(whole.ended && whole.cells == 6, "{whole:?}");
        let cut = walk(from, 3, &mut land);
        assert!(!cut.ended && cut.cells == 3, "{cut:?}");
    }
}
