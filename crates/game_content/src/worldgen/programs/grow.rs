//! The grower (forests stage G1, ADR 0015 amendment of 2026-12-21): grows a structure of
//! branching cells by signals, as Dynamic Trees' growth does, seeded and in integers only, so
//! one kit and one seed always give one program, byte for byte.
//!
//! Each signal starts at the origin with the kit's `energy`. At each cell it either follows
//! one of the cell's children (spending one energy) or grows a new cell beside it and stops,
//! the choice drawn by weights from a counter-based hash of (seed, signal, step): following a
//! child weighs `follow` plus that direction's growth weight, a new cell `up` upward or `side`
//! sideways (never downward), a fork (a new cell beside a cell that has one) `fork`
//! sixteenths of that. A new cell keeps the topology invariant (it touches no cell but
//! its parent), stays within `height` cells above the origin and `reach` cells from its
//! column (with `narrow`, a cone: the reach shrinks to none at the top), and grows sideways
//! only from `lowest_side` cells up. A signal out of energy, or
//! with nothing to choose, stops; a cell where nothing can grow and every child is dead is
//! dead, never followed again. The kit is the tool's data (the survival pack's growth
//! settings live under `tools/`), never the game's: only the programs it writes ship.

use serde::Deserialize;

use super::ProgramCell;

/// How one structure grows (all integers; weights relative to each other).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrowthKit {
    /// The signals sent from the origin: at most one new cell each.
    pub signals: u16,
    /// The most steps one signal walks along existing cells before it stops.
    pub energy: u8,
    /// The weight of growing a new cell upward.
    pub up: u16,
    /// The weight of growing a new cell sideways.
    pub side: u16,
    /// The weight added to a direction's growth weight for following an existing child.
    pub follow: u16,
    /// A new cell beside a cell that already has one (a fork) weighs this many sixteenths of
    /// its direction's weight: below 16, limbs lengthen at their tips more than they fork.
    pub fork: u16,
    /// The lowest height (cells above the origin) a cell grows sideways from.
    pub lowest_side: u8,
    /// The farthest a cell may lie from the origin's column, on x and on z.
    pub reach: u8,
    /// The highest a cell may lie above the origin.
    pub height: u8,
    /// A cone (forests stage F3): the reach allowed shrinks with height, from `reach` at
    /// `lowest_side` to 0 at `height` (integers, rounded down). Left out: a column of `reach`.
    #[serde(default)]
    pub narrow: bool,
}

/// The five directions a cell grows in (never down), the vertical first.
const GROWTH: [[i16; 3]; 5] = [[0, 1, 0], [-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]];

