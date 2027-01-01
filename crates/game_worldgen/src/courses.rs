//! Watercourses and hollows (`docs/specs/worldgen.md` steps R1 and R3, ADR 0016 amended): one pass
//! over the whole world, on a grid of nodes, that finds where fluid runs down to the sea
//! ([`Courses`]), and what block columns make of it ([`CourseLand`]: `channel`, then `settle`). A
//! pure function of the seed and the settings.
//!
//! A flood climbs from the sea in the order of a field (`flood`): each node drains to the one it
//! was reached from, so every node reaches the sea and no two courses cross. What each node
//! gathers is added up on the way down, and its level is what lets everything above drain within
//! the depth a course may cut (`levels`): it never rises on the way down, and stands above the
//! land in the hollows left to fill.
//!
//! Where a course begins, `heads` puts what it springs from; where one ends, `mouths` parts it in arms;
//! `strewn` lays the pools that stand alone. What fluid is near any place, for the
//! fields that ask, is `near`'s.
//!
//! Heights are whole sixteenths of a block from their one conversion on, so nothing after it
//! depends on a float.

mod basins;
mod channel;
mod flood;
mod heads;
mod mouths;
mod near;
mod settle;
mod strewn;
mod taken;

use std::ops::Range;
use std::sync::OnceLock;

use game_content::worldgen::{
    CourseHead, CourseSettings, CourseShore, DEFAULT_NEAR, FieldGraph, SplinePoint,
    WorldgenSettings, course_heads, course_mouths, course_pools,
};
use game_voxel::WORLD_HALF_EXTENT;

use crate::fields::Program;
use crate::hash;
use crate::noise::Noise2d;
use crate::spline::Spline;
use basins::Basins;
use channel::{Channels, Profile, Winding};
use flood::{Flood, Outlets};
use heads::Heads;
use near::Near;

pub(crate) use channel::Local;
pub use heads::Pool;
pub use mouths::{Arm, Fan};
use near::far_from_all;

pub(crate) use settle::{DRY, MARGIN, Settled, Spread, Wet, settle};

/// Parts of a block in a level.
pub const LEVEL_PARTS: i32 = 16;
/// Parts of a node's own supply, the unit of what is gathered.
const SUPPLY_PARTS: f32 = 16.0;
/// Nodes evaluated in one go.
const BATCH: usize = 32;

/// One point of a course.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stop {
    /// Its node, the same for every reach that meets there.
    pub node: u32,
    pub x: i32,
    pub z: i32,
    /// Where the fluid stands, in [`LEVEL_PARTS`] of a block.
    pub level: i32,
    /// The field `level` there, in [`LEVEL_PARTS`]: under the level in a hollow, over it where the
    /// course cuts.
    pub ground: i32,
    /// The area feeding it, in square kilometres.
    pub catchment: f32,
    /// In blocks.
    pub width: f32,
    /// In the sea: the end of a course.
    pub outlet: bool,
}

/// A piece of course between two nodes, from upstream.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reach {
    pub from: Stop,
    pub to: Stop,
}

/// A node where fluid stands above the land.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hollow {
    pub node: u32,
    pub x: i32,
    pub z: i32,
    pub level: i32,
    pub ground: i32,
}

/// What the pass found.
#[derive(Clone, PartialEq, Debug)]
pub struct Courses {
    grid: u32,
    reaches: Box<[Reach]>,
    hollows: Box<[Hollow]>,
    pools: Box<[Pool]>,
    fans: Box<[Fan]>,
    lone_pools: Box<[Pool]>,
    /// The fluid over the hollows, by where it is.
    basins: Basins,
    land: usize,
}

impl Courses {
    /// Blocks between two nodes.
    pub fn grid(&self) -> u32 {
        self.grid
    }

    /// Nodes along the world's side.
    pub fn side(&self) -> u32 {
        side_of(self.grid) as u32
    }

    /// Every reach, from the sea up: a course's lower reaches come before its upper ones.
    pub fn reaches(&self) -> &[Reach] {
        &self.reaches
    }

    /// Every flooded node, from the sea up.
    pub fn hollows(&self) -> &[Hollow] {
        &self.hollows
    }

    /// Whether fluid stands over a hollow at block column `(x, z)`.
    pub fn floods(&self, x: i32, z: i32) -> bool {
        self.basins.at((x, z)).is_some_and(|shore| shore.edge < 0.0)
    }

    /// Whether a hollow lies over block column `(x, z)` or shapes the land there.
    fn near_hollow(&self, (x, z): (i32, i32)) -> bool {
        self.basins.is_near((x, z))
    }

