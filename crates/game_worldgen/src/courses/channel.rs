//! The courses as block columns see them (`docs/specs/worldgen.md` step R3): for any column of
//! the world, whether a course runs over it, how high it stands there, how deep it is, and what
//! it makes of the land around.
//!
//! - **Bends.** The nodes of a course are the corners of a smooth line: from the middle of one
//!   reach to the middle of the next, a curve that the node between pulls. What joins at a node
//!   leaves it by one line, so branches meet without a corner.
//! - **Meanders.** Where a reach goes down by nothing two more corners stand between its nodes, one on each
//!   side of it, when the settings ask (`meander`). A reach with steps stays straight: they are cut across it. So does the last
//!   one before the sea: its arms leave from its line.
//! - **Steps.** A reach goes down in whole blocks, where the land under it does: a block at a
//!   time on a slope, all at once where it breaks. Each step is a straight cut across the
//!   reach's longer axis, whatever its direction: a ragged edge would need rocks all along
//!   (`settle`). All around a node, as far as the bend cuts its corner, it keeps one level: what
//!   joins there stands at one height, and no step falls where one reach takes over from the other.
//! - **The land** comes to the course from both sides: cut where it is higher, raised where it is
//!   lower, less and less over `blend` blocks (as the settings' `banks` say). At the sea level nothing is raised, or a mouth
//!   would build itself a pier.
//!
//! Over the hollows left to fill (`basins`) the fluid stands as far as the land lets it.
//!
//! A pool a course springs from (`heads`), or that stands alone (`strewn`), is made of the same bends, wide
//! ones, at one level.
//!
//! Where a mouth parts (`mouths`) its arms are bends too, at the sea level, dug in the low land it raises
//! first.
//!
//! Where two courses lie over one column the lower one is there; around several, each counts by
//! how near it is.

use std::collections::BTreeMap;

use game_content::worldgen::MAX_COURSE_WIDTH;
use game_voxel::WORLD_HALF_EXTENT;

use super::basins::{Basins, Shore, Tile};
use super::{Arm, Courses, Fan, LEVEL_PARTS, Pool, Reach};
use crate::hash;
use crate::spline::Spline;

/// Side of a cell of the index, in blocks: chunk columns do not cross it.
const CELL: i32 = 64;
/// Cells along the world's side.
const CELLS: i32 = 2 * WORLD_HALF_EXTENT / CELL;
/// Straight pieces a bend is measured by.
const PIECES: usize = 8;
/// Distance between the places of a reach where the land is read for its steps.
const STRIDE: i32 = 8;
/// No run: a bend at the end of a course has one side only.
const NONE: u32 = u32::MAX;

/// What the settings say of a course's shape.
#[derive(Clone, Debug)]
pub(crate) struct Profile {
    pub(crate) sea_level: i32,
    /// How high the land stands over the fluid right beside it.
    pub(crate) bank: f32,
    /// How far from its edge a course still shapes the land.
    pub(crate) blend: f32,
    /// A step of at least so many blocks is one fall.
    pub(crate) fall_from: i32,
    /// How much of the depth is there, from the middle (0) to the edge (1); `None` for a round
    /// bed.
    pub(crate) bed: Option<Spline>,
    /// How much of the land is the course's, from its edge (0) to `blend` (1), where it is
    /// nothing; `None` for a smooth slope.
    pub(crate) banks: Option<Spline>,
    /// Courses narrower than this never show wider than they are ([`Local::land`]'s `shown`).
    pub(crate) shown_from: f32,
    /// `None`, and every reach is straight.
    pub(crate) winding: Option<Winding>,
}

/// How the reaches that go down by nothing wind.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Winding {
    pub(crate) seed: u64,
    /// The farthest they stray, in blocks.
    pub(crate) reach: f32,
    pub(crate) width_from: f32,
}

