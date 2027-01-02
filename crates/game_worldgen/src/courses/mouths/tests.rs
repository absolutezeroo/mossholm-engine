//! Mouths in several arms: each arm open from the system to the sea, the land between them low, and nothing else
//! of the world moved.

use game_content::worldgen::{CourseMeander, WorldgenSettings};

use super::*;
use crate::WorldGenerator;
use crate::courses::segment::away;
use crate::courses::tests as pass;
use crate::tests::registry;

fn kind() -> CourseMouth {
    CourseMouth {
        name: "t:fan".into(),
        priority: 0,
        chance: 1.0,
        mask: None,
        width_from: 4.0,
        reach: (96.0, 220.0),
        arms: (3, 5),
        arm_width: 0.5,
        depth: 2.0,
        rise: 1.5,
        spread: 0.2,
    }
}

fn land(mouths: &[CourseMouth]) -> WorldgenSettings {
    pass::with(|courses| {
        courses.grid = 64;
        courses.catchment = 1.0;
        courses.meander = CourseMeander {
            reach: 18.0,
            width_from: 3.5,
        };
        courses.mouths = mouths.to_vec();
    })
}

fn generator(seed: u64, settings: &WorldgenSettings) -> WorldGenerator {
    WorldGenerator::new(seed, settings, &registry()).unwrap()
}

/// The level of the course over a column or right beside it: a line between whole blocks strays from the curve it
/// follows by about one.
fn course_by(generator: &WorldGenerator, x: i32, z: i32) -> Option<i32> {
    let around = (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (x + dx, z + dz)));
    let mut levels = around.filter_map(|(x, z)| generator.estimate(x, z).course_level);
    levels.next()
}

#[test]
fn every_arm_reaches_the_sea() {
    let (settings, plain) = (land(&[kind()]), land(&[]));
    let sea = settings.sea_level;
    let mut fans = 0;
    for seed in 1..=3 {
        let (with, without) = (generator(seed, &settings), generator(seed, &plain));
        for fan in with.courses().unwrap().fans() {
            fans += 1;
            assert!((3..=5).contains(&fan.arms.len()), "{fan:?}");
            for arm in &fan.arms {
                for (from, to) in arm.lines() {
                    for step in 0..=8 {
                        let at = |a: i32, b: i32| a + (b - a) * step / 8;
                        let (x, z) = (at(from.0, to.0), at(from.1, to.1));
                        assert_eq!(course_by(&with, x, z), Some(sea), "({x}, {z}): {fan:?}");
                    }
                }
                let [.., (x, z)] = arm.points;
                assert!(
                    without.estimate(x, z).surface < sea,
                    "ends on land: {fan:?}"
                );
            }
        }
    }
    assert!(fans >= 10, "{fans} fans");
}

/// The course itself comes to where its arms part, however it winds before: none ends behind the land of its fan.
#[test]
fn a_course_runs_into_its_arms() {
    let settings = land(&[kind()]);
    let mut fans = 0;
    for seed in 1..=3 {
        let generator = generator(seed, &settings);
        let courses = generator.courses().unwrap();
        for fan in courses.fans() {
            fans += 1;
            let mut reaches = courses.reaches().iter();
            let last = reaches.find(|reach| reach.from.node == fan.node);
            let Reach { from, to } = last.unwrap();
            let middle = ((from.x + to.x) / 2, (from.z + to.z) / 2);
            for step in 0..=32 {
                let at = |a: i32, b: i32| a + (b - a) * step / 32;
                let (x, z) = (at(middle.0, fan.x), at(middle.1, fan.z));
                let level = course_by(&generator, x, z);
                assert!(level.is_some(), "({x}, {z}): {fan:?}");
            }
        }
    }
    assert!(fans >= 10, "{fans} fans");
}

/// Past the columns it says it reaches there is nothing of it, or a chunk that does not ask it would differ.
#[test]
fn a_fan_ends_where_it_says() {
    let courses = pass::courses(1, &land(&[kind()]));
    assert!(!courses.fans().is_empty());
    for fan in courses.fans() {
        let (low, high) = fan.reach();
        let across = (low.0 - 1..=high.0 + 1).flat_map(|x| [(x, low.1 - 1), (x, high.1 + 1)]);
        let down = (low.1 - 1..=high.1 + 1).flat_map(|z| [(low.0 - 1, z), (high.0 + 1, z)]);
        for (x, z) in across.chain(down) {
            assert_eq!(fan.over(x, z), f32::NEG_INFINITY, "({x}, {z}): {fan:?}");
        }
    }
}