    /// What the courses spring from, in the order of the reaches they feed.
    pub fn pools(&self) -> &[Pool] {
        &self.pools
    }

    /// The mouths that part in several arms, the widest courses first.
    pub fn fans(&self) -> &[Fan] {
        &self.fans
    }

    /// The pools that no course springs from, kind by kind.
    pub fn lone_pools(&self) -> &[Pool] {
        &self.lone_pools
    }

    /// Nodes out of the sea.
    pub fn land(&self) -> usize {
        self.land
    }

    /// Courses drawn by hand: `reaches` from the sea up.
    #[cfg(test)]
    fn of(reaches: Vec<Reach>) -> Self {
        Self {
            grid: 64,
            reaches: reaches.into(),
            hollows: Box::default(),
            pools: Box::default(),
            fans: Box::default(),
            lone_pools: Box::default(),
            basins: Basins::default(),
            land: 0,
        }
    }
}

/// What the fields read of the fluid where there is none at all.
pub(crate) fn dry_land(settings: &WorldgenSettings) -> [f32; 4] {
    let courses = settings.courses.as_ref();
    let near = courses.map_or(DEFAULT_NEAR, |courses| courses.near);
    far_from_all(near, settings.sea_level)
}

/// The courses of a world as its block columns need them: the pass runs once, when a column first
/// asks (less than a second), never when no one does.
pub(crate) struct CourseLand {
    plan: CoursePlan,
    found: OnceLock<Found>,
}

/// What the pass leaves for the block columns.
struct Found {
    channels: Channels,
    /// `None` when no field reads it.
    near: Option<Near>,
}

impl CourseLand {
    /// As [`CoursePlan::new`].
    pub(crate) fn new(seed: u64, settings: &WorldgenSettings, graph: &FieldGraph) -> Option<Self> {
        Some(Self {
            plan: CoursePlan::new(seed, settings, graph)?,
            found: OnceLock::new(),
        })
    }

    pub(crate) fn plan(&self) -> &CoursePlan {
        &self.plan
    }

    /// The courses that may reach the block columns from `(x0, z0)` to `(x1, z1)`, `None` when
    /// none does ([`Channels::around`]).
    pub(crate) fn around(&self, from: (i32, i32), to: (i32, i32), shown: f32) -> Option<Local<'_>> {
        self.channels().around(from, to, shown)
    }

    /// Whether [`Self::around`] may give some, at the cost of a look at the index.
    pub(crate) fn may_reach(&self, from: (i32, i32), to: (i32, i32)) -> bool {
        self.channels().may_reach(from, to)
    }

    /// What fluid is near block column `(x, z)`, in the order of
    /// `game_content::worldgen::CourseValue::ALL`.
    pub(crate) fn near(&self, x: i32, z: i32) -> [f32; 4] {
        match &self.found().near {
            Some(near) => near.at(x, z),
            None => far_from_all(self.plan.near, self.plan.sea_level),
        }
    }

    fn channels(&self) -> &Channels {
        &self.found().channels
    }

    fn found(&self) -> &Found {
        self.found.get_or_init(|| {
            let courses = self.plan.run();
            let near = self.plan.near(&courses);
            let channels = Channels::new(
                courses,
                self.plan.profile.clone(),
                |area| self.plan.depth.sample(area),
                |places| self.plan.heights(places),
            );
            Found { channels, near }
        })
    }
}

/// The settings of the pass, ready to run.
pub(crate) struct CoursePlan {
    seed: u64,
    salt: u64,
    grid: u32,
    /// The farthest a node stands from the middle of its square, in blocks.
    scatter: i32,
    /// The shape's height, `order` and `level`.
    land: Program<3>,
    supply: Option<Program<1>>,
    sea_level: i32,
    /// In nodes.
    outlet_nodes: usize,
    wander: u64,
    max_cut: i32,
    /// In [`SUPPLY_PARTS`] of a node.
    catchment: u32,
    min_length: u32,
    width: Spline,
    /// The field `level` alone.
    level: Program<1>,
    depth: Spline,
    /// In the order they are tried.
    heads: Box<[CourseHead]>,
    /// Of each, the field that says where it may be.
    head_masks: Box<[Option<Program<1>>]>,
    /// The kinds of mouths, in the order they are tried.
    mouths: Box<[mouths::Kind]>,
    /// The pools that stand alone, in the order they are laid.
    strewn: Box<[strewn::Kind]>,
    /// The shape's height, before the courses change it and after.
    heights: Program<2>,
    shore: CourseShore,
    /// By which the shores of the hollows stray ([`Basins`]).
    sway: Noise2d,
    profile: Profile,
    /// How far the fields feel the fluid, and whether one reads it.
    near: u32,
    is_read: bool,
}

