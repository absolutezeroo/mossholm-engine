//! Fluid that goes down and yet never flows (`docs/specs/worldgen.md` step R3): from the level
//! each block column of a course stands at, what to write so that the server's flow finds
//! nothing left to do (INV-33).
//!
//! A course is flat fluid at whole heights, a source in every cell. Where a column stands beside
//! a higher one, the flow that would settle there is written at once: its **outflow** at the
//! higher surface, falling cells under it, and past a step of one block a **ramp** of thinner and
//! thinner flow over the lower sources. Three shapes keep it so:
//!
//! - a **bank** closes every side of a source that no course column takes;
//! - a **lip**: a column over a fall is one source on rock, or its sources would meet at depth;
//! - a **rock**: a column where enough sources meet to make one more. The fluid would creep on
//!   from there, one source after the other.
//!
//! Works on any field of levels, whatever its shape: nothing here knows where a course goes. A
//! column's answer depends on the levels at most [`MARGIN`] columns away, so two chunks agree
//! along their border.

use game_voxel::fluid::MAX_FLUID_LEVEL;

/// How far away, in block columns, a level may matter: a ramp's length (at most seven, less its
/// first cell), the fall it may touch, the outflow over that fall and the rock beside it.
pub(crate) const MARGIN: usize = 9;

/// The level of a block column outside every course.
pub(crate) const DRY: i32 = i32::MIN;

/// How a fluid spreads, as the server's flow reads it (`game_content::blocks::FluidSpreadRule`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Spread {
    /// Levels lost from a cell to the next, 1 to 7.
    pub(crate) drop_off: u8,
    /// How many sources beside a cell make it one, and whether it must stand on something.
    pub(crate) renewable: Option<(u8, bool)>,
    /// The longest ramp, in cells: 1 for steep steps.
    pub(crate) ramp: u8,
}

/// What to write in a block column.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Settled {
    /// Nothing: the land as it is.
    Land,
    /// The land, solid at least up to here.
    Bank(i32),
    /// Rock up to here, in the course.
    Rock(i32),
    Wet(Wet),
}

/// A block column of a course.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Wet {
    /// Its highest source.
    pub(crate) still: i32,
    /// Whether that source is alone, on rock.
    pub(crate) lip: bool,
    /// Its highest cell of fluid; over `still` it flows, and falls between the two.
    pub(crate) top: i32,
    /// The level of the cell at `top`, when over `still`.
    pub(crate) flow: u8,
}

/// What to write in each block column of a square of `side` by `side` (`x + side z`), from the
/// highest source of each (or [`DRY`]). Right for the columns at least [`MARGIN`] from its edges,
/// or all of them when nothing outside it is wet.
pub(crate) fn settle(levels: &[i32], side: usize, spread: &Spread) -> Vec<Settled> {
    let beside = |i: usize| neighbours(i, side);
    // The rocks, from the levels alone: they only take sources away, so once is enough.
    let rocks: Vec<i32> = levels
        .iter()
        .enumerate()
        .map(|(i, &level)| rock(level, beside(i).map(|n| at(levels, n)), spread))
        .collect();
    let still: Vec<i32> = levels
        .iter()
        .zip(&rocks)
        .map(|(&level, &rock)| if rock == DRY { level } else { DRY })
        .collect();
    let mut wet: Vec<Option<Wet>> = still
        .iter()
        .enumerate()
        .map(|(i, &level)| {
            let around = beside(i).map(|n| at(&still, n));
            (level != DRY).then(|| Wet {
                still: level,
                // A step of one block leaves no source of the upper side open at depth.
                lip: around.iter().any(|&n| n != DRY && n < level - 1),
                top: around.into_iter().fold(level, i32::max),
                flow: spread.drop_off,
            })
        })
        .collect();
    ramps(&mut wet, side, spread);
    (0..levels.len())
        .map(|i| {
            if let Some(wet) = wet.get(i).copied().flatten() {
                return Settled::Wet(wet);
            }
            let bank = beside(i)
                .map(|n| at(&still, n))
                .into_iter()
                .fold(DRY, i32::max);
            match (at(&rocks, Some(i)), bank) {
                (DRY, DRY) => Settled::Land,
                (DRY, bank) => Settled::Bank(bank),
                (rock, bank) => Settled::Rock(rock.max(bank)),
            }
        })
        .collect()
}