/// The cells `kit` grows from `seed`, the origin first, each after its parent.
#[must_use]
pub fn grow_program(kit: &GrowthKit, seed: u64) -> Vec<ProgramCell> {
    let mut cells = vec![ProgramCell {
        pos: [0; 3],
        parent: None,
    }];
    let mut children: Vec<Vec<u16>> = vec![Vec::new()];
    let mut taken = std::collections::BTreeSet::from([[0i16; 3]]);
    // A cell where a signal found nothing to do, all its children dead too: never followed
    // again, so later signals grow elsewhere (a stuck leading tip does not waste them).
    let mut dead = vec![false];
    for signal in 0..kit.signals {
        let mut current: u16 = 0;
        let mut energy = kit.energy;
        for step in 0u32.. {
            let Some(here) = cells.get(usize::from(current)).map(|cell| cell.pos) else {
                break;
            };
            // (weight, what choosing it does): follow a child, or grow toward a direction.
            let mut choices: Vec<(u64, Choice)> = Vec::new();
            for &child in children.get(usize::from(current)).into_iter().flatten() {
                let Some(to) = cells.get(usize::from(child)).map(|cell| cell.pos) else {
                    continue;
                };
                let weight = u64::from(kit.follow) + u64::from(growth_weight(kit, here, to));
                let alive = !dead.get(usize::from(child)).copied().unwrap_or(true);
                if energy > 0 && weight > 0 && alive {
                    choices.push((weight, Choice::Follow(child)));
                }
            }
            let forks = children
                .get(usize::from(current))
                .is_some_and(|list| !list.is_empty());
            for offset in GROWTH {
                let to = [
                    here[0] + offset[0],
                    here[1] + offset[1],
                    here[2] + offset[2],
                ];
                let mut weight = u64::from(growth_weight(kit, here, to));
                if forks {
                    weight = weight * u64::from(kit.fork) / 16;
                }
                if weight > 0 && may_grow(kit, &taken, here, to) {
                    choices.push((weight, Choice::Grow(to)));
                }
            }
            let total: u64 = choices.iter().map(|(weight, _)| weight).sum();
            if total == 0 {
                // Dead when nothing can grow here and every child is dead (an energy shortage
                // is not death: a fresher signal may still pass).
                let nothing_left = choices.is_empty()
                    && children
                        .get(usize::from(current))
                        .into_iter()
                        .flatten()
                        .all(|&child| dead.get(usize::from(child)).copied().unwrap_or(true));
                if nothing_left && let Some(slot) = dead.get_mut(usize::from(current)) {
                    *slot = true;
                }
                break;
            }
            let mut draw = hash(seed, u64::from(signal), u64::from(step)) % total;
            let Some(choice) = choices.iter().find_map(|(weight, choice)| {
                if draw < *weight {
                    Some(*choice)
                } else {
                    draw -= weight;
                    None
                }
            }) else {
                break;
            };
            match choice {
                Choice::Follow(child) => {
                    current = child;
                    energy = energy.saturating_sub(1);
                }
                Choice::Grow(to) => {
                    let Ok(index) = u16::try_from(cells.len()) else {
                        break;
                    };
                    if usize::from(index) >= super::MAX_PROGRAM_CELLS {
                        break;
                    }
                    cells.push(ProgramCell {
                        pos: to,
                        parent: Some(current),
                    });
                    children.push(Vec::new());
                    dead.push(false);
                    if let Some(list) = children.get_mut(usize::from(current)) {
                        list.push(index);
                    }
                    taken.insert(to);
                    break;
                }
            }
        }
    }
    cells
}

#[derive(Clone, Copy)]
enum Choice {
    Follow(u16),
    Grow([i16; 3]),
}

/// The kit's weight for the direction from `from` to `to`: `up` upward, `side` sideways (none
/// below `lowest_side`), none downward.
fn growth_weight(kit: &GrowthKit, from: [i16; 3], to: [i16; 3]) -> u16 {
    if to[1] > from[1] {
        kit.up
    } else if to[1] < from[1] || from[1] < i16::from(kit.lowest_side) {
        0
    } else {
        kit.side
    }
}

/// Whether a new cell may grow at `to` from `from`: free, within the kit's height and reach,
/// and touching no cell but `from` (the topology invariant).
fn may_grow(
    kit: &GrowthKit,
    taken: &std::collections::BTreeSet<[i16; 3]>,
    from: [i16; 3],
    to: [i16; 3],
) -> bool {
    let mut reach = i16::from(kit.reach);
    if kit.narrow {
        let span = (i16::from(kit.height) - i16::from(kit.lowest_side)).max(1);
        let left = (i16::from(kit.height) - to[1]).clamp(0, span);
        reach = reach * left / span;
    }
    if taken.contains(&to)
        || to[1] > i16::from(kit.height)
        || to[0].abs() > reach
        || to[2].abs() > reach
    {
        return false;
    }
    super::STEPS.iter().all(|(_, offset)| {
        let next = [to[0] + offset[0], to[1] + offset[1], to[2] + offset[2]];
        next == from || !taken.contains(&next)
    })
}

/// A counter-based hash of (seed, signal, step): SplitMix64's finaliser over their mix.
fn hash(seed: u64, signal: u64, step: u64) -> u64 {
    let mut z = seed
        ^ signal.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ step.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests;
