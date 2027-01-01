//! Watercourse settings (`docs/specs/worldgen.md` step R1, ADR 0016 amended): what the one pass
//! over the whole world reads to decide where fluid runs down to the sea, how high it stands and
//! how wide it gets (`game_worldgen::Courses`), then how each course shapes the land it crosses and
//! what it springs from. A course holds the sea's fluid, another one or
//! none.
//!
//! Every shape is a setting, left out for the ordinary one: what a pack does not write stays as
//! it was when that setting did not exist.

use game_voxel::{
    BlockRegistry, WORLD_HALF_EXTENT, fluid::MAX_FLUID_LEVEL, registry::is_valid_name,
};
use serde::Deserialize;

use super::fields::{FieldGraph, MAX_FIELD_OCTAVES, MAX_SPLINE_POINTS};
use super::validate::{check_noise, check_source};
use super::{NoiseSettings, SplinePoint};
use crate::ContentError;

/// Widest course, in blocks.
pub const MAX_COURSE_WIDTH: f32 = 64.0;
/// Deepest course, in blocks.
pub const MAX_COURSE_DEPTH: f32 = 16.0;

/// How far the fluid is felt by the fields that read it, where the courses say nothing.
pub const DEFAULT_NEAR: u32 = 512;

/// Widest pool a course may spring from, in blocks from its middle to its edge.
pub const MAX_HEAD_RADIUS: f32 = 64.0;
/// Kinds of pools at most.
pub const MAX_COURSE_HEADS: usize = 16;
/// Kinds of pools that no course springs from, at most.
pub const MAX_COURSE_POOLS: usize = 16;
/// Squares that may try to have such a pool, over the whole world and all the kinds: each is so much work
/// before the first chunk.
const MAX_POOL_TRIES: f32 = 524_288.0;
/// Kinds of mouths at most.
pub const MAX_COURSE_MOUTHS: usize = 8;
/// Lobes of a pool at most: one for each direction of the compass.
pub const MAX_HEAD_LOBES: u32 = 8;
/// How far from a flooded node its fluid lies as the land says, in distances between two nodes:
/// past the middle of the widest gap between four of them. Not a setting: any nearer, dry spots
/// would show in the middle of a hollow.
pub const COURSE_SHORE_FROM: f32 = 1.05;
/// The least a gap may be closed past [`COURSE_SHORE_FROM`]: nearer, its shore is a wall.
const LEAST_CLOSING: f32 = 0.04;