/// What each node is, before anything runs.
struct Nodes {
    x: Box<[i32]>,
    z: Box<[i32]>,
    /// Under the sea level in the world's own 2D height.
    wet: Box<[bool]>,
    order: Box<[i32]>,
    ground: Box<[i32]>,
    supply: Box<[u32]>,
}

/// Nodes along the world's side.
fn side_of(grid: u32) -> usize {
    (2 * WORLD_HALF_EXTENT.unsigned_abs() / grid.max(1)) as usize
}

/// Whole sixteenths of a block; the fields stay within ±1,000,000.
fn parts(blocks: f32) -> i32 {
    (blocks * LEVEL_PARTS as f32).floor() as i32
}

impl CoursePlan {
    /// `None` without courses in the settings, or with a field that does not exist (a validated
    /// file has none).
    pub(crate) fn new(seed: u64, settings: &WorldgenSettings, graph: &FieldGraph) -> Option<Self> {
        let courses: &CourseSettings = settings.courses.as_ref()?;
        let node_area = (courses.grid * courses.grid) as f32 / 1_000_000.0;
        let nodes = |area: f32| area / node_area;
        let land = [
            graph.slots().height,
            graph.field(&courses.order)?,
            graph.field(&courses.level)?,
        ];
        let level = land[2];
        let sizes = |points: &[SplinePoint]| Spline::new(points.iter().map(|p| (p.x, p.y)));
        let shares = |points: &[SplinePoint]| (!points.is_empty()).then(|| sizes(points));
        // Under a quarter of the square, so that no two reaches cross (three nodes of a square
        // keep their turn, whatever each of them drew).
        let farthest = (courses.grid / 4).saturating_sub(1);

        let heads = course_heads(&courses.heads);
        let mask = |head: &&CourseHead| {
            let field = graph.field(head.mask.as_ref()?)?;
            Some(Program::new(seed, graph, [field]))
        };
        let slots = graph.slots();

        Some(Self {
            seed,
            salt: hash::salt(&courses.salt),
            grid: courses.grid,
            scatter: (farthest as f32 * courses.scatter) as i32,
            land: Program::new(seed, graph, land),
            supply: courses
                .supply
                .as_ref()
                .and_then(|field| graph.field(field))
                .map(|node| Program::new(seed, graph, [node])),
            sea_level: settings.sea_level,
            outlet_nodes: nodes(courses.outlet_area).ceil() as usize,
            wander: (courses.wander * LEVEL_PARTS as f32) as u64,
            max_cut: parts(courses.max_cut),
            catchment: ((nodes(courses.catchment) * SUPPLY_PARTS) as u32).max(1),
            min_length: courses.min_length,
            width: sizes(&courses.width),
            level: Program::new(seed, graph, [level]),
            depth: sizes(&courses.depth),
            head_masks: heads.iter().map(mask).collect(),
            heads: heads.into_iter().cloned().collect(),
            mouths: course_mouths(&courses.mouths)
                .into_iter()
                .filter_map(|mouth| mouths::Kind::new(seed, graph, mouth))
                .collect(),
            strewn: course_pools(&courses.pools)
                .into_iter()
                .filter_map(|pool| strewn::Kind::new(seed, graph, pool))
                .collect(),
            heights: Program::new(seed, graph, [slots.height, slots.land_height]),
            shore: courses.shore.clone(),
            sway: Noise2d::new(seed, &courses.shore_noise()),
            profile: Profile {
                sea_level: settings.sea_level,
                bank: courses.bank,
                blend: courses.blend,
                fall_from: courses.fall_from as i32,
                bed: shares(&courses.bed),
                banks: shares(&courses.banks),
                shown_from: courses.shown_from,
                winding: (courses.meander.reach > 0.0).then(|| Winding {
                    // Neither the nodes' draws nor the pools'.
                    seed: hash::splitmix64(seed ^ !hash::salt(&courses.salt)),
                    reach: courses.meander.reach,
                    width_from: courses.meander.width_from,
                }),
            },
            near: courses.near,
            is_read: graph.reads_fluid(),
        })
    }

    /// The whole blocks under the field `level` at each place.
    fn ground(&self, places: &[(i32, i32)]) -> Vec<i32> {
        let heights = self.heights(places);
        heights.into_iter().map(|h| h.floor() as i32).collect()
    }

