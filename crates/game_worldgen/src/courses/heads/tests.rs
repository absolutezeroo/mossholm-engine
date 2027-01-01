//! What courses spring from: a pool wherever one has room, on land that suits it, away from all
//! else, and still fluid down to its course.

use game_content::worldgen::{CourseHead, WorldgenSettings};

use super::*;
use crate::WorldGenerator;
use crate::courses::{Courses, tests as pass};
use crate::tests::registry;

const WIDE: CourseHead = CourseHead {
    name: String::new(),
    priority: 0,
    chance: 0.5,
    radius: (20.0, 50.0),
    depth: 7.0,
    uneven: 3.0,
    lobes: 3,
    lobe_radius: (0.3, 0.55),
    lobe_depth: 0.7,
    core: 0.6,
    mask: None,
};
const SMALL: CourseHead = CourseHead {
    name: String::new(),
    priority: 0,
    chance: 1.0,
    radius: (4.0, 7.0),
    depth: 2.0,
    uneven: 64.0,
    lobes: 3,
    lobe_radius: (0.3, 0.55),
    lobe_depth: 0.7,
    core: 0.6,
    mask: None,
};

/// The land of `pass::wide`, its courses springing from `heads`.
fn land(heads: &[CourseHead]) -> WorldgenSettings {
    let (mut settings, _) = pass::wide();
    settings.courses.as_mut().unwrap().heads = heads.to_vec();
    settings
}

/// Where a course begins, but in a hollow: it springs from there already.
fn beginnings(courses: &Courses) -> Vec<&Reach> {
    let joined: Vec<u32> = courses.reaches().iter().map(|r| r.to.node).collect();
    let begins = |r: &&Reach| !joined.contains(&r.from.node) && !courses.floods(r.from.x, r.from.z);
    courses.reaches().iter().filter(begins).collect()
}

fn apart(a: (i32, i32), b: (i32, i32)) -> f32 {
    let (x, z) = ((a.0 - b.0) as f32, (a.1 - b.1) as f32);
    (x * x + z * z).sqrt()
}

#[test]
fn nearly_every_course_springs_from_a_pool() {
    let kinds = [WIDE, SMALL];
    let courses = pass::courses(42, &land(&kinds));
    let begin = beginnings(&courses);
    let pools = courses.pools();
    assert!(begin.len() > 50, "{}", begin.len());
    assert!(
        pools.len() * 100 >= begin.len() * 95,
        "{} pools for {} courses",
        pools.len(),
        begin.len()
    );
    let of = |kind| pools.iter().filter(|p| p.kind == kind).count();
    assert!(of(0) > 5 && of(1) > 5, "{} and {}", of(0), of(1));
    for pool in pools {
        let reach = begin.iter().find(|r| r.from.node == pool.node).unwrap();
        let head = &kinds[pool.kind];
        assert!((head.radius.0..=head.radius.1).contains(&pool.radius));
        assert_eq!(pool.level, reach.from.level);
        // Its edge is where the course begins, and it lies upstream of there.
        let start = (reach.from.x, reach.from.z);
        let middle = (pool.x, pool.z);
        assert!((apart(middle, start) - pool.radius).abs() < 1.5);
        assert!(apart(middle, (reach.to.x, reach.to.z)) > apart(start, (reach.to.x, reach.to.z)));
        for lobe in &pool.lobes {
            assert!(apart(middle, (lobe.x, lobe.z)) + lobe.radius <= pool.radius + 1.0);
        }
    }
}

/// Without kinds a course begins by itself, and one no chance falls to has no pool; the courses are
/// the same with pools as without.
#[test]
fn no_kind_no_pool_and_the_same_courses() {
    let none = pass::courses(42, &land(&[]));
    let never = CourseHead {
        chance: 0.0,
        ..SMALL
    };
    assert!(none.pools().is_empty());
    let some = pass::courses(42, &land(&[never, SMALL]));
    assert_eq!(some.reaches(), none.reaches());
    assert!(!some.pools().is_empty());
    assert!(some.pools().iter().all(|pool| pool.kind == 1));
}

#[test]
fn pools_leave_other_courses_and_one_another_alone() {
    let settings = land(&[
        CourseHead {
            chance: 1.0,
            uneven: 64.0,
            ..WIDE
        },
        SMALL,
    ]);
    let blend = settings.courses.as_ref().unwrap().blend;
    let courses = pass::courses(42, &settings);
    let pools = courses.pools();
    assert!(pools.iter().filter(|p| p.kind == 0).count() > 20);
    for (i, pool) in pools.iter().enumerate() {
        let middle = (pool.x, pool.z);
        for reach in courses
            .reaches()
            .iter()
            .filter(|r| r.from.node != pool.node)
        {
            let half = 0.5 * reach.from.width.max(reach.to.width);
            assert!(distance(middle, reach) >= pool.radius + blend + half);
        }
        for other in pools.iter().skip(i + 1) {
            let far = pool.radius + other.radius + blend;
            assert!(apart(middle, (other.x, other.z)) >= far);
        }
    }
}