impl Winding {
    /// The two corners that bend `reach`, in blocks; `None` where it stays straight: where it goes down, and where
    /// it meets the sea, since its arms leave from its line (`mouths`).
    fn corners(&self, reach: &Reach) -> Option<[(i32, i32); 2]> {
        let (from, to) = (&reach.from, &reach.to);
        let goes_down = whole(from.level) != whole(to.level);
        if from.width < self.width_from || goes_down || to.outlet {
            return None;
        }
        let by = ((to.x - from.x) as f32, (to.z - from.z) as f32);
        let length = (by.0 * by.0 + by.1 * by.1).sqrt();
        // A short one would turn back on itself.
        let most = self.reach.min(0.3 * length);
        if most < 1.0 {
            return None;
        }
        let draw = hash::column(self.seed, self.seed, from.x, from.z);
        let part = |bits: u64| (bits & 0xFFFF) as f32 / 65_536.0;
        let side = if draw >> 63 == 0 { most } else { -most };
        let aside = [draw, draw >> 16].map(|bits| side * (0.5 + 0.5 * part(bits)));
        let corner = |along: f32, aside: f32| {
            let whole = |v: f32| (v + 0.5).floor() as i32;
            let (x, z) = (by.0 / length, by.1 / length);
            (
                from.x + whole(by.0 * along - z * aside),
                from.z + whole(by.1 * along + x * aside),
            )
        };
        Some([corner(1.0 / 3.0, aside[0]), corner(2.0 / 3.0, -aside[1])])
    }
}

impl Profile {
    /// The share of the depth `aside` from the middle (0) to the edge (1).
    fn bed(&self, aside: f32) -> f32 {
        match &self.bed {
            Some(bed) => bed.sample(aside).clamp(0.0, 1.0),
            None => 1.0 - aside * aside,
        }
    }

    /// How much of the land is the course's `away` from its edge (0) to its blend (1).
    fn near(&self, away: f32) -> f32 {
        match &self.banks {
            // Past its last point it is nothing: who does not look that far agrees.
            Some(_) if away >= 1.0 => 0.0,
            Some(banks) => banks.sample(away).clamp(0.0, 1.0),
            None => 1.0 - away * away * (3.0 - 2.0 * away),
        }
    }
}

/// Every course of a world, by where it is.
pub(crate) struct Channels {
    profile: Profile,
    bends: Box<[Bend]>,
    runs: Box<[Run]>,
    /// Of every run, in the order they are met: where, along its axis, and the level from there.
    steps: Box<[(i32, i32)]>,
    /// For each cell, row by row, where its list starts in `lists`; one more for the end.
    starts: Box<[u32]>,
    /// The bends each cell's columns may feel, in ascending order.
    lists: Box<[u32]>,
    basins: Basins,
    /// With the first and the last column each may raise: few, and far apart.
    fans: Box<[(Fan, Reached)]>,
}

/// From one block column to another.
type Reached = ((i32, i32), (i32, i32));

/// The line of a course around a node.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Bend {
    /// From upstream, in half blocks: the ends, and the corner the curve is pulled to.
    points: [(i32, i32); 3],
    /// Width and depth at both ends.
    width: [f32; 2],
    depth: [f32; 2],
    /// The runs its two halves lie on, [`NONE`] past a course's end.
    runs: [u32; 2],
}

/// A reach's levels.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Run {
    along_x: bool,
    /// Whether its axis' coordinate grows on the way down.
    forward: bool,
    /// The level it starts at.
    level: i32,
    steps: (u32, u32),
}

/// What the courses make of a column of land.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Carved {
    /// The land's height; in a course, its bed's.
    pub(crate) height: f32,
    /// What is left of the land's own small relief, 0 to 1.
    pub(crate) relief: f32,
    /// The highest cell a course fills there.
    pub(crate) level: Option<i32>,
    /// How far the nearest edge of a course is, negative inside it, never less than in the middle
    /// of the widest one: a hollow is all bed. Infinite past its reach.
    pub(crate) edge: f32,
}

/// The courses around some columns, ready to be asked.
pub(crate) struct Local<'a> {
    channels: &'a Channels,
    bends: Vec<LocalBend<'a>>,
    basins: Vec<&'a Tile>,
    fans: Vec<&'a Fan>,
}

/// A bend with what measures it, in blocks from its own corner: the same numbers whoever asks,
/// or two chunks could part over a column that lies right on an edge.
struct LocalBend<'a> {
    bend: &'a Bend,
    pieces: [Piece; PIECES],
    /// How far it can reach.
    low: (f32, f32),
    high: (f32, f32),
}

/// A straight piece, in blocks from the corner.
#[derive(Clone, Copy, Default)]
struct Piece {
    from: (f32, f32),
    by: (f32, f32),
    /// Over its squared length; 0 for a point.
    inverse: f32,
}