/// The arms left out because they are far change nothing of the land.
#[test]
fn an_arm_left_out_was_not_felt() {
    let courses = pass::courses(1, &land(&[kind()]));
    let mut raised = 0;
    for fan in courses.fans() {
        let mut whole = fan.clone();
        for arm in &mut whole.arms {
            arm.span = [(f32::NEG_INFINITY, f32::INFINITY); 2];
        }
        let (low, high) = fan.reach();
        for (x, z) in (low.1..=high.1)
            .step_by(5)
            .flat_map(|z| (low.0..=high.0).step_by(5).map(move |x| (x, z)))
        {
            let over = fan.over(x, z);
            assert_eq!(
                over.to_bits(),
                whole.over(x, z).to_bits(),
                "({x}, {z}): {fan:?}"
            );
            raised += usize::from(over > 0.0);
        }
    }
    assert!(raised > 100, "{raised}");
}

/// Land comes out of the sea along the arms, no higher than it says, and none is under water that was not.
#[test]
fn a_fan_gains_on_the_sea() {
    let (settings, plain) = (land(&[kind()]), land(&[]));
    let (with, without) = (generator(1, &settings), generator(1, &plain));
    let sea = settings.sea_level;
    let courses = with.courses().unwrap();
    assert!(!courses.fans().is_empty());
    for fan in courses.fans() {
        let (low, high) = fan.reach();
        let (mut gained, mut drowned) = (0, 0);
        for z in (low.1..=high.1).step_by(8) {
            for x in (low.0..=high.0).step_by(8) {
                let (now, was) = (with.estimate(x, z), without.estimate(x, z));
                if was.surface < sea && now.surface >= sea {
                    gained += 1;
                    assert!(now.surface <= sea + 1, "{now:?}");
                }
                let dug = now.course_level.is_some();
                drowned += usize::from(was.surface >= sea && now.surface < sea && !dug);
            }
        }
        assert!(
            gained > 20 && drowned == 0,
            "{gained} and {drowned}: {fan:?}"
        );
    }
}

#[test]
fn a_fan_leaves_other_rivers_alone() {
    let settings = land(&[kind()]);
    let apart = settings.courses.as_ref().unwrap().blend;
    let courses = pass::courses(2, &settings);
    let systems = systems(&courses);
    assert!(!courses.fans().is_empty());
    for fan in courses.fans() {
        for reach in courses.reaches() {
            if systems[&reach.from.node] == fan.node {
                continue;
            }
            let (from, to) = (&reach.from, &reach.to);
            let half = 0.5 * from.width.max(to.width);
            for (_, at) in fan.lines() {
                let far = away(at, (from.x, from.z), (to.x, to.z)) - half;
                assert!(far >= fan.land_to() + apart, "{far}: {fan:?}");
            }
        }
    }
    let none = pass::courses(2, &land(&[]));
    assert_eq!(none.reaches(), courses.reaches());
    assert_eq!(none.pools(), courses.pools());
    assert!(none.fans().is_empty());
}

/// Too small a system, no chance, no room for as many arms as it asks: the mouth is what it was.
#[test]
fn a_mouth_that_does_not_suit_stays_whole() {
    let of = |mouth: CourseMouth| pass::courses(1, &land(&[mouth]));
    let wide = CourseMouth {
        width_from: 64.0,
        ..kind()
    };
    assert!(of(wide).fans().is_empty());
    let never = CourseMouth {
        chance: 0.0,
        ..kind()
    };
    assert!(of(never).fans().is_empty());
    let many = CourseMouth {
        arms: (7, 7),
        reach: (500.0, 512.0),
        ..kind()
    };
    let (many, usual) = (of(many), of(kind()));
    assert!(many.fans().len() < usual.fans().len());
    assert!(many.fans().iter().all(|fan| fan.arms.len() == 7));
}

/// A chunk and an estimate agree over a fan, and the fields know its arms.
#[test]
fn a_fan_is_the_same_whoever_asks() {
    let generator = generator(1, &land(&[kind()]));
    let courses = generator.courses().unwrap();
    for fan in courses.fans().iter().take(4) {
        for arm in &fan.arms {
            let (x, z) = arm.points[3];
            let (cx, cz) = (x.div_euclid(32), z.div_euclid(32));
            let data = generator.sampler.chunk_column(cx, cz);
            for (i, column) in data.columns.iter().enumerate().step_by(29) {
                let (x, z) = (cx * 32 + i as i32 % 32, cz * 32 + i as i32 / 32);
                let estimate = generator.estimate(x, z);
                assert_eq!(estimate.biome, column.biome, "{x}, {z}");
                assert_eq!(estimate.course, column.course, "{x}, {z}");
            }
        }
    }
    let near = crate::courses::near::Near::new(&courses, 512, 0);
    let fan = &courses.fans()[0];
    let (x, z) = fan.arms[0].points[4];
    let [distance, level, width, mouth] = near.at(x, z);
    assert!(distance <= 46.0 && level == 0.0, "{distance}, {level}");
    assert!(
        (width - fan.width).abs() < 1.0 && mouth < 100.0,
        "{width}, {mouth}"
    );
}