/// Lengths are in blocks, areas in square kilometres (a million block columns).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseSettings {
    /// Name hashed into the world seed, unique in the file.
    pub salt: String,
    /// Distance between the pass's nodes: a power of two, 32 to 512. Halving it takes four
    /// times as long.
    #[serde(default = "default_grid")]
    pub grid: u32,
    /// How far the nodes stray from the middle of their squares, 0 to 1 of the most that keeps two
    /// courses from crossing. At 0 they stand in rows, and courses run along a grid.
    #[serde(default = "default_scatter")]
    pub scatter: f32,
    /// What courses hold: the sea's fluid where left out.
    #[serde(default)]
    pub fluid: CourseFluid,
    /// The field deciding where fluid goes: it runs around what is high in it.
    pub order: String,
    /// The field giving the height a course runs at, where it need not cut or fill.
    pub level: String,
    /// A field: how much fluid each place gives, 0 to 4, 1 where left out. A dry land feeds
    /// fewer courses.
    #[serde(default)]
    pub supply: Option<String>,
    /// Fluid under the sea level is sea where it covers at least this area, or meets the world's
    /// edge. Courses end only there.
    pub outlet_area: f32,
    /// Blocks of chance added to `order`, 0 to 64: without it courses run straight over smooth
    /// land.
    pub wander: f32,
    /// How deep a course may cut under `level` to leave a hollow, 0 to 64: what is deeper fills
    /// up instead.
    pub max_cut: f32,
    /// The area feeding a course where it begins.
    pub catchment: f32,
    /// Shorter courses, and shorter branches of a course, are left out.
    pub min_length: u32,
    /// Width by the area feeding the course: a curve through these points (`x` the area, `y` the
    /// width, 1 to 64).
    pub width: Vec<SplinePoint>,
    /// Depth in the middle, 1 to 16, by the area feeding the course, as `width`. It comes down to
    /// one block along the edges.
    pub depth: Vec<SplinePoint>,
    /// The bed's cross-section: a curve through these points, `x` from the middle (0) to the edge
    /// (1), `y` how much of the depth is there, 0 to 1. Left out, a round bed.
    #[serde(default)]
    pub bed: Vec<SplinePoint>,
    /// How many blocks the land stands over the fluid right beside it, 0 to 8. A ramp stands one
    /// block over its lower side: with less than 1 it shows over the bank.
    #[serde(default = "default_bank")]
    pub bank: f32,
    /// How far from its edges a course shapes the land, 4 to 64 blocks: cut where it is higher,
    /// raised where it is lower. Short, and it runs in a trench.
    #[serde(default = "default_blend")]
    pub blend: f32,
    /// How the land comes to its banks over `blend`: a curve through these points, `x` from the
    /// edge (0) to `blend` blocks away (1), `y` how much of the land is the course's there, from 1
    /// (level with the bank) to 0 (untouched), which the last point must be. Left out, a smooth
    /// slope. `[(x: 0.3, y: 1), (x: 0.4, y: 0)]` is a flat valley between two cliffs.
    #[serde(default)]
    pub banks: Vec<SplinePoint>,
    /// The longest a step of one block is drawn out into sloping fluid, 1 to 7 cells, as far as
    /// the fluid's own `drop_off` goes. 1 keeps every step short.
    #[serde(default = "default_ramp")]
    pub ramp: u32,
    /// Where the land drops at least so many blocks over 8, the course falls at once, 2 to 64;
    /// below, a block at a time.
    #[serde(default = "default_fall_from")]
    pub fall_from: u32,
    /// Seen from afar, where one block column in many is drawn, courses at least this wide show as
    /// wide as what is drawn, 1 to 64 blocks; narrower ones may be missed.
    #[serde(default = "default_shown_from")]
    pub shown_from: f32,
    /// How a slow course winds. Left out, it goes straight from bend to bend.
    #[serde(default)]
    pub meander: CourseMeander,
    /// How far from the fluid a field still knows of it (`course(distance)`), 64 to 1024 blocks: as far as
    /// what it makes of the land may reach.
    #[serde(default = "default_near")]
    pub near: u32,
    /// The shores of the hollows that fill up.
    #[serde(default)]
    pub shore: CourseShore,
    /// What courses spring from: each beginning takes the first of these kinds of pools
    /// ([`course_heads`]) whose chance falls to it and that has room there. None, and a course
    /// begins by itself.
    #[serde(default)]
    pub heads: Vec<CourseHead>,
    /// Pools that no course springs from, strewn over the land once the courses are found: each where there
    /// is room, away from all other fluid.
    #[serde(default)]
    pub pools: Vec<CoursePool>,
    /// What a wide course becomes where it comes to the sea: each mouth takes the first of these kinds
    /// ([`course_mouths`]) that it is wide enough for, whose chance falls to it and that has room there. None,
    /// and it ends as wide as it came.
    #[serde(default)]
    pub mouths: Vec<CourseMouth>,
}

/// What the courses, their pools and the hollows hold.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CourseFluid {
    /// The sea's, none in a world without a sea.
    #[default]
    Sea,
    /// Nothing: dry beds. The sea still comes up those that lie under its level.
    Dry,
    /// A block with the `fluid` trait, by name. Where it would meet a sea of another fluid, a
    /// course ends against a bank of land, one block before.
    Block(String),
}

/// How a course winds where it does not go down: to one side then to the other, between two places where it would
/// have bent anyway. Where it goes down it stays straight.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CourseMeander {
    /// The farthest it strays, 0 to 24 blocks. 0, and it does not.
    pub reach: f32,
    /// The least width of a course that winds, 1 to 64 blocks.
    pub width_from: f32,
}

impl Default for CourseMeander {
    fn default() -> Self {
        Self {
            reach: 0.0,
            width_from: 1.0,
        }
    }
}