/// A column beside a bend.
struct Beside {
    /// From the course's edge, negative inside.
    edge: f32,
    level: i32,
    depth: i32,
    width: f32,
}

impl Channels {
    /// The shape of `courses`: `heights` gives the height of the land under any places; `depth`
    /// how deep a course fed by an area is.
    pub(crate) fn new(
        courses: Courses,
        profile: Profile,
        depth: impl Fn(f32) -> f32,
        heights: impl Fn(&[(i32, i32)]) -> Vec<f32>,
    ) -> Self {
        let reaches = courses.reaches();
        let mut bends = bends(reaches, &depth, profile.winding.as_ref());
        let (mut runs, steps) = runs(reaches, &flats(reaches, &bends), &profile, heights);
        let from: BTreeMap<u32, &Reach> = reaches.iter().map(|r| (r.from.node, r)).collect();
        for pool in courses.pools().iter().chain(courses.lone_pools()) {
            let run = runs.len() as u32;
            runs.push(Run {
                along_x: true,
                forward: true,
                level: whole(pool.level),
                steps: (0, 0),
            });
            let reach = from.get(&pool.node).copied();
            bends.extend(pool_bends(pool, reach, &depth, run));
        }
        let fans = courses.fans().iter().map(|fan| (fan.clone(), fan.reach()));
        let fans: Box<[(Fan, Reached)]> = fans.collect();
        if !fans.is_empty() {
            let run = runs.len() as u32;
            runs.push(Run {
                along_x: true,
                forward: true,
                level: profile.sea_level,
                steps: (0, 0),
            });
            let arms = fans.iter().flat_map(|(fan, _)| &fan.arms);
            bends.extend(arms.flat_map(|arm| arm_bends(arm, run)));
        }
        let reach = |bend: &Bend| profile.blend + 0.5 * bend.width[0].max(bend.width[1]);
        // Counted, then placed: each cell's bends come out in ascending order.
        let mut starts = vec![0_u32; (CELLS * CELLS) as usize + 1].into_boxed_slice();
        for bend in &bends {
            for cell in bend.cells(reach(bend)) {
                starts[cell + 1] += 1;
            }
        }
        for cell in 1..starts.len() {
            starts[cell] += starts[cell - 1];
        }
        let mut filled = starts.clone();
        let mut lists = vec![0_u32; starts[starts.len() - 1] as usize].into_boxed_slice();
        for (i, bend) in bends.iter().enumerate() {
            for cell in bend.cells(reach(bend)) {
                lists[filled[cell] as usize] = i as u32;
                filled[cell] += 1;
            }
        }
        Self {
            profile,
            bends: bends.into(),
            runs: runs.into(),
            steps: steps.into(),
            starts,
            lists,
            basins: courses.basins,
            fans,
        }
    }