/// A wide pool only lies where the land stands near its fluid all around.
#[test]
fn a_wide_pool_wants_flat_land() {
    let settings = land(&[
        CourseHead {
            chance: 1.0,
            ..WIDE
        },
        SMALL,
    ]);
    let generator = WorldGenerator::new(42, &settings, &registry()).unwrap();
    let plan = generator.sampler.courses().unwrap().plan();
    let courses = plan.run();
    let (mut wide, mut steep) = (0, 0);
    for pool in courses.pools() {
        let edge = COMPASS.map(|way| beside((pool.x, pool.z), way, pool.radius));
        let level = pool.level.div_euclid(LEVEL_PARTS);
        let ground = plan.ground(&edge);
        let uneven = ground.iter().any(|height| (height - level).abs() > 3);
        assert!(!uneven || pool.kind == 1, "{pool:?}: {ground:?}");
        wide += usize::from(pool.kind == 0);
        steep += usize::from(uneven);
    }
    assert!(wide > 5 && steep > 5, "{wide} wide, {steep} on a slope");
}

/// In the world: a pool is still fluid at one level, all of a piece with its course, and deeper
/// than it.
#[test]
fn a_pool_holds_its_course_in_the_world() {
    let settings = land(&[WIDE, SMALL]);
    let generator = WorldGenerator::new(42, &settings, &registry()).unwrap();
    let land = generator.sampler.courses().unwrap();
    let courses = land.plan().run();
    for kind in [0, 1] {
        for pool in courses.pools().iter().filter(|p| p.kind == kind).take(12) {
            let far = pool.radius.ceil() as i32 + 2;
            let (low, high) = ((pool.x - far, pool.z - far), (pool.x + far, pool.z + far));
            let local = land.around(low, high, 0.0).unwrap();
            let level = pool.level.div_euclid(LEVEL_PARTS);
            let reach = courses.reaches().iter().find(|r| r.from.node == pool.node);
            let start = reach.map(|r| (r.from.x, r.from.z)).unwrap();
            // Along the neck, from the middle to the course.
            for step in 0..=32 {
                let at = |a: i32, b: i32| a + (b - a) * step / 32;
                let (x, z) = (at(pool.x, start.0), at(pool.z, start.1));
                assert_eq!(local.course(x, z).map(|(level, _)| level), Some(level));
            }
            let (_, depth) = local.course(pool.x, pool.z).unwrap();
            assert_eq!(depth, [7, 2][kind]);
            // Past its edge that level is its course's, whose bends cut their corners, or a
            // hollow's.
            let beside = |at, r: &Reach| distance(at, r) - 0.5 * r.to.width.max(r.from.width);
            let mut near = courses.reaches().to_vec();
            near.retain(|r| beside((pool.x, pool.z), r) < 2.0 * pool.radius + 16.0);
            let other = |at: (i32, i32)| {
                courses.floods(at.0, at.1) || near.iter().any(|r| beside(at, r) <= 8.0)
            };
            let cells = (low.0..=high.0).flat_map(|x| (low.1..=high.1).map(move |z| (x, z)));
            let wet = cells.filter(|&(x, z)| {
                let inside = apart((x, z), (pool.x, pool.z)) <= pool.radius + 1.5;
                let wet = local.course(x, z).is_some_and(|(at, _)| at == level);
                assert!(!wet || inside || other((x, z)), "({x}, {z}) of {pool:?}");
                wet && inside
            });
            // More than its round middle.
            let share = wet.count() as f32 / (pool.radius * pool.radius);
            assert!(share >= 1.0, "{share} of {pool:?}");
        }
    }
}

/// What a pack writes of a pool's shape is what it gets.
#[test]
fn a_kind_shapes_its_pools() {
    let round = CourseHead {
        lobes: 0,
        core: 1.0,
        ..WIDE
    };
    let star = CourseHead {
        chance: 1.0,
        lobes: 8,
        lobe_radius: (0.2, 0.2),
        lobe_depth: 0.5,
        core: 0.3,
        ..SMALL
    };
    let courses = pass::courses(42, &land(&[round, star]));
    let mut seen = [0, 0];
    for pool in courses.pools() {
        seen[pool.kind] += 1;
        if pool.kind == 0 {
            assert_eq!((pool.lobes.len(), pool.core), (0, pool.radius));
            continue;
        }
        assert_eq!((pool.lobes.len(), pool.core), (8, 0.3 * pool.radius));
        for lobe in &pool.lobes {
            assert!((lobe.radius - 0.2 * pool.radius).abs() < 1e-4);
            // Half of two blocks deep.
            assert_eq!(lobe.depth, 1.0);
        }
    }
    assert!(seen[0] > 5 && seen[1] > 5, "{seen:?}");
    // Eight lobes, eight directions: each in its own eighth of a turn.
    let ways = lobes(
        &CourseHead {
            lobes: 8,
            lobe_radius: (0.1, 0.1),
            ..WIDE
        },
        (0, 0),
        1000.0,
        &mut Draws(7),
    );
    for (i, a) in ways.iter().enumerate() {
        for b in ways.iter().skip(i + 1) {
            assert!(apart((a.x, a.z), (b.x, b.z)) > 1.0, "{a:?} {b:?}");
        }
    }
}

/// A kind of a higher priority is tried first, wherever it is listed.
#[test]
fn the_highest_priority_is_tried_first() {
    let listed = pass::courses(42, &land(&[WIDE, SMALL]));
    let last = CourseHead {
        priority: 1,
        ..WIDE
    };
    assert_eq!(pass::courses(42, &land(&[SMALL, last])), listed);
}