/// The shores of the hollows that fill up. On the smooth slopes of the field `level` they would
/// be drawn with a ruler: a noise moves them.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CourseShore {
    /// How many blocks the bed strays up and down from the field `level`, 0 to 16: bays and
    /// islets.
    pub uneven: f32,
    /// Wavelength of that noise, in blocks; the courses' `grid` where left out.
    pub period: Option<f32>,
    /// 1 to 16.
    pub octaves: u32,
    /// Amplitude factor from one octave to the next, 0 to 2.
    pub gain: f32,
    /// Frequency factor from one octave to the next, 1 to 4.
    pub lacunarity: f32,
    /// Where the land leaves a gap too narrow for the pass to see, the fluid ends that far from
    /// the last flooded node, at most 3 times the distance between two nodes; at least 1.1 once
    /// `gap_uneven` is taken off.
    pub gap: f32,
    /// How much that distance strays, by the same noise.
    pub gap_uneven: f32,
    /// How gently the land then rises out of the fluid: blocks across for each block up, 1 to 64.
    pub rise: f32,
}

impl Default for CourseShore {
    fn default() -> Self {
        Self {
            uneven: 1.0,
            period: None,
            octaves: 2,
            gain: 0.5,
            lacunarity: 2.0,
            gap: 1.3,
            gap_uneven: 0.2,
            rise: 8.0,
        }
    }
}

impl CourseSettings {
    /// The noise of its shores. Its salt comes from the courses' own.
    #[must_use]
    pub fn shore_noise(&self) -> NoiseSettings {
        NoiseSettings {
            salt: format!("{}/shore", self.salt),
            period: self.shore.period.unwrap_or(self.grid as f32),
            octaves: self.shore.octaves,
            gain: self.shore.gain,
            lacunarity: self.shore.lacunarity,
        }
    }
}

/// The kinds of pools in the order they are tried: the highest priority first, then as listed.
#[must_use]
pub fn course_heads(heads: &[CourseHead]) -> Vec<&CourseHead> {
    let mut order: Vec<&CourseHead> = heads.iter().collect();
    order.sort_by_key(|head| std::cmp::Reverse(head.priority));
    order
}

/// The kinds of pools that stand alone in the order they are laid: the highest priority first, then by name.
#[must_use]
pub fn course_pools(pools: &[CoursePool]) -> Vec<&CoursePool> {
    let mut order: Vec<&CoursePool> = pools.iter().collect();
    order.sort_by(|a, b| {
        let by_priority = b.priority.cmp(&a.priority);
        by_priority.then_with(|| a.name.cmp(&b.name))
    });
    order
}

/// A kind of pool that courses spring from, right upstream of where they begin.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseHead {
    /// `namespace:name`, unique: what another pack replaces or removes it by. A kind without one
    /// stays as it is.
    #[serde(default)]
    pub name: String,
    /// -1000 to 1000: the kinds of a higher priority are tried first.
    #[serde(default)]
    pub priority: i32,
    /// How many of the beginnings left by the kinds before it may get one, 0 to 1.
    #[serde(default = "default_chance")]
    pub chance: f32,
    /// The smallest and the largest, from the middle to the farthest edge, 3 to 64 blocks. The
    /// smallest is tried where a larger one has no room.
    pub radius: (f32, f32),
    /// In the middle, 1 to 16 blocks.
    pub depth: f32,
    /// How far from the fluid the land under the pool and at its edge may stand, in the field
    /// `level`, 0 to 64 blocks. A wide pool wants flat land, or it stands on a dam or in a pit.
    pub uneven: f32,
    /// Rounded ends its middle stretches to, 0 to 8, each in a direction of its own. 0, and it is
    /// round.
    #[serde(default = "default_lobes")]
    pub lobes: u32,
    /// The smallest and the largest radius of a lobe, 0.05 to 1 of the pool's.
    #[serde(default = "default_lobe_radius")]
    pub lobe_radius: (f32, f32),
    /// How deep a lobe is, 0 to 1 of the middle; one block at least.
    #[serde(default = "default_lobe_depth")]
    pub lobe_depth: f32,
    /// The radius of its middle, 0.05 to 1 of its own: small, and its lobes are arms.
    #[serde(default = "default_core")]
    pub core: f32,
    /// A field without `course`: a course may begin so where it is above 0. Left out, anywhere.
    #[serde(default, rename = "where")]
    pub mask: Option<String>,
}