    /// The courses that reach the columns from `(x0, z0)` to `(x1, z1)`, `None` when none does.
    /// `shown`: the most that [`Local::land`] will be asked to show of them.
    pub(crate) fn around(
        &self,
        (x0, z0): (i32, i32),
        (x1, z1): (i32, i32),
        shown: f32,
    ) -> Option<Local<'_>> {
        let reach = self.profile.blend.max(shown);
        // The cells list a course as far as its blend.
        let wider = (reach - self.profile.blend).ceil() as i32;
        let mut near: Vec<u32> = self
            .near(
                (x0.saturating_sub(wider), z0.saturating_sub(wider)),
                (x1.saturating_add(wider), z1.saturating_add(wider)),
            )
            .collect();
        near.sort_unstable();
        near.dedup();
        let bends: Vec<LocalBend<'_>> = near
            .into_iter()
            .filter_map(|i| self.bends.get(i as usize))
            .map(|bend| LocalBend::new(bend, reach))
            .filter(|bend| {
                let (first, last) = (bend.beside_corner(x0, z0), bend.beside_corner(x1, z1));
                bend.low.0 <= last.0
                    && bend.high.0 >= first.0
                    && bend.low.1 <= last.1
                    && bend.high.1 >= first.1
            })
            .collect();
        let basins: Vec<&Tile> = self.basins.around((x0, z0), (x1, z1)).collect();
        let fans: Vec<&Fan> = self.fans((x0, z0), (x1, z1)).collect();
        (!bends.is_empty() || !basins.is_empty() || !fans.is_empty()).then_some(Local {
            channels: self,
            bends,
            basins,
            fans,
        })
    }

    /// Whether [`Self::around`] may give some, at the cost of a look at the index.
    pub(crate) fn may_reach(&self, from: (i32, i32), to: (i32, i32)) -> bool {
        self.near(from, to).next().is_some()
            || self.basins.around(from, to).next().is_some()
            || self.fans(from, to).next().is_some()
    }

    /// The fans that may raise a column from `(x0, z0)` to `(x1, z1)`.
    fn fans(&self, (x0, z0): (i32, i32), (x1, z1): (i32, i32)) -> impl Iterator<Item = &Fan> {
        self.fans
            .iter()
            .filter(move |(_, (low, high))| {
                low.0 <= x1 && high.0 >= x0 && low.1 <= z1 && high.1 >= z0
            })
            .map(|(fan, _)| fan)
    }

    /// The bends listed in the cells of the columns from `(x0, z0)` to `(x1, z1)`: every one that
    /// reaches a column, others too, some twice.
    fn near(&self, (x0, z0): (i32, i32), (x1, z1): (i32, i32)) -> impl Iterator<Item = u32> {
        let cell = |v: i32| v.div_euclid(CELL) + CELLS / 2;
        let columns = cell(x0).max(0)..=cell(x1).min(CELLS - 1);
        (cell(z0).max(0)..=cell(z1).min(CELLS - 1))
            .flat_map(move |row| {
                columns
                    .clone()
                    .map(move |column| (column + CELLS * row) as usize)
            })
            .filter_map(move |at| {
                let (from, to) = (*self.starts.get(at)?, *self.starts.get(at + 1)?);
                self.lists.get(from as usize..to as usize)
            })
            .flatten()
            .copied()
    }
}

impl Bend {
    /// The indices of the cells it reaches from `reach` blocks away.
    fn cells(&self, reach: f32) -> impl Iterator<Item = usize> {
        let far = 2 * reach.ceil() as i32 + 2;
        let span = |axis: fn(&(i32, i32)) -> i32| {
            let ends = self.points.each_ref().map(axis);
            let cell = |half: i32| (half.div_euclid(2 * CELL) + CELLS / 2).clamp(0, CELLS - 1);
            let low = ends.into_iter().fold(i32::MAX, i32::min);
            let high = ends.into_iter().fold(i32::MIN, i32::max);
            cell(low - far)..=cell(high + far)
        };
        let columns = span(|p| p.0);
        span(|p| p.1).flat_map(move |row| {
            columns
                .clone()
                .map(move |column| (column + CELLS * row) as usize)
        })
    }
}

impl Run {
    /// Its level at block column `(x, z)`.
    fn level_at(&self, x: i32, z: i32, steps: &[(i32, i32)]) -> i32 {
        let along = if self.along_x { x } else { z };
        let own = steps.get(self.steps.0 as usize..self.steps.1 as usize);
        own.unwrap_or_default()
            .iter()
            .take_while(|&&(at, _)| {
                if self.forward {
                    along >= at
                } else {
                    along <= at
                }
            })
            .last()
            .map_or(self.level, |&(_, level)| level)
    }
}

impl<'a> LocalBend<'a> {
    /// `bend`, felt as far as `reach` from its edge.
    fn new(bend: &'a Bend, reach: f32) -> Self {
        let [a, corner, b] = bend.points;
        // Halves of a block: exact.
        let own = |p: (i32, i32)| (0.5 * (p.0 - corner.0) as f32, 0.5 * (p.1 - corner.1) as f32);
        let (a, b) = (own(a), own(b));
        // On the curve, `t` from 0 to 1; the corner is the origin.
        let curve = |t: f32| {
            let (p, r) = ((1.0 - t) * (1.0 - t), t * t);
            (p * a.0 + r * b.0, p * a.1 + r * b.1)
        };
        let mut pieces = [Piece::default(); PIECES];
        for (i, piece) in pieces.iter_mut().enumerate() {
            let from = curve(i as f32 / PIECES as f32);
            let to = curve((i + 1) as f32 / PIECES as f32);
            let by = (to.0 - from.0, to.1 - from.1);
            let length2 = by.0 * by.0 + by.1 * by.1;
            *piece = Piece {
                from,
                by,
                inverse: if length2 > 0.0 { 1.0 / length2 } else { 0.0 },
            };
        }
        let far = reach + 0.5 * bend.width[0].max(bend.width[1]) + 1.0;
        let low = |a: f32, b: f32| a.min(b).min(0.0) - far;
        let high = |a: f32, b: f32| a.max(b).max(0.0) + far;
        Self {
            bend,
            pieces,
            low: (low(a.0, b.0), low(a.1, b.1)),
            high: (high(a.0, b.0), high(a.1, b.1)),
        }
    }