    /// The field `level` at each place.
    fn heights(&self, places: &[(i32, i32)]) -> Vec<f32> {
        let mut heights = Vec::with_capacity(places.len());
        for batch in places.chunks(BATCH) {
            let at = |i: usize| batch.get(i).copied().unwrap_or_default();
            let xs: [i32; BATCH] = std::array::from_fn(|i| at(i).0);
            let zs: [i32; BATCH] = std::array::from_fn(|i| at(i).1);
            let [levels] = self.level.run(&xs, &zs);
            heights.extend(levels.iter().take(batch.len()));
        }
        heights
    }

    /// Runs the pass.
    pub(crate) fn run(&self) -> Courses {
        let side = side_of(self.grid);
        let nodes = self.nodes(side);
        let sea_level = self.sea_level.saturating_mul(LEVEL_PARTS);
        let outlets = Outlets::new(&nodes.wet, side, self.outlet_nodes);
        let flood = Flood::climb(&nodes.order, &outlets, side);
        let gathered = flood.gather(&nodes.supply);
        let levels = flood.levels(&nodes.ground, &outlets, self.max_cut, sea_level);
        let kept = flood.courses(&gathered, self.catchment, self.min_length / self.grid);

        let node_area = (self.grid * self.grid) as f32 / 1_000_000.0;
        let stop = |node: u32| {
            let i = node as usize;
            let catchment = gathered[i] as f32 / SUPPLY_PARTS * node_area;
            Stop {
                node,
                x: nodes.x[i],
                z: nodes.z[i],
                level: levels[i],
                ground: nodes.ground[i],
                catchment,
                width: self.width.sample(catchment),
                outlet: outlets.is_sea(i),
            }
        };
        let climbed = || flood.sequence().iter().copied();
        let reaches: Box<[Reach]> = climbed()
            .filter(|&node| kept[node as usize])
            .map(|node| {
                let from = stop(node);
                let mut to = stop(flood.receiver(node));
                // The sea gathers from every side: a mouth is as wide as its own course.
                if to.outlet {
                    (to.catchment, to.width) = (from.catchment, from.width);
                }
                Reach { from, to }
            })
            .collect();
        let hollows: Box<[Hollow]> = climbed()
            .filter(|&node| {
                let i = node as usize;
                // At the sea level it is only a coast lower than the field says.
                !outlets.is_sea(i) && levels[i] > nodes.ground[i].max(sea_level)
            })
            .map(|node| {
                let i = node as usize;
                Hollow {
                    node,
                    x: nodes.x[i],
                    z: nodes.z[i],
                    level: levels[i],
                    ground: nodes.ground[i],
                }
            })
            .collect();
        let blend = self.profile.blend;
        // What is laid beside a course is as far from it where it winds.
        let winding = self.profile.winding.map_or(0.0, |winding| winding.reach);
        let apart = blend + winding;
        let heights = |places: &[(i32, i32)]| self.heights(places);
        let sway = |x, z| self.sway.sample(x, z);
        let basins = Basins::new(&hollows, self.grid, blend, &self.shore, heights, sway);
        let heads = Heads {
            kinds: &self.heads,
            masks: &self.head_masks,
            seed: self.seed,
            // Not the nodes' own draws.
            salt: hash::splitmix64(self.salt),
            grid: self.grid,
            sea_level: self.sea_level,
            apart,
        };
        let pools = heads.pools(&reaches, &basins, |places| self.ground(places));
        let mut courses = Courses {
            grid: self.grid,
            reaches,
            hollows,
            pools,
            fans: Box::default(),
            lone_pools: Box::default(),
            basins,
            land: (0..side * side).filter(|&i| !outlets.is_sea(i)).count(),
        };
        // What is laid on the land as the courses leave it. What is near of these does not count: no fan is
        // where that would move the sea, nor a pool where it would move its own land.
        if self.mouths.is_empty() && self.strewn.is_empty() {
            return courses;
        }
        let near = self.near(&courses);
        let sea = |places: &[(i32, i32)]| -> Vec<bool> {
            let node = |v: i32| (v + WORLD_HALF_EXTENT).div_euclid(self.grid as i32);
            let heights = self.shaped(near.as_ref(), places);
            let places = places.iter().map(|&(x, z)| (node(x), node(z)));
            let inside = 0..side as i32;
            places
                .zip(heights)
                .map(|((column, row), [_, height])| {
                    height.floor() < self.sea_level as f32
                        && inside.contains(&column)
                        && inside.contains(&row)
                        && outlets.is_sea(column as usize + row as usize * side)
                })
                .collect()
        };
        // Distances are to straight lines, and a bend cuts the corner of two of them: a right angle by so much.
        let apart = apart + 0.3 * self.grid as f32;
        let coast = mouths::Coast {
            seed: self.seed,
            courses: &courses,
            apart,
            sea: &sea,
        };
        let fans = mouths::fans(&self.mouths, &coast);
        courses.fans = fans;
        courses.lone_pools = strewn::pools(
            &self.strewn,
            self.seed,
            &courses,
            apart,
            self.sea_level,
            |places| self.shaped(near.as_ref(), places),
        );
        courses
    }

