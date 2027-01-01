//! The pass on the frozen land: the same on every run, never uphill, never crossing.

use game_content::worldgen::{
    CourseFluid, CourseSettings, CourseShore, SplinePoint, WorldgenSettings,
};
use game_voxel::BlockPos;

use super::*;
use crate::WorldGenerator;
use crate::tests::{registry, settings};

pub(super) mod relief;

/// The frozen land's courses on a coarse grid.
pub(super) fn with(change: impl FnOnce(&mut CourseSettings)) -> WorldgenSettings {
    let point = |x, y| SplinePoint { x, y };
    let mut courses = CourseSettings {
        salt: "t:courses".into(),
        grid: 256,
        scatter: 1.0,
        fluid: CourseFluid::Sea,
        order: "core:base_height".into(),
        level: "core:base_height".into(),
        supply: None,
        outlet_area: 1.0,
        wander: 4.0,
        max_cut: 8.0,
        catchment: 0.5,
        min_length: 512,
        width: vec![point(0.5, 3.0), point(64.0, 30.0)],
        depth: vec![point(0.5, 1.0), point(64.0, 5.0)],
        bed: Vec::new(),
        bank: 1.0,
        blend: 24.0,
        banks: Vec::new(),
        ramp: 7,
        fall_from: 4,
        shown_from: 6.0,
        meander: game_content::worldgen::CourseMeander::default(),
        near: game_content::worldgen::DEFAULT_NEAR,
        shore: CourseShore::default(),
        heads: Vec::new(),
        pools: Vec::new(),
        mouths: Vec::new(),
    };
    change(&mut courses);
    WorldgenSettings {
        courses: Some(courses),
        ..settings()
    }
}

pub(super) fn courses(seed: u64, settings: &WorldgenSettings) -> Courses {
    WorldGenerator::new(seed, settings, &registry())
        .unwrap()
        .courses()
        .unwrap()
}

#[test]
fn a_land_without_the_setting_has_no_course() {
    let generator = WorldGenerator::new(42, &settings(), &registry()).unwrap();
    assert_eq!(generator.courses(), None);
}

#[test]
fn two_runs_agree_and_a_seed_changes_them() {
    let settings = with(|_| {});
    let found = courses(42, &settings);
    assert!(found.reaches().len() > 100, "{}", found.reaches().len());
    assert_eq!(courses(42, &settings), found);
    assert_ne!(courses(43, &settings), found);
}

#[test]
fn a_course_runs_down_to_the_sea_and_only_grows() {
    let settings = with(|_| {});
    let found = courses(42, &settings);
    let sea_level = settings.sea_level * LEVEL_PARTS;
    let mut below = std::collections::BTreeMap::new();
    for reach in found.reaches() {
        let Reach { from, to } = reach;
        assert!(from.level >= to.level && to.level >= sea_level, "{reach:?}");
        assert!(from.catchment <= to.catchment && from.width <= to.width);
        assert!(from.level >= from.ground - 8 * LEVEL_PARTS, "{reach:?}");
        assert!(!from.outlet);
        // Its lower reach was given before it, and it goes on from where that one starts.
        assert!(to.outlet || below.contains_key(&to.node), "{reach:?} hangs");
        assert!(below.insert(from.node, *from).is_none(), "two ways down");
        for stop in [from, to] {
            assert!(BlockPos::new(stop.x, 0, stop.z).is_in_world());
        }
    }
}

/// What a node draws moves it without ever turning three neighbours over: straight reaches
/// between nodes that did not cross on the grid do not cross in the world.
#[test]
fn moved_nodes_keep_their_turn() {
    for grid in [32, 64, 512] {
        let settings = with(|courses| courses.grid = grid);
        let graph = settings.field_graph().unwrap();
        let plan = CoursePlan::new(1, &settings, &graph).unwrap();
        let shifts: Vec<i32> = (0..4096).map(|draw| plan.shift(draw)).collect();
        let (low, high) = (shifts.iter().min().unwrap(), shifts.iter().max().unwrap());
        assert_eq!((-low, *high), (grid as i32 / 4 - 1, grid as i32 / 4 - 1));
        // The worst corners of three nodes of one square.
        let corner = [*low, *high];
        for o in corner.iter().flat_map(|x| corner.map(move |z| (*x, z))) {
            for q in corner.iter().flat_map(|x| corner.map(move |z| (*x, z))) {
                for u in corner.iter().flat_map(|x| corner.map(move |z| (*x, z))) {
                    let grid = grid as i32;
                    let (qx, qz) = (grid + q.0 - o.0, grid + q.1 - o.1);
                    let (ux, uz) = (grid + u.0 - o.0, u.1 - o.1);
                    assert!(qx * uz - qz * ux < 0, "{grid}: {o:?} {q:?} {u:?}");
                }
            }
        }
    }
}