/// A kind of pool that no course springs from nor leaves: one at most in each square of `cell` blocks, where
/// the land lets it. It stands one block under the lowest of the land it covers.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoursePool {
    /// `namespace:name`, unique among the pools and the heads: what another pack replaces or removes it by,
    /// and what its places are drawn from: renamed, it lies elsewhere.
    pub name: String,
    /// -1000 to 1000: where two would be too near each other, the one of the higher priority is there, then
    /// the first by name.
    #[serde(default)]
    pub priority: i32,
    /// The side of the squares, 128 to 1024 blocks, a power of two. Over all the kinds at most 524,288 squares
    /// try (`chance`): as many as two kinds of 128 blocks with a chance of 1.
    pub cell: u32,
    /// How many of the squares try to have one, 0 to 1.
    #[serde(default = "default_chance")]
    pub chance: f32,
    /// A field without `course`: its middle only lies where it is above 0. Left out, anywhere.
    #[serde(default, rename = "where")]
    pub mask: Option<String>,
    /// The smallest and the largest, from the middle to the farthest edge, 3 to 64 blocks. The
    /// smallest is tried where a larger one has no room.
    pub radius: (f32, f32),
    /// In the middle, 1 to 16 blocks.
    pub depth: f32,
    /// How many blocks the land may rise from the lowest place under the pool and at its edge to the highest,
    /// 0 to 64. A wide pool wants flat land, or it lies in a pit.
    pub uneven: f32,
    /// As those of a head (`CourseHead`).
    #[serde(default = "default_lobes")]
    pub lobes: u32,
    /// As those of a head.
    #[serde(default = "default_lobe_radius")]
    pub lobe_radius: (f32, f32),
    /// As that of a head.
    #[serde(default = "default_lobe_depth")]
    pub lobe_depth: f32,
    /// As that of a head.
    #[serde(default = "default_core")]
    pub core: f32,
}

impl CoursePool {
    /// The same pool at the beginning of a course: its shape is made and checked as one.
    #[must_use]
    pub fn as_head(&self) -> CourseHead {
        CourseHead {
            name: self.name.clone(),
            priority: self.priority,
            chance: self.chance,
            radius: self.radius,
            depth: self.depth,
            uneven: self.uneven,
            lobes: self.lobes,
            lobe_radius: self.lobe_radius,
            lobe_depth: self.lobe_depth,
            core: self.core,
            mask: self.mask.clone(),
        }
    }
}

/// The kinds of mouths in the order they are tried: the highest priority first, then by name.
#[must_use]
pub fn course_mouths(mouths: &[CourseMouth]) -> Vec<&CourseMouth> {
    let mut order: Vec<&CourseMouth> = mouths.iter().collect();
    order.sort_by(|a, b| {
        let by_priority = b.priority.cmp(&a.priority);
        by_priority.then_with(|| a.name.cmp(&b.name))
    });
    order
}

/// A kind of mouth: the course parts in several arms, each on a tongue of low land it lays in the sea.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseMouth {
    /// `namespace:name`, unique among the mouths, the pools and the heads: what another pack replaces or removes
    /// it by, and what its arms are drawn from: renamed, they run elsewhere.
    pub name: String,
    /// -1000 to 1000: the kinds of a higher priority are tried first, then the first by name.
    #[serde(default)]
    pub priority: i32,
    /// How many of the mouths left by the kinds before it may be one, 0 to 1.
    #[serde(default = "default_chance")]
    pub chance: f32,
    /// A field without `course`: a mouth may be so where it is above 0. Left out, anywhere.
    #[serde(default, rename = "where")]
    pub mask: Option<String>,
    /// The least width of a course that parts so, 1 to 64 blocks.
    pub width_from: f32,
    /// How long the arms are, the shortest and the longest, 64 to 512 blocks. The shortest is tried where
    /// longer ones have no room.
    pub reach: (f32, f32),
    /// How many arms, the fewest and the most, 2 to 7. An arm that does not reach the open sea is left out; with
    /// fewer than the fewest the mouth stays whole.
    pub arms: (u32, u32),
    /// How wide an arm is, 0.2 to 1 of its course; 3 blocks at least.
    #[serde(default = "default_arm_width")]
    pub arm_width: f32,
    /// In the middle of an arm, 1 to 16 blocks.
    pub depth: f32,
    /// How high the land along the arms stands over the sea, 0 to 4 blocks.
    pub rise: f32,
    /// How far that land goes on each side of an arm, 0.05 to 0.4 of the arm's length. Narrow, and the sea
    /// comes in between the arms.
    #[serde(default = "default_spread")]
    pub spread: f32,
}