    /// The middle of block column `(x, z)`.
    fn beside_corner(&self, x: i32, z: i32) -> (f32, f32) {
        let [_, corner, _] = self.bend.points;
        (
            0.5 * (2 * x + 1 - corner.0) as f32,
            0.5 * (2 * z + 1 - corner.1) as f32,
        )
    }

    /// Block column `(x, z)` beside it, `None` when it is out of its reach.
    fn beside(&self, channels: &Channels, x: i32, z: i32) -> Option<Beside> {
        let p = self.beside_corner(x, z);
        if p.0 < self.low.0 || p.0 > self.high.0 || p.1 < self.low.1 || p.1 > self.high.1 {
            return None;
        }
        let (mut nearest, mut along) = (f32::INFINITY, 0.0);
        for (i, piece) in self.pieces.iter().enumerate() {
            let to = (p.0 - piece.from.0, p.1 - piece.from.1);
            let t = ((to.0 * piece.by.0 + to.1 * piece.by.1) * piece.inverse).clamp(0.0, 1.0);
            let away = (to.0 - piece.by.0 * t, to.1 - piece.by.1 * t);
            let distance2 = away.0 * away.0 + away.1 * away.1;
            if distance2 < nearest {
                (nearest, along) = (distance2, (i as f32 + t) / PIECES as f32);
            }
        }
        let distance = nearest.sqrt();
        let mix = |[from, to]: [f32; 2]| from + (to - from) * along;
        let (width, deepest) = (mix(self.bend.width), mix(self.bend.depth));
        let half = 0.5 * width;
        let aside = (distance / half).min(1.0);
        // One of its two runs, or the only one.
        let [up, down] = self.bend.runs;
        let run = if (along < 0.5 && up != NONE) || down == NONE {
            up
        } else {
            down
        };
        let run = channels.runs.get(run as usize)?;
        Some(Beside {
            edge: distance - half,
            level: run.level_at(x, z, &channels.steps),
            // Deepest in the middle, one block at least.
            depth: ((deepest * channels.profile.bed(aside) + 0.5).floor() as i32).max(1),
            width,
        })
    }
}

impl Beside {
    /// What it counts for in [`Carved::edge`], of courses that shape the land as far as `blend`.
    fn felt(&self, blend: f32) -> f32 {
        if self.edge < blend {
            self.edge.max(-0.5 * MAX_COURSE_WIDTH)
        } else {
            f32::INFINITY
        }
    }
}

impl From<Shore> for Beside {
    fn from(shore: Shore) -> Self {
        let Shore { edge, level, depth } = shore;
        // Never shown wider: a course at its narrowest.
        let width = 0.0;
        Self {
            edge,
            level,
            depth,
            width,
        }
    }
}

