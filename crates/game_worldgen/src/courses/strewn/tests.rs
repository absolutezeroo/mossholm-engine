//! Pools without a course: each alone, on land that suits it, still, and known to the fields.

use game_content::worldgen::{
    CourseHead, CourseSettings, CourseValue, FieldNode, WorldgenSettings,
};

use super::*;
use crate::courses::segment::away;
use crate::courses::tests as pass;
use crate::tests::registry;
use crate::{FieldSampler, WorldGenerator};

fn kind(name: &str) -> CoursePool {
    CoursePool {
        name: name.into(),
        priority: 0,
        cell: 512,
        chance: 0.6,
        mask: None,
        radius: (5.0, 14.0),
        depth: 3.0,
        uneven: 3.0,
        lobes: 3,
        lobe_radius: (0.3, 0.55),
        lobe_depth: 0.7,
        core: 0.6,
    }
}

/// The land of `pass::wide` with the kinds `pools` strewn over it.
fn land(pools: &[CoursePool]) -> WorldgenSettings {
    let (mut settings, _) = pass::wide();
    settings.courses.as_mut().unwrap().pools = pools.to_vec();
    settings
}

fn blend(settings: &WorldgenSettings) -> f32 {
    let courses: &CourseSettings = settings.courses.as_ref().unwrap();
    courses.blend
}

#[test]
fn a_lone_pool_stands_alone() {
    let settings = land(&[kind("t:a")]);
    let courses = pass::courses(42, &settings);
    let pools = courses.lone_pools();
    assert!(pools.len() > 100, "{}", pools.len());
    let apart = blend(&settings);
    for (i, pool) in pools.iter().enumerate() {
        let middle = (pool.x, pool.z);
        assert!((5.0..=14.0).contains(&pool.radius));
        for reach in courses.reaches() {
            let (from, to) = (&reach.from, &reach.to);
            let half = 0.5 * from.width.max(to.width);
            let far = away(middle, (from.x, from.z), (to.x, to.z)) - half;
            assert!(far >= pool.radius + apart, "{pool:?}: {far} from a course");
        }
        for other in &pools[i + 1..] {
            let far = away(middle, (other.x, other.z), (other.x, other.z));
            assert!(far >= pool.radius + other.radius + apart);
        }
        assert!(!courses.floods(pool.x, pool.z));
    }
}

/// What is laid after them stays off them too.
#[test]
fn a_lone_pool_is_taken() {
    let courses = pass::courses(42, &land(&[kind("t:a")]));
    let taken = Taken::of(&courses);
    for pool in courses.lone_pools() {
        assert!(!taken.is_clear((pool.x, pool.z), 1.0, ALONE), "{pool:?}");
    }
}

/// The land around it is as flat as it asks, nowhere under its bank, and it is not in the sea.
#[test]
fn a_lone_pool_lies_level() {
    let settings = land(&[kind("t:a")]);
    let generator = WorldGenerator::new(42, &settings, &registry()).unwrap();
    let plain = WorldGenerator::new(42, &land(&[]), &registry()).unwrap();
    let courses = generator.courses().unwrap();
    for pool in courses.lone_pools() {
        let level = pool.level / LEVEL_PARTS;
        assert!(level > settings.sea_level, "{pool:?}");
        for way in COMPASS {
            let (x, z) = beside((pool.x, pool.z), way, pool.radius);
            let ground = plain.estimate(x, z).surface;
            assert!(
                (level + 1..=level + 4).contains(&ground),
                "{pool:?}: {ground}"
            );
        }
        let middle = generator.estimate(pool.x, pool.z);
        assert_eq!(middle.course_level, Some(level));
        assert_eq!(middle.surface, level - 3);
    }
}

/// A field says where they are, for those alone and for those that courses spring from: elsewhere there is
/// none, and the next kind takes its turn.
#[test]
fn a_pool_asks_where() {
    let side = |settings: &mut WorldgenSettings| {
        let west = FieldNode::Product(vec![FieldNode::X, FieldNode::Const(-1.0)]);
        settings.fields.insert("t:east".into(), FieldNode::X);
        settings.fields.insert("t:west".into(), west);
    };
    let mut settings = land(&[CoursePool {
        mask: Some("t:east".into()),
        ..kind("t:a")
    }]);
    side(&mut settings);
    let head = |mask| CourseHead {
        name: String::new(),
        chance: 1.0,
        uneven: 64.0,
        mask,
        ..kind("t:head").as_head()
    };
    settings.courses.as_mut().unwrap().heads = vec![head(Some("t:west".into())), head(None)];
    let courses = pass::courses(42, &settings);
    let alone = courses.lone_pools();
    assert!(alone.len() > 50 && alone.iter().all(|pool| pool.x > 0));
    let (mut west, mut anywhere) = (0, 0);
    for pool in courses.pools() {
        let reach = courses.reaches().iter().find(|r| r.from.node == pool.node);
        let begins = reach.unwrap().from.x;
        if pool.kind == 0 {
            assert!(begins < 0, "{pool:?}");
            west += 1;
        } else if begins > 0 {
            anywhere += 1;
        }
    }
    assert!(west > 10 && anywhere > 10, "{west} and {anywhere}");
}