fn default_arm_width() -> f32 {
    0.5
}

fn default_spread() -> f32 {
    0.2
}

fn default_chance() -> f32 {
    1.0
}

fn default_lobes() -> u32 {
    3
}

fn default_lobe_radius() -> (f32, f32) {
    (0.3, 0.55)
}

fn default_lobe_depth() -> f32 {
    0.7
}

fn default_core() -> f32 {
    0.6
}

pub(super) fn default_scatter() -> f32 {
    1.0
}

pub(super) fn default_shown_from() -> f32 {
    6.0
}

pub(super) fn default_near() -> u32 {
    DEFAULT_NEAR
}

pub(super) fn default_grid() -> u32 {
    64
}

pub(super) fn default_bank() -> f32 {
    1.0
}

pub(super) fn default_blend() -> f32 {
    24.0
}

pub(super) fn default_ramp() -> u32 {
    7
}

pub(super) fn default_fall_from() -> u32 {
    4
}

/// Pushes every violation; `graph` is the settings' own, `None` when it is refused (its errors
/// are already listed).
pub(super) fn validate(
    courses: &CourseSettings,
    graph: Option<&FieldGraph>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    if let CourseFluid::Block(fluid) = &courses.fluid {
        check_source(errors, "courses.fluid".into(), fluid, registry);
    }
    check_shore(courses, errors);
    check_pools(courses, errors);
    check_mouths(courses, errors);
    for (what, points, last) in [
        ("bed", &courses.bed, None),
        ("banks", &courses.banks, Some(0.0)),
    ] {
        if !points.is_empty() {
            shares(points, last, what, errors);
        }
    }
    let mut refuse = |what: &str, expected: &'static str| {
        errors.push(ContentError::OutOfRange {
            at: format!("courses.{what}"),
            expected,
        });
    };
    if !(courses.grid.is_power_of_two() && (32..=512).contains(&courses.grid)) {
        refuse("grid", "32, 64, 128, 256 or 512");
    }
    // Ranges refuse a number that is none.
    if !(0.0..=1000.0).contains(&courses.outlet_area) {
        refuse("outlet_area", "0 to 1000 square kilometres");
    }
    if !(0.0..=64.0).contains(&courses.wander) {
        refuse("wander", "0 to 64 blocks");
    }
    if !(0.0..=64.0).contains(&courses.max_cut) {
        refuse("max_cut", "0 to 64 blocks");
    }
    if !(0.01..=1000.0).contains(&courses.catchment) {
        refuse("catchment", "0.01 to 1000 square kilometres");
    }
    if courses.min_length > 65_536 {
        refuse("min_length", "at most 65536 blocks");
    }
    if !(0.0..=8.0).contains(&courses.bank) {
        refuse("bank", "0 to 8 blocks");
    }
    if !(4.0..=64.0).contains(&courses.blend) {
        refuse("blend", "4 to 64 blocks");
    }
    if !(1..=u32::from(MAX_FLUID_LEVEL)).contains(&courses.ramp) {
        refuse("ramp", "1 to 7 cells");
    }
    if !(2..=64).contains(&courses.fall_from) {
        refuse("fall_from", "2 to 64 blocks");
    }
    if !(0.0..=1.0).contains(&courses.scatter) {
        refuse("scatter", "0 to 1");
    }
    if !(0.0..=24.0).contains(&courses.meander.reach) {
        refuse("meander.reach", "0 to 24 blocks");
    }
    if !(1.0..=MAX_COURSE_WIDTH).contains(&courses.meander.width_from) {
        refuse("meander.width_from", "1 to 64 blocks");
    }
    if !(64..=1024).contains(&courses.near) {
        refuse("near", "64 to 1024 blocks");
    }
    if !(1.0..=MAX_COURSE_WIDTH).contains(&courses.shown_from) {
        refuse("shown_from", "1 to 64 blocks");
    }
    by_area(
        &courses.width,
        MAX_COURSE_WIDTH,
        "width",
        "areas from 0 and widths from 1 to 64 blocks",
        errors,
    );
    by_area(
        &courses.depth,
        MAX_COURSE_DEPTH,
        "depth",
        "areas from 0 and depths from 1 to 16 blocks",
        errors,
    );
    if let Some(graph) = graph {
        check_ways(courses, graph, errors);
        check_masks(courses, graph, errors);
    }
}