impl Local<'_> {
    /// Every bend and every hollow that reaches block column `(x, z)`, in one order whoever asks.
    fn beside(&self, x: i32, z: i32) -> impl Iterator<Item = Beside> {
        let shores = self.basins.iter().filter_map(move |tile| tile.beside(x, z));
        self.bends
            .iter()
            .filter_map(move |bend| bend.beside(self.channels, x, z))
            .chain(shores.map(Beside::from))
    }

    /// The level of the course over block column `(x, z)` and its depth there.
    pub(crate) fn course(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        self.beside(x, z)
            .filter(|beside| beside.edge < 0.0)
            .fold(None, |found, beside| lower(found, &beside))
    }

    /// [`Carved::edge`] of block column `(x, z)`, the same whatever its land is, without the rest of it.
    pub(crate) fn edge(&self, x: i32, z: i32) -> f32 {
        let blend = self.channels.profile.blend;
        let all = self.beside(x, z).map(|beside| beside.felt(blend));
        all.fold(f32::INFINITY, f32::min)
    }

    /// What the courses make of block column `(x, z)`, whose land is at `height`. `shown`: half
    /// the width a course has at least, for who reads one column in many.
    pub(crate) fn land(&self, x: i32, z: i32, height: f32, shown: f32) -> Carved {
        let profile = &self.channels.profile;
        let (sea_level, bank, blend) = (profile.sea_level, profile.bank, profile.blend);
        // Its own first: what runs there digs in it.
        let fans = self.fans.iter().map(|fan| fan.over(x, z));
        let raised = fans.fold(f32::NEG_INFINITY, f32::max) + sea_level as f32;
        let is_raised = raised > height;
        let height = height.max(raised);
        let (mut course, mut nearest) = (None, f32::INFINITY);
        let (mut pull, mut sum, mut weights) = (0.0_f32, 0.0_f32, 0.0_f32);
        for beside in self.beside(x, z) {
            let edge = if beside.width >= profile.shown_from {
                beside.edge.min(beside.edge + 0.5 * beside.width - shown)
            } else {
                beside.edge
            };
            if edge < 0.0 {
                course = lower(course, &beside);
            }
            nearest = nearest.min(beside.felt(blend));
            let away = (beside.edge / blend).clamp(0.0, 1.0);
            let near = profile.near(away);
            let edge_height = beside.level as f32 + bank;
            let wanted = if beside.level <= sea_level {
                height.min(edge_height)
            } else {
                edge_height
            };
            pull = pull.max(near);
            sum += near * near * wanted;
            weights += near * near;
        }
        if let Some((level, depth)) = course {
            let bed = (level - depth) as f32;
            return Carved {
                height: if level <= sea_level {
                    height.min(bed)
                } else {
                    bed
                },
                relief: 0.0,
                level: Some(level),
                edge: nearest,
            };
        }
        let height = if weights > 0.0 {
            height + (sum / weights - height) * pull
        } else {
            height
        };
        Carved {
            height,
            relief: if is_raised { 0.0 } else { 1.0 - pull },
            level: None,
            edge: nearest,
        }
    }
}

/// The course over a column when `beside` lies over it too: the lower level, the greater depth.
fn lower(found: Option<(i32, i32)>, beside: &Beside) -> Option<(i32, i32)> {
    Some(match found {
        Some((level, depth)) => (level.min(beside.level), depth.max(beside.depth)),
        None => (beside.level, beside.depth),
    })
}

/// A bend around each node of the courses for each reach that comes to it, and one where each
/// course begins; two more in each reach that winds.
fn bends(reaches: &[Reach], depth: impl Fn(f32) -> f32, winding: Option<&Winding>) -> Vec<Bend> {
    let from: BTreeMap<u32, u32> = reaches
        .iter()
        .zip(0..)
        .map(|(reach, i)| (reach.from.node, i))
        .collect();
    let joined: std::collections::BTreeSet<u32> = reaches.iter().map(|r| r.to.node).collect();
    // In half blocks: a middle is whole.
    let twice = |stop: &super::Stop| (2 * stop.x, 2 * stop.z);
    let middle = |a: (i32, i32), b: (i32, i32)| ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
    let corners = |reach: &Reach| {
        let corners = winding?.corners(reach)?;
        Some(corners.map(|(x, z)| (2 * x, 2 * z)))
    };
    // Where the line of a reach leaves the bend around its first node, and where it comes to that of its last.
    let halves = |reach: &Reach| {
        let (start, end) = (twice(&reach.from), twice(&reach.to));
        match corners(reach) {
            Some([first, last]) => [middle(start, first), middle(last, end)],
            None => [middle(start, end); 2],
        }
    };
    let mut bends = Vec::with_capacity(reaches.len() + reaches.len() / 4);
    for (reach, i) in reaches.iter().zip(0..) {
        let (start, end) = (twice(&reach.from), twice(&reach.to));
        let [first_half, half] = halves(reach);
        let (width, deep) = (reach.from.width, depth(reach.from.catchment));
        if !joined.contains(&reach.from.node) {
            bends.push(Bend {
                points: [start, middle(start, first_half), first_half],
                width: [width; 2],
                depth: [deep; 2],
                runs: [NONE, i],
            });
        }
        if let Some([first, last]) = corners(reach) {
            let between = middle(first, last);
            let winds = [[first_half, first, between], [between, last, half]];
            bends.extend(winds.map(|points| Bend {
                points,
                width: [width; 2],
                depth: [deep; 2],
                runs: [i; 2],
            }));
        }
        let next = from.get(&reach.to.node).copied();
        bends.push(
            match next.and_then(|n| Some((n, reaches.get(n as usize)?))) {
                Some((n, below)) => Bend {
                    points: [half, end, halves(below)[0]],
                    width: [width, below.from.width],
                    depth: [deep, depth(below.from.catchment)],
                    runs: [i, n],
                },
                None => Bend {
                    points: [half, middle(half, end), end],
                    width: [width; 2],
                    depth: [deep; 2],
                    runs: [i, NONE],
                },
            },
        );
    }
    bends
}

