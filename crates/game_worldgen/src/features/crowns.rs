//! What the features show from above, for the far view: the highest cell of each program over each
//! block column around its anchor, drawn once, then looked up for one block column at a time
//! ([`Features::crown_over`]) with the estimate of that column alone.
//!
//! The same grids, hashes and choices as the generated features' ([`super::anchors`]), so nearly
//! all that stands in the far view stands there in the world too. What a lone column cannot tell is
//! left out: the ground, the biome, the climate and the groves are taken at the column as if they
//! were the anchor's (a crown may be cut at a grove's edge), the slope and the surface's dither are
//! not tested and features do not prune each other.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockId, BlockRegistry, Top, far::is_seen_from_afar};

use super::shapes::Within;
use super::{Anchor, Features, Kind, Placement, splitmix, unit};
use crate::column::Column;
use crate::hash;

/// Each program's crown, by kind, size class and program.
pub(super) struct Crowns(Box<[KindCrowns]>);

type KindCrowns = Box<[Box<[Crown]>]>;

/// One program seen from above, not turned.
pub(super) struct Crown {
    reach: i32,
    /// Per block column of the square of `2 reach + 1` around the anchor (`x` fastest), its
    /// highest cell, its height from the anchor's; [`BlockId::AIR`] where it has none.
    tops: Box<[Top]>,
}

impl Crown {
    /// Its highest cell over the block column `(dx, dz)` from its anchor, once turned `turns`
    /// quarter turns.
    pub(super) fn at(&self, dx: i32, dz: i32, turns: u8) -> Option<Top> {
        // Back by as many turns as `shapes::turned` made.
        let (x, z) = match turns % 4 {
            0 => (dx, dz),
            1 => (-dz, dx),
            2 => (-dx, -dz),
            _ => (dz, -dx),
        };
        let top = *self.tops.get(index(self.reach, x, z)?)?;
        (top.block != BlockId::AIR).then_some(top)
    }
}

/// The place of block column `(x, z)` in a square of `2 reach + 1`, `None` outside it.
fn index(reach: i32, x: i32, z: i32) -> Option<usize> {
    let inside = |v: i32| (-reach..=reach).contains(&v);
    let side = 2 * reach + 1;
    (inside(x) && inside(z)).then(|| (x + reach + side * (z + reach)) as usize)
}

/// By biome index, the placements the far view shows there: all those on land, and in a sea only
/// those of a kind that stands above it (the others stay under its surface).
pub(super) fn shown(placements: &[Placement], kinds: &[Kind], biomes: usize) -> Box<[Box<[u16]>]> {
    let shows = |placement: &Placement| {
        let lifted = |&(kind, ..): &(u16, u32, _)| {
            kinds
                .get(usize::from(kind))
                .is_some_and(|kind| kind.lift > 0)
        };
        !placement.under || placement.kinds.iter().any(lifted)
    };
    (0..biomes)
        .map(|biome| {
            placements
                .iter()
                .enumerate()
                .filter(|(_, placement)| placement.biomes.get(biome) == Some(&true))
                .filter(|(_, placement)| shows(placement))
                // At most 64 (validated).
                .filter_map(|(i, _)| u16::try_from(i).ok())
                .collect()
        })
        .collect()
}

/// What the far view shows in place of a block of `kinds`, by that block: for a stem cell thinner
/// than its cell, the cover of its kind. A sample is drawn as a full block, and the end of a thin
/// stem as large as one would be a pale square on every top.
pub(super) fn shown_as(kinds: &[Kind]) -> BTreeMap<BlockId, BlockId> {
    let mut shown = BTreeMap::new();
    for kind in kinds {
        let Some(cover) = &kind.cover else { continue };
        for stem in kind.stem.iter().filter(|stem| !stem.blocks_sky) {
            // The first kind's, should two share a stem.
            shown.entry(stem.block).or_insert(cover.part.block);
        }
    }
    shown
}

/// The blocks of `kinds` the far view leaves out ([`is_seen_from_afar`]).
pub(super) fn unseen(kinds: &[Kind], registry: &BlockRegistry) -> BTreeSet<BlockId> {
    kinds
        .iter()
        .flat_map(|kind| {
            let cover = kind.cover.iter().map(|cover| cover.part.block);
            kind.stem.iter().map(|stem| stem.block).chain(cover)
        })
        .filter(|&block| !is_seen_from_afar(registry, block))
        .collect()
}

impl Features {
    /// What the far view shows of `block`, the highest over a sample ([`shown_as`]).
    pub(crate) fn as_shown(&self, block: BlockId) -> BlockId {
        self.shown_as.get(&block).copied().unwrap_or(block)
    }