/// A kind laid after another takes what is left: a pack that adds one moves none of those there.
#[test]
fn a_kind_does_not_move_those_before_it() {
    let first = pass::courses(42, &land(&[kind("t:a")]));
    let both = pass::courses(42, &land(&[kind("t:b"), kind("t:a")]));
    let of = |courses: &Courses, kind| {
        let pools = courses.lone_pools().iter();
        pools
            .filter(|p| p.kind == kind)
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(of(&first, 0), of(&both, 0));
    assert!(of(&both, 1).len() > 50);
    assert_eq!(first.reaches(), both.reaches());
    // No name, no order: the higher priority is laid first.
    let other = CoursePool {
        priority: 1,
        ..kind("t:b")
    };
    let turned = pass::courses(42, &land(&[kind("t:a"), other]));
    assert!(of(&turned, 0).len() > of(&both, 1).len());
}

/// No pool is where what follows the courses changed the land: felt in its turn, it would move its own ground.
#[test]
fn a_lone_pool_keeps_out_of_the_valleys() {
    let valleys = pass::relief::valleys();
    let bare = WorldgenSettings {
        course_relief: Vec::new(),
        ..valleys.clone()
    };
    let bare = WorldGenerator::new(42, &bare, &registry()).unwrap();
    // Of the courses alone: a pool has a ceiling of its own once it is there.
    let ceiling = FieldSampler::new(42, &valleys, "t:ceiling")
        .unwrap()
        .unwrap();
    let mut settings = valleys.clone();
    settings.courses.as_mut().unwrap().pools = vec![kind("t:a")];
    let courses = pass::courses(42, &settings);
    let pools = courses.lone_pools();
    assert!(pools.len() > 50, "{}", pools.len());
    for pool in pools {
        let was = bare.estimate(pool.x, pool.z).surface as f32;
        let most = ceiling.at(pool.x, pool.z);
        assert!(most > was - 1.0, "{pool:?}: {was} brought down to {most}");
    }
}

/// The fields know them as any other fluid.
#[test]
fn the_fields_feel_a_lone_pool() {
    let mut settings = land(&[kind("t:a")]);
    let distance = FieldNode::Course(CourseValue::Distance);
    settings.fields.insert("t:distance".into(), distance);
    let courses = pass::courses(42, &settings);
    let field = FieldSampler::new(42, &settings, "t:distance")
        .unwrap()
        .unwrap();
    let pools = courses.lone_pools();
    assert!(!pools.is_empty());
    for pool in pools {
        // Straight between the corners of a square of 64 blocks.
        assert!(field.at(pool.x, pool.z) <= 46.0, "{pool:?}");
    }
}

/// In the world it is a still body of one level, round its middle and out to its lobes.
#[test]
fn a_lone_pool_is_fluid_all_of_a_piece() {
    let round = CoursePool {
        lobes: 0,
        core: 1.0,
        ..kind("t:round")
    };
    let settings = land(&[kind("t:a"), round]);
    let generator = WorldGenerator::new(42, &settings, &registry()).unwrap();
    let land = generator.sampler.courses().unwrap();
    let courses = land.plan().run();
    for kind in [0, 1] {
        let pools = courses.lone_pools().iter().filter(|p| p.kind == kind);
        let mut seen = 0;
        for pool in pools.take(12) {
            let far = pool.radius.ceil() as i32 + 2;
            let (low, high) = ((pool.x - far, pool.z - far), (pool.x + far, pool.z + far));
            let local = land.around(low, high, 0.0).unwrap();
            let level = pool.level / LEVEL_PARTS;
            let cells = (low.0..=high.0).flat_map(|x| (low.1..=high.1).map(move |z| (x, z)));
            let wet = cells.filter(|&(x, z)| {
                let found = local.course(x, z);
                assert!(found.is_none_or(|(at, depth)| at == level && (1..=3).contains(&depth)));
                found.is_some()
            });
            let share = wet.count() as f32 / (pool.radius * pool.radius);
            let least = [1.0, 2.6][kind];
            assert!((least..3.5).contains(&share), "{share} of {pool:?}");
            seen += 1;
        }
        assert_eq!(seen, 12);
    }
}