/// The middle of `pool` stretched to each of its lobes, and to where `reach` begins; its middle alone
/// without a course.
fn pool_bends(
    pool: &Pool,
    reach: Option<&Reach>,
    depth: impl Fn(f32) -> f32,
    run: u32,
) -> impl Iterator<Item = Bend> {
    let neck = match reach {
        Some(reach) => (
            (reach.from.x, reach.from.z),
            reach.from.width,
            depth(reach.from.catchment),
        ),
        None => ((pool.x, pool.z), 2.0 * pool.core, pool.depth),
    };
    let lobes = pool
        .lobes
        .iter()
        .map(|lobe| ((lobe.x, lobe.z), 2.0 * lobe.radius, lobe.depth));
    let (middle, core, deepest) = ((pool.x, pool.z), 2.0 * pool.core, pool.depth);
    lobes.chain([neck]).map(move |(end, width, depth)| Bend {
        points: [
            (2 * middle.0, 2 * middle.1),
            (middle.0 + end.0, middle.1 + end.1),
            (2 * end.0, 2 * end.1),
        ],
        width: [core, width],
        depth: [deepest, depth],
        runs: [run; 2],
    })
}

/// The two bends of an arm, both on `run`.
fn arm_bends(arm: &Arm, run: u32) -> [Bend; 2] {
    let [a, b, c, d, e] = arm.points.map(|(x, z)| (2 * x, 2 * z));
    [[a, b, c], [c, d, e]].map(|points| Bend {
        points,
        width: [arm.width; 2],
        depth: [arm.depth; 2],
        runs: [run; 2],
    })
}

/// How far from its start and from its end each reach keeps its level, in blocks along its longer
/// axis: half its width, and past where a bend goes from one of its runs to the other.
fn flats(reaches: &[Reach], bends: &[Bend]) -> Vec<[i32; 2]> {
    let half = |width: f32| (0.5 * width).ceil() as i32 + 1;
    let mut flats: Vec<[i32; 2]> = reaches
        .iter()
        .map(|reach| [half(reach.from.width), half(reach.to.width)])
        .collect();
    for bend in bends {
        let [a, corner, b] = bend.points;
        // The middle of the curve from its corner, in blocks. The line across it, where one run
        // takes over from the other, goes on from there by half the width at most.
        let eighth = |a: i32, corner: i32, b: i32| (a + b - 2 * corner) as f32 * 0.125;
        let middle = (eighth(a.0, corner.0, b.0), eighth(a.1, corner.1, b.1));
        let away = (middle.0 * middle.0 + middle.1 * middle.1).sqrt();
        if bend.runs.contains(&NONE) || away <= 0.0 {
            continue;
        }
        let across = 1.0 + 0.5 * bend.width[0].max(bend.width[1]) / away;
        // The run above ends there, the one below starts there.
        for (&run, end) in bend.runs.iter().zip([1, 0]) {
            let (Some(reach), Some(flat)) =
                (reaches.get(run as usize), flats.get_mut(run as usize))
            else {
                continue;
            };
            let along = if Line::new(reach).along_x {
                middle.0
            } else {
                middle.1
            };
            flat[end] = flat[end].max((along.abs() * across).ceil() as i32 + 2);
        }
    }
    flats
}