/// Without scatter the nodes stand in rows, in the middle of their squares.
#[test]
fn nodes_stray_as_far_as_the_settings_say() {
    for (scatter, farthest) in [(0.0, 0), (0.5, 31), (1.0, 63)] {
        let settings = with(|courses| courses.scatter = scatter);
        let graph = settings.field_graph().unwrap();
        let plan = CoursePlan::new(1, &settings, &graph).unwrap();
        let shifts = (0..4096).map(|draw| plan.shift(draw).abs());
        assert_eq!(shifts.max(), Some(farthest), "{scatter}");
    }
}

#[test]
fn a_dry_land_feeds_fewer_courses() {
    let settings = with(|_| {});
    let dry = with(|courses| courses.supply = Some("core:quarter".into()));
    let dry = WorldgenSettings {
        fields: [(
            "core:quarter".into(),
            game_content::worldgen::FieldNode::Const(0.25),
        )]
        .into_iter()
        .chain(settings.fields.clone())
        .collect(),
        ..dry
    };
    let (wet, dry) = (courses(42, &settings), courses(42, &dry));
    assert!(dry.reaches().len() * 3 < wet.reaches().len() * 2);
}

/// Held by its hash: the courses of a world are part of its land.
#[test]
fn the_pass_is_pinned() {
    let found = courses(42, &with(|_| {}));
    let mut hash = found.land() as u64;
    let mut mix = |value: u64| hash = crate::splitmix64(hash ^ value);
    for reach in found.reaches() {
        for stop in [reach.from, reach.to] {
            mix(u64::from(stop.node));
            mix(stop.x as u32 as u64);
            mix(stop.z as u32 as u64);
            mix(stop.level as u32 as u64);
            mix(u64::from(stop.width.to_bits()));
        }
    }
    for hollow in found.hollows() {
        mix(u64::from(hollow.node));
        mix(hollow.level as u32 as u64);
    }
    assert_eq!(hash, GOLDEN, "{hash:#018x}");
}

const GOLDEN: u64 = 0xecfc_513f_7056_26cc;

/// Courses 8 to 12 wide, above the sea: the middles of some reaches, which lie on the curve.
pub(crate) fn wide() -> (WorldgenSettings, Vec<(i32, i32)>) {
    let point = |x, y| SplinePoint { x, y };
    let mut settings = with(|c| c.width = vec![point(0.5, 8.0), point(64.0, 12.0)]);
    // The frozen land lies low: a deeper sea leaves its courses high above it.
    settings.sea_level = -40;
    let middles = courses(42, &settings)
        .reaches()
        .iter()
        .filter(|reach| reach.to.level > (settings.sea_level + 2) * LEVEL_PARTS)
        .step_by(7)
        .take(60)
        .map(|reach| {
            (
                (reach.from.x + reach.to.x) / 2,
                (reach.from.z + reach.to.z) / 2,
            )
        })
        .collect();
    (settings, middles)
}

/// Who reads one column in 16 (a far tile) or in 171 (the whole world in a picture) still sees
/// every course, a sample wide at least: along each line of samples that a course crosses, one
/// of the samples beside it shows it. A hollow is never shown wider than it is.
#[test]
fn a_course_shows_to_who_reads_one_column_in_many() {
    let (settings, middles) = wide();
    let generator = WorldGenerator::new(42, &settings, &registry()).unwrap();
    let found = courses(42, &settings);
    let sea = settings.sea_level;
    assert!(middles.len() > 30, "{}", middles.len());
    for spacing in [16, 64, 171] {
        let sample = |v: i32| v.div_euclid(spacing) * spacing + spacing / 2;
        let shows =
            |x, z, shown| generator.sampler.estimate_shown(x, z, shown).course_level > Some(sea);
        let (mut lines, mut unwidened) = (0, 0);
        for &(x, z) in &middles {
            let z = sample(z);
            let mut line = x - 2 * spacing..x + 2 * spacing;
            let Some(x) = line.find(|&x| shows(x, z, 0.0) && !found.floods(x, z)) else {
                continue;
            };
            lines += 1;
            let beside = [-1, 0, 1].map(|i| sample(x) + i * spacing);
            let seen = |shown| beside.iter().any(|&x| shows(x, z, shown));
            assert!(seen(0.5 * spacing as f32), "({x}, {z}) every {spacing}");
            unwidened += usize::from(!seen(0.0));
        }
        assert!(lines > 20, "{lines} lines every {spacing}");
        assert!(
            unwidened > 0,
            "never missed every {spacing}: nothing is proved"
        );
    }
}