    /// Every program's crown, drawn by the first that asks: a memo of the settings alone.
    fn crowns(&self) -> &Crowns {
        self.crowns.get_or_init(|| {
            let of_kind = |(kind, resolved): (usize, &Kind)| -> KindCrowns {
                resolved
                    .classes
                    .iter()
                    .enumerate()
                    .map(|(class, programs)| {
                        (0..programs.len())
                            .map(|program| self.crown(kind, class, program))
                            .collect()
                    })
                    .collect()
            };
            Crowns(self.kinds.iter().enumerate().map(of_kind).collect())
        })
    }

    /// The crown of one program, drawn alone as the world draws a feature.
    pub(super) fn crown(&self, kind: usize, class: usize, program: usize) -> Crown {
        let reach = self.kinds.get(kind).map_or(0, |kind| kind.reach);
        let side = 2 * reach + 1;
        let mut tops = vec![Top::EMPTY; (side * side) as usize];
        // Indices of lists shorter than their types (validated).
        let anchor = Anchor {
            x: 0,
            y: 0,
            z: 0,
            kind: kind as u16,
            class: class as u8,
            program: program as u16,
            turns: 0,
            reach,
            hash: 0,
        };
        if let Some(shape) = self.shape(&anchor, &self.program_cells(&anchor), |_| None) {
            // The stem comes first: it keeps a cell it shares with the cover.
            self.cells(&shape, Within::ALL, |x, y, z, _, _, block| {
                if !self.unseen.contains(&block)
                    && let Some(top) = index(reach, x, z).and_then(|i| tops.get_mut(i))
                    && (top.block == BlockId::AIR || y > i32::from(top.height))
                    && let Ok(height) = i16::try_from(y)
                {
                    *top = Top {
                        height,
                        block: self.as_shown(block),
                    };
                }
            });
        }
        Crown {
            reach,
            tops: tops.into_boxed_slice(),
        }
    }

    /// Whether [`Self::crown_over`] may find anything over a column of `biome`.
    pub(crate) fn show_in(&self, biome: crate::biome::Biome) -> bool {
        let shown = self.shown.get(usize::from(biome.0));
        shown.is_some_and(|shown| !shown.is_empty())
    }

    /// The highest cell of a feature over block column `at`, and its block there, from an
    /// estimate of `column` (on no course) and the block `ground` on its top. Calls `count` for
    /// each cell of a placement's grid read.
    pub(crate) fn crown_over(
        &self,
        seed: u64,
        at: (i32, i32),
        column: &Column,
        ground: BlockId,
        mut count: impl FnMut(),
    ) -> Option<(i32, BlockId)> {
        let (x, z) = at;
        let crowns = self.crowns();
        let mut highest: Option<(i32, BlockId)> = None;
        for &number in self.shown.get(usize::from(column.biome.0))?.iter() {
            let Some(placement) = self.placements.get(usize::from(number)) else {
                continue;
            };
            if !placement.at_height(column) || !placement.ground.contains(&ground) {
                continue;
            }
            // Its groves' noise costs the most: asked once, by the first cell that needs it.
            let mut chance: Option<f32> = None;
            let reach = placement.reach;
            // The cells whose anchor may stand within reach.
            let (low, high) = placement.jitter_span();
            let cells = |at: i32| {
                let first = (at - reach - high + placement.cell - 1).div_euclid(placement.cell);
                first..=(at + reach - low).div_euclid(placement.cell)
            };
            for (i, j) in cells(z).flat_map(|j| cells(x).map(move |i| (i, j))) {
                count();
                let cell = hash::column(seed, placement.salt, i, j);
                let (ax, az, jitter) =
                    placement.anchor_in(cell, i * placement.cell, j * placement.cell);
                let (dx, dz) = (x - ax, z - az);
                if dx.abs() > reach || dz.abs() > reach {
                    continue;
                }
                let roll = splitmix(jitter);
                // The most its groves and its climate may leave of it, for nothing. Written so a
                // chance that is not a number keeps nothing, here and below.
                let may_stand = unit(roll) < placement.chance;
                if !may_stand {
                    continue;
                }
                let chance =
                    *chance.get_or_insert_with(|| placement.chance_at(x, z, || column.climate));
                let kept = unit(roll) < chance;
                if !kept {
                    continue;
                }
                let Some(chosen) = self.choose(placement, roll, || column.climate) else {
                    continue;
                };
                let crown = crowns
                    .0
                    .get(usize::from(chosen.kind))
                    .and_then(|classes| classes.get(chosen.class)?.get(chosen.program))
                    .and_then(|crown| crown.at(dx, dz, chosen.turns));
                let (Some(top), Some(kind)) = (crown, self.kinds.get(usize::from(chosen.kind)))
                else {
                    continue;
                };
                let height = kind.anchor_height(column) + i32::from(top.height);
                if highest.is_none_or(|(so_far, _)| height > so_far) {
                    highest = Some((height, top.block));
                }
            }
        }
        highest
    }
}