/// The west, east, north and south neighbours of column `i`, `None` outside the square.
fn neighbours(i: usize, side: usize) -> [Option<usize>; 4] {
    let (x, z) = (i % side, i / side);
    [
        (x > 0).then(|| i - 1),
        (x + 1 < side).then_some(i + 1),
        (z > 0).then(|| i - side),
        (z + 1 < side).then_some(i + side),
    ]
}

fn at(levels: &[i32], i: Option<usize>) -> i32 {
    i.and_then(|i| levels.get(i)).copied().unwrap_or(DRY)
}

/// How high a column at `level` must be rock, [`DRY`] if it need not: where the sources of enough
/// neighbours stand at one height over it, and that height could hold one more.
fn rock(level: i32, around: [i32; 4], spread: &Spread) -> i32 {
    let Some((sources, needs_support)) = spread.renewable.filter(|_| level != DRY) else {
        return DRY;
    };
    let higher = around.map(|n| if n > level { n } else { DRY });
    let renews = higher.iter().any(|&y| {
        // Over falling fluid nothing stands: only the cell right on the column's own source.
        let held = !needs_support || y == level + 1;
        let meeting = higher.iter().filter(|&&n| n == y).count();
        y != DRY && held && meeting >= usize::from(sources)
    });
    if renews {
        higher.into_iter().fold(DRY, i32::max)
    } else {
        DRY
    }
}

/// Lengthens the outflow of each step of one block over the lower sources, then gives each of
/// these cells the level its fullest neighbour implies, a fall's among them.
fn ramps(wet: &mut [Option<Wet>], side: usize, spread: &Spread) {
    let drop = spread.drop_off.max(1);
    let longest = spread.ramp.min(MAX_FLUID_LEVEL / drop);
    let step = |wet: &Wet| wet.top == wet.still + 1;
    let mut edge: Vec<usize> = (0..wet.len())
        .filter(|&i| wet.get(i).copied().flatten().is_some_and(|w| step(&w)))
        .collect();
    let mut added = Vec::new();
    for cells in 2..=longest {
        let mut next = Vec::new();
        for &i in &edge {
            let Some(from) = wet.get(i).copied().flatten() else {
                continue;
            };
            for n in neighbours(i, side).into_iter().flatten() {
                let Some(to) = wet.get_mut(n).and_then(Option::as_mut) else {
                    continue;
                };
                if to.still == from.still && to.top == to.still {
                    (to.top, to.flow) = (from.top, cells * drop);
                    next.push(n);
                }
            }
        }
        added.extend_from_slice(&next);
        edge = next;
    }
    // Levels only go down, each at most seven times.
    let mut moved = true;
    while moved {
        moved = false;
        for &i in &added {
            let Some(cell) = wet.get(i).copied().flatten() else {
                continue;
            };
            let fullest = neighbours(i, side)
                .into_iter()
                .filter_map(|n| level_at(wet.get(n?).copied().flatten()?, cell.top))
                .min();
            let implied = fullest.map_or(cell.flow, |fullest| fullest + drop);
            if implied < cell.flow
                && let Some(cell) = wet.get_mut(i).and_then(Option::as_mut)
            {
                cell.flow = implied;
                moved = true;
            }
        }
    }
}

/// How full column `wet` is at height `y`, 0 for a source or a fall; `None` without fluid there.
fn level_at(wet: Wet, y: i32) -> Option<u8> {
    if y <= wet.still || y < wet.top {
        Some(0)
    } else {
        (y == wet.top).then_some(wet.flow)
    }
}

#[cfg(test)]
mod tests;