    /// What fluid of `courses` is near, `None` when no field reads it.
    fn near(&self, courses: &Courses) -> Option<Near> {
        let near = || Near::new(courses, self.near, self.sea_level);
        self.is_read.then(near)
    }

    /// The height of the land at each place, before the courses change it and after, where what fluid is near
    /// is `near`.
    fn shaped(&self, near: Option<&Near>, places: &[(i32, i32)]) -> Vec<[f32; 2]> {
        let mut heights = Vec::with_capacity(places.len());
        for batch in places.chunks(BATCH) {
            let at = |i: usize| batch.get(i).copied().unwrap_or_default();
            let xs: [i32; BATCH] = std::array::from_fn(|i| at(i).0);
            let zs: [i32; BATCH] = std::array::from_fn(|i| at(i).1);
            let [before, after] = self.heights.run_near(&xs, &zs, &|| {
                let fluid: [[f32; 4]; BATCH] = std::array::from_fn(|i| match near {
                    Some(near) => near.at(xs[i], zs[i]),
                    None => far_from_all(self.near, self.sea_level),
                });
                std::array::from_fn(|value| fluid.map(|near| near[value]))
            });
            let both = before.into_iter().zip(after).take(batch.len());
            heights.extend(both.map(|(before, after)| [before, after]));
        }
        heights
    }

    /// Every node of the grid, row by row from the north-west.
    fn nodes(&self, side: usize) -> Nodes {
        let count = side * side;
        let (mut x, mut z) = (Vec::with_capacity(count), Vec::with_capacity(count));
        let mut wander = Vec::with_capacity(count);
        for i in 0..count {
            let (column, row) = ((i % side) as i32, (i / side) as i32);
            let draw = hash::column(self.seed, self.salt, column, row);
            let place = |cell: i32, draw: u64| -> i32 {
                let middle = cell * self.grid as i32 + self.grid as i32 / 2 - WORLD_HALF_EXTENT;
                middle + self.shift(draw)
            };
            x.push(place(column, draw & 0xFFFF));
            z.push(place(row, draw >> 16 & 0xFFFF));
            wander.push(((draw >> 32) % (self.wander + 1)) as i32);
        }
        let mut wet = Vec::with_capacity(count);
        let mut order = Vec::with_capacity(count);
        let mut ground = Vec::with_capacity(count);
        let mut supply = Vec::with_capacity(count);
        for batch in batches(count) {
            let (xs, zs) = (at(&x, &batch), at(&z, &batch));
            let [heights, orders, levels] = self.land.run(&xs, &zs);
            let supplies = match &self.supply {
                Some(program) => program.run(&xs, &zs)[0],
                None => [1.0; BATCH],
            };
            for (i, node) in batch.enumerate() {
                // A column's top block is its height's whole part (`density::Shape::surface`).
                wet.push(heights[i].floor() < self.sea_level as f32);
                order.push(parts(orders[i]) + wander[node]);
                ground.push(parts(levels[i]));
                supply.push((supplies[i].clamp(0.0, 4.0) * SUPPLY_PARTS) as u32);
            }
        }
        Nodes {
            x: x.into(),
            z: z.into(),
            wet: wet.into(),
            order: order.into(),
            ground: ground.into(),
            supply: supply.into(),
        }
    }

    /// How far a node stands from the middle of its cell, at most `scatter`.
    fn shift(&self, draw: u64) -> i32 {
        (draw % (2 * self.scatter as u64 + 1)) as i32 - self.scatter
    }
}

/// `0..count` in batches; the world's side is a multiple of [`BATCH`] nodes on every grid.
fn batches(count: usize) -> impl Iterator<Item = Range<usize>> {
    (0..count / BATCH).map(|batch| batch * BATCH..(batch + 1) * BATCH)
}

fn at(values: &[i32], batch: &Range<usize>) -> [i32; BATCH] {
    std::array::from_fn(|i| values.get(batch.start + i).copied().unwrap_or_default())
}

#[cfg(test)]
pub(crate) mod tests;