/// The levels of every reach, each a list of steps in one common list.
fn runs(
    reaches: &[Reach],
    flats: &[[i32; 2]],
    profile: &Profile,
    heights: impl Fn(&[(i32, i32)]) -> Vec<f32>,
) -> (Vec<Run>, Vec<(i32, i32)>) {
    // Every place to read the land at, together: one long batch.
    let mut places = Vec::new();
    let mut counts = Vec::with_capacity(reaches.len());
    for reach in reaches {
        let line = Line::new(reach);
        let read = if whole(reach.from.level) == whole(reach.to.level) {
            0
        } else {
            line.length / STRIDE
        };
        places.extend((1..=read).map(|i| line.place(i * STRIDE)));
        counts.push(read as usize);
    }
    let ground: Vec<i32> = heights(&places)
        .into_iter()
        .map(|height| height.floor() as i32)
        .collect();
    let mut ground = ground.as_slice();
    let mut steps = Vec::new();
    let runs = reaches
        .iter()
        .zip(flats)
        .zip(counts)
        .map(|((reach, &flat), count)| {
            let (own, rest) = ground.split_at_checked(count).unwrap_or((ground, &[]));
            ground = rest;
            let line = Line::new(reach);
            let from = steps.len() as u32;
            descend(reach, &line, flat, own, profile, &mut steps);
            Run {
                along_x: line.along_x,
                forward: line.forward,
                level: whole(reach.from.level),
                steps: (from, steps.len() as u32),
            }
        })
        .collect();
    (runs, steps)
}

/// The whole block fluid at `level` fills to.
fn whole(level: i32) -> i32 {
    level.div_euclid(LEVEL_PARTS)
}

/// A reach along its longer axis.
struct Line {
    from: (i32, i32),
    by: (i32, i32),
    along_x: bool,
    forward: bool,
    /// In blocks of that axis.
    length: i32,
}

impl Line {
    fn new(reach: &Reach) -> Self {
        let by = (reach.to.x - reach.from.x, reach.to.z - reach.from.z);
        let along_x = by.0.abs() >= by.1.abs();
        let along = if along_x { by.0 } else { by.1 };
        Self {
            from: (reach.from.x, reach.from.z),
            by,
            along_x,
            forward: along >= 0,
            length: along.abs(),
        }
    }

    /// The place `along` blocks down it.
    fn place(&self, along: i32) -> (i32, i32) {
        let length = self.length.max(1);
        (
            self.from.0 + self.by.0 * along / length,
            self.from.1 + self.by.1 * along / length,
        )
    }

    /// The coordinate of its axis there.
    fn coordinate(&self, along: i32) -> i32 {
        let start = if self.along_x {
            self.from.0
        } else {
            self.from.1
        };
        if self.forward {
            start + along
        } else {
            start - along
        }
    }
}

/// Appends the steps of `reach`, whose land is at `ground` every [`STRIDE`] blocks: as low as the
/// land gets on the way, never under where it ends, and `flat` that far from its ends (from half
/// way at most: a reach too short goes down at once in its middle).
fn descend(
    reach: &Reach,
    line: &Line,
    flat: [i32; 2],
    ground: &[i32],
    profile: &Profile,
    steps: &mut Vec<(i32, i32)>,
) {
    let (mut level, last) = (whole(reach.from.level), whole(reach.to.level));
    let [start, end] = flat.map(|flat| flat.min(line.length / 2));
    let end = line.length - end;
    let mut done = start;
    for (&height, i) in ground.iter().zip(1..) {
        let at = i * STRIDE;
        if at <= start || at >= end {
            continue;
        }
        let next = height.clamp(last, level);
        lower_by(level - next, (done, at), &mut level, line, profile, steps);
        done = at;
    }
    lower_by(level - last, (done, end), &mut level, line, profile, steps);
}

/// Goes down `blocks` between two places of a reach: at once for a fall, else a block at a time.
fn lower_by(
    blocks: i32,
    (from, to): (i32, i32),
    level: &mut i32,
    line: &Line,
    profile: &Profile,
    steps: &mut Vec<(i32, i32)>,
) {
    if blocks <= 0 {
        return;
    }
    if blocks >= profile.fall_from || to - from < blocks {
        *level -= blocks;
        steps.push((line.coordinate((from + to) / 2), *level));
        return;
    }
    for i in 0..blocks {
        *level -= 1;
        let along = from + 1 + (to - from) * i / blocks;
        steps.push((line.coordinate(along), *level));
    }
}

#[cfg(test)]
mod tests;
