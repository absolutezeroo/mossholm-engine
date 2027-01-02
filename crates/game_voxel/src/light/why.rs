//! Why a cell has the light it has ([`LitCells`]): what enters it by each side, the way the light came from where it
//! begins, and whether the light kept is the one the rule gives. A tool: it asks the engine's own rule (`sent`) and
//! has none of its own, so it cannot explain another light than the one computed.

use super::region::{Light, LightCell, SKY, emission_channel, sent};
use super::world::{CellSource, ChunkSource, Reader};
use crate::registry::BlockRegistry;
use crate::spatial::coords::BlockPos;
use crate::spatial::face::Face;

/// Which of the two cells beside each other hides the side they share, so that no light crosses it. One that gives
/// light gives it through the side it hides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hidden {
    /// The cell asked about.
    Here,
    /// The one past it.
    Beyond,
}

/// What enters a cell by one of its sides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SideLight {
    pub side: Face,
    /// The light of the cell past it; `None`: not loaded.
    pub beyond: Option<Light>,
    pub enters: Light,
    pub hidden: Option<Hidden>,
}

/// A cell that light goes through.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LightStep {
    pub at: BlockPos,
    pub level: u8,
    /// What the cell took of it, beside what it would have lost in an empty one.
    pub taken: u8,
}

/// Where a light begins.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Begins {
    /// The cell gives it.
    Given,
    /// It falls from the open sky over the cell.
    Sky,
    /// Nothing around the cell explains it: blocks changed and their light is on its way, or it is wrong.
    Unknown,
}

/// The way of a light to a cell: one of them, where several are as good.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LightWay {
    /// From the cell asked about to where it begins. Never empty.
    pub steps: Vec<LightStep>,
    pub begins: Begins,
}

/// A channel of a cell that is not what the rule gives from the cells around.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WrongLight {
    pub at: BlockPos,
    /// An index of [`Light`].
    pub channel: usize,
    pub has: u8,
    pub should: u8,
}

/// What [`LitCells::check`] found.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LightCheck {
    /// The cells looked at: those loaded.
    pub cells: usize,
    /// How many of their channels are wrong, and the first of them.
    pub wrong: usize,
    pub first: Vec<WrongLight>,
}

/// Cells and the light kept of them.
pub struct LitCells<'a> {
    cells: Box<dyn CellSource + 'a>,
    light: &'a dyn Fn(BlockPos) -> Option<Light>,
}

/// The cell past `side` of `at`.
fn past(at: BlockPos, side: Face) -> Option<BlockPos> {
    let [x, y, z] = side.offset();
    Some(BlockPos::new(
        at.x.checked_add(x)?,
        at.y.checked_add(y)?,
        at.z.checked_add(z)?,
    ))
}

const fn hides(cell: LightCell, side: Face) -> bool {
    cell.occludes & (1 << side as u8) != 0
}

impl<'a> LitCells<'a> {
    /// Those of `chunks`, `light` giving what is kept of each: `None` for a cell of a chunk not loaded.
    pub fn new(
        chunks: &'a dyn ChunkSource,
        registry: &'a BlockRegistry,
        light: &'a dyn Fn(BlockPos) -> Option<Light>,
    ) -> Self {
        Self {
            cells: Box::new(Reader::new(chunks, registry)),
            light,
        }
    }

    /// What enters the cell `at` by each of its sides, in the order of [`Face::ALL`]; `None`: not loaded.
    pub fn sides(&mut self, at: BlockPos) -> Option<[SideLight; 6]> {
        let cell = self.cells.cell(at)?;
        Some(Face::ALL.map(|side| self.side(at, cell, side)))
    }

    fn side(&mut self, at: BlockPos, cell: LightCell, side: Face) -> SideLight {
        let none = SideLight {
            side,
            beyond: None,
            enters: [0; 4],
            hidden: None,
        };
        let Some(next) = past(at, side) else {
            return none;
        };
        let Some((source, held)) = self.cells.cell(next).zip((self.light)(next)) else {
            return none;
        };
        // The side of the cell past it that they share.
        let from = side.opposite();
        let enters = |channel: usize| sent(source, cell, from, channel, held[channel]);
        SideLight {
            beyond: Some(held),
            enters: std::array::from_fn(enters),
            hidden: if hides(cell, side) {
                Some(Hidden::Here)
            } else {
                hides(source, from).then_some(Hidden::Beyond)
            },
            ..none
        }
    }