/// The fields the courses are found with.
fn check_ways(courses: &CourseSettings, graph: &FieldGraph, errors: &mut Vec<ContentError>) {
    let mut read = Vec::new();
    for (what, field) in [
        ("order", Some(&courses.order)),
        ("level", Some(&courses.level)),
        ("supply", courses.supply.as_ref()),
    ] {
        let Some(field) = field else {
            continue;
        };
        match graph.field(field) {
            Some(node) => {
                read.push(node);
                if graph.rank(node) > 1 {
                    errors.push(ContentError::OutOfRange {
                        at: format!("courses.{what}"),
                        expected: "a field without `course`: it says where the fluid goes",
                    });
                }
            }
            None => errors.push(ContentError::UnknownName {
                at: format!("courses.{what}"),
                kind: "field",
                name: field.clone(),
            }),
        }
    }
    if graph.octaves_behind(&read) > MAX_FIELD_OCTAVES {
        errors.push(ContentError::OutOfRange {
            at: "courses".into(),
            expected: "at most 48 noise octaves behind its fields",
        });
    }
}

/// The fields that say where each kind of head, of pool and of mouth may be.
fn check_masks(courses: &CourseSettings, graph: &FieldGraph, errors: &mut Vec<ContentError>) {
    let heads = courses.heads.iter().map(|head| head.mask.as_ref());
    let pools = courses.pools.iter().map(|pool| pool.mask.as_ref());
    let heads = heads.enumerate().map(|(i, field)| ("heads", i, field));
    let pools = pools.enumerate().map(|(i, field)| ("pools", i, field));
    let mouths = courses.mouths.iter().map(|mouth| mouth.mask.as_ref());
    let mouths = mouths.enumerate().map(|(i, field)| ("mouths", i, field));
    for (list, i, field) in heads.chain(pools).chain(mouths) {
        let Some(field) = field else {
            continue;
        };
        let at = format!("courses.{list}[{i}].where");
        let refused = match graph.field(field) {
            None => ContentError::UnknownName {
                at,
                kind: "field",
                name: field.clone(),
            },
            Some(node) if graph.rank(node) > 1 => ContentError::OutOfRange {
                at,
                expected: "a field without `course`: it says where there is fluid",
            },
            Some(node) if graph.octaves_behind(&[node]) > MAX_FIELD_OCTAVES => {
                ContentError::OutOfRange {
                    at,
                    expected: "at most 48 noise octaves behind it",
                }
            }
            Some(_) => continue,
        };
        errors.push(refused);
    }
}

fn check_shore(courses: &CourseSettings, errors: &mut Vec<ContentError>) {
    let shore = &courses.shore;
    // The grid's own mistake is said once.
    if shore.period.is_some() || courses.grid > 0 {
        check_noise(
            errors,
            |what| format!("courses.shore.{what}"),
            &courses.shore_noise(),
        );
    }
    let mut refuse = |what: &str, expected| {
        errors.push(ContentError::OutOfRange {
            at: format!("courses.shore.{what}"),
            expected,
        });
    };
    if !(0.0..=MAX_COURSE_DEPTH).contains(&shore.uneven) {
        refuse("uneven", "0 to 16 blocks");
    }
    let nearest = shore.gap - shore.gap_uneven;
    let farthest = shore.gap + shore.gap_uneven;
    if !(shore.gap_uneven >= 0.0 && nearest >= COURSE_SHORE_FROM + LEAST_CLOSING && farthest <= 3.0)
    {
        refuse(
            "gap",
            "at least 1.1 once `gap_uneven` is taken off, at most 3 once it is added",
        );
    }
    if !(1.0..=64.0).contains(&shore.rise) {
        refuse("rise", "1 to 64 blocks");
    }
}

/// The kinds of pools, those that courses spring from and those that stand alone: one name, one kind.
fn check_pools(courses: &CourseSettings, errors: &mut Vec<ContentError>) {
    for (list, count, most) in [
        ("heads", courses.heads.len(), MAX_COURSE_HEADS),
        ("pools", courses.pools.len(), MAX_COURSE_POOLS),
    ] {
        if count > most {
            errors.push(ContentError::OutOfRange {
                at: format!("courses.{list}"),
                expected: "at most 16 kinds",
            });
        }
    }
    for (i, pool) in courses.pools.iter().enumerate() {
        if !(pool.cell.is_power_of_two() && (128..=1024).contains(&pool.cell)) {
            errors.push(ContentError::OutOfRange {
                at: format!("courses.pools[{i}].cell"),
                expected: "128, 256, 512 or 1024",
            });
        }
        if pool.name.is_empty() {
            errors.push(ContentError::InvalidId {
                at: format!("courses.pools[{i}].name"),
                name: String::new(),
            });
        }
    }
    let tries = courses.pools.iter().filter(|pool| pool.cell >= 128);
    let tries = tries.map(|pool| {
        let side = (2 * WORLD_HALF_EXTENT) as f32 / pool.cell as f32;
        side * side * pool.chance.clamp(0.0, 1.0)
    });
    if tries.sum::<f32>() > MAX_POOL_TRIES {
        errors.push(ContentError::OutOfRange {
            at: "courses.pools".into(),
            expected: "at most 524,288 squares that try, over all the kinds: larger cells or smaller chances",
        });
    }
    let alone: Vec<CourseHead> = courses.pools.iter().map(CoursePool::as_head).collect();
    let mut names = std::collections::BTreeSet::new();
    let heads = courses.heads.iter().enumerate().map(|kind| ("heads", kind));
    let alone = alone.iter().enumerate().map(|kind| ("pools", kind));
    for (list, (i, head)) in heads.chain(alone) {
        let at = |what: &str| format!("courses.{list}[{i}].{what}");
        if !head.name.is_empty() {
            if !is_valid_name(&head.name) {
                errors.push(ContentError::InvalidId {
                    at: at("name"),
                    name: head.name.clone(),
                });
            } else if !names.insert(head.name.as_str()) {
                errors.push(ContentError::DuplicateId {
                    at: at("name"),
                    name: head.name.clone(),
                });
            }
        }
        let mut refuse = |what: &str, expected| {
            errors.push(ContentError::OutOfRange {
                at: at(what),
                expected,
            });
        };
        if !(-1000..=1000).contains(&head.priority) {
            refuse("priority", "-1000 to 1000");
        }
        if !(0.0..=1.0).contains(&head.chance) {
            refuse("chance", "0 to 1");
        }
        let within = |(least, most): (f32, f32), range: std::ops::RangeInclusive<f32>| {
            range.contains(&least) && range.contains(&most) && least <= most
        };
        if !within(head.radius, 3.0..=MAX_HEAD_RADIUS) {
            refuse("radius", "3 to 64 blocks, the smallest first");
        }
        if !(1.0..=MAX_COURSE_DEPTH).contains(&head.depth) {
            refuse("depth", "1 to 16 blocks");
        }
        if !(0.0..=64.0).contains(&head.uneven) {
            refuse("uneven", "0 to 64 blocks");
        }
        if head.lobes > MAX_HEAD_LOBES {
            refuse("lobes", "0 to 8");
        }
        if !within(head.lobe_radius, 0.05..=1.0) {
            refuse("lobe_radius", "0.05 to 1 of the radius, the smallest first");
        }
        if !(0.0..=1.0).contains(&head.lobe_depth) {
            refuse("lobe_depth", "0 to 1 of the depth");
        }
        if !(0.05..=1.0).contains(&head.core) {
            refuse("core", "0.05 to 1 of the radius");
        }
    }
}