    /// Whether the light `level` of the cell `at` may be what falls from the open sky: no chunk is over it. Whether
    /// the sky is open there is the server's to say, and is not asked.
    fn may_be_sky(&self, at: BlockPos, cell: LightCell, level: u8) -> bool {
        let is_top = past(at, Face::PosY).is_none_or(|over| (self.light)(over).is_none());
        is_top && !hides(cell, Face::PosY) && level == cell.sky_cap
    }

    /// The way the light of `channel` came to the cell `at`; `None` where it is dark or not loaded.
    pub fn way(&mut self, at: BlockPos, channel: usize) -> Option<LightWay> {
        let mut here = at;
        let mut level = (self.light)(at)?
            .get(channel)
            .copied()
            .filter(|&level| level > 0)?;
        let mut steps = Vec::new();
        // It ends: each cell back is brighter, or over the one before and as bright (what falls), and the loaded
        // cells have a top.
        loop {
            let mut step = LightStep {
                at: here,
                level,
                taken: 0,
            };
            let Some(cell) = self.cells.cell(here) else {
                steps.push(step);
                let begins = Begins::Unknown;
                return Some(LightWay { steps, begins });
            };
            let is_given = channel != SKY && emission_channel(cell.emission, channel) == level;
            let from = (!is_given)
                .then(|| self.comes_from(here, cell, channel, level))
                .flatten();
            let Some((next, side, held)) = from else {
                steps.push(step);
                let begins = if is_given {
                    Begins::Given
                } else if channel == SKY && self.may_be_sky(here, cell, level) {
                    Begins::Sky
                } else {
                    Begins::Unknown
                };
                return Some(LightWay { steps, begins });
            };
            // What the same light would be in an empty cell, by the same rule.
            let whole = sent(
                LightCell::CLEAR,
                LightCell::CLEAR,
                side.opposite(),
                channel,
                held,
            );
            step.taken = whole.saturating_sub(level);
            steps.push(step);
            (here, level) = (next, held);
        }
    }

    /// The cell beside `at` that sends it `level`, by which side, and the light it sends it from: what it holds, or what
    /// it gives alone through a side it hides. The one over `at` first, so that what falls is told as falling.
    fn comes_from(
        &mut self,
        at: BlockPos,
        cell: LightCell,
        channel: usize,
        level: u8,
    ) -> Option<(BlockPos, Face, u8)> {
        let up_first = [
            Face::PosY,
            Face::NegX,
            Face::PosX,
            Face::NegZ,
            Face::PosZ,
            Face::NegY,
        ];
        up_first.into_iter().find_map(|side| {
            let there = self.side(at, cell, side);
            let held = there.beyond?[channel];
            let next = past(at, side).filter(|_| there.enters[channel] == level)?;
            let source = self.cells.cell(next)?;
            let sends = if hides(source, side.opposite()) {
                emission_channel(source.emission, channel).min(held)
            } else {
                held
            };
            Some((next, side, sends))
        })
    }

    /// Whether each cell no farther than `radius` from `center` on any axis holds what the rule gives from the cells
    /// around it, which is all there is to the light of a world; the first `most` that do not are told.
    pub fn check(&mut self, center: BlockPos, radius: i32, most: usize) -> LightCheck {
        let mut found = LightCheck::default();
        let along = |middle: i32| middle.saturating_sub(radius)..=middle.saturating_add(radius);
        for y in along(center.y) {
            for z in along(center.z) {
                for x in along(center.x) {
                    self.check_cell(BlockPos::new(x, y, z), most, &mut found);
                }
            }
        }
        found
    }

    fn check_cell(&mut self, at: BlockPos, most: usize, found: &mut LightCheck) {
        let Some((cell, held)) = self.cells.cell(at).zip((self.light)(at)) else {
            return;
        };
        found.cells += 1;
        let sides = Face::ALL.map(|side| self.side(at, cell, side).enters);
        for (channel, has) in held.into_iter().enumerate() {
            let entered = sides.iter().map(|enters| enters[channel]).max();
            let mut should = emission_channel(cell.emission, channel).max(entered.unwrap_or(0));
            if channel == SKY && self.may_be_sky(at, cell, has) {
                should = has;
            }
            if has == should {
                continue;
            }
            found.wrong += 1;
            if found.first.len() < most {
                found.first.push(WrongLight {
                    at,
                    channel,
                    has,
                    should,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