/// Their names are those of no pool.
fn check_mouths(courses: &CourseSettings, errors: &mut Vec<ContentError>) {
    let mut refuse = |at: String, expected| errors.push(ContentError::OutOfRange { at, expected });
    if courses.mouths.len() > MAX_COURSE_MOUTHS {
        refuse("courses.mouths".into(), "at most 8 kinds");
    }
    for (i, mouth) in courses.mouths.iter().enumerate() {
        let mut refuse =
            |what: &str, expected| refuse(format!("courses.mouths[{i}].{what}"), expected);
        if !(-1000..=1000).contains(&mouth.priority) {
            refuse("priority", "-1000 to 1000");
        }
        if !(0.0..=1.0).contains(&mouth.chance) {
            refuse("chance", "0 to 1");
        }
        if !(1.0..=MAX_COURSE_WIDTH).contains(&mouth.width_from) {
            refuse("width_from", "1 to 64 blocks");
        }
        let (least, most) = mouth.reach;
        if !(least >= 64.0 && most <= 512.0 && least <= most) {
            refuse("reach", "64 to 512 blocks, the shortest first");
        }
        let (least, most) = mouth.arms;
        if !(least >= 2 && most <= 7 && least <= most) {
            refuse("arms", "2 to 7, the fewest first");
        }
        if !(0.2..=1.0).contains(&mouth.arm_width) {
            refuse("arm_width", "0.2 to 1 of the course's width");
        }
        if !(1.0..=MAX_COURSE_DEPTH).contains(&mouth.depth) {
            refuse("depth", "1 to 16 blocks");
        }
        if !(0.0..=4.0).contains(&mouth.rise) {
            refuse("rise", "0 to 4 blocks");
        }
        if !(0.05..=0.4).contains(&mouth.spread) {
            refuse("spread", "0.05 to 0.4 of the length");
        }
    }
    let heads = courses.heads.iter().map(|head| head.name.as_str());
    let pools = courses.pools.iter().map(|pool| pool.name.as_str());
    let mut names: std::collections::BTreeSet<&str> = heads.chain(pools).collect();
    for (i, mouth) in courses.mouths.iter().enumerate() {
        let (at, name) = (format!("courses.mouths[{i}].name"), mouth.name.clone());
        if !is_valid_name(&mouth.name) {
            errors.push(ContentError::InvalidId { at, name });
        } else if !names.insert(mouth.name.as_str()) {
            errors.push(ContentError::DuplicateId { at, name });
        }
    }
}

/// A curve from 0 to 1 over 0 to 1, whose last point must be at `last`.
fn shares(points: &[SplinePoint], last: Option<f32>, what: &str, errors: &mut Vec<ContentError>) {
    let at = || format!("courses.{what}");
    let unit = 0.0..=1.0;
    let mut refuse = |expected| errors.push(ContentError::OutOfRange { at: at(), expected });
    if points.len() > MAX_SPLINE_POINTS {
        refuse("at most 64 points");
    }
    if !points
        .iter()
        .all(|p| unit.contains(&p.x) && unit.contains(&p.y))
    {
        refuse("points from 0 to 1");
    } else if last.is_some_and(|last| points.last().is_some_and(|p| p.y != last)) {
        // Past it the land knows nothing of the course.
        refuse("a last point at 0: the land as it was");
    }
    increasing(points, what, errors);
}

/// A curve of sizes, 1 to `largest`, by the area feeding a course.
fn by_area(
    points: &[SplinePoint],
    largest: f32,
    what: &str,
    expected: &'static str,
    errors: &mut Vec<ContentError>,
) {
    let at = || format!("courses.{what}");
    if points.is_empty() || points.len() > MAX_SPLINE_POINTS {
        errors.push(ContentError::OutOfRange {
            at: at(),
            expected: "1 to 64 points",
        });
    }
    if !points
        .iter()
        .all(|p| (0.0..=1_000_000.0).contains(&p.x) && (1.0..=largest).contains(&p.y))
    {
        errors.push(ContentError::OutOfRange { at: at(), expected });
    }
    increasing(points, what, errors);
}

fn increasing(points: &[SplinePoint], what: &str, errors: &mut Vec<ContentError>) {
    if let Some(i) = points.windows(2).position(|w| w[0].x >= w[1].x) {
        errors.push(ContentError::SplineNotIncreasing {
            at: format!("courses.{what}"),
            index: i + 1,
        });
    }
}

#[cfg(test)]
mod tests;
