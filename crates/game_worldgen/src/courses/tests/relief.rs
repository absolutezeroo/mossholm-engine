//! What changes the land once the courses are found (`course_relief`): a valley, here.

use game_content::worldgen::{
    CourseValue, FieldNode, ShapeChange, ShapeName, ShapeOperation, WorldgenSettings,
};

use super::{courses, with};
use crate::tests::registry;
use crate::{FieldSampler, WorldGenerator};

/// The frozen land, none of it higher over a course than `t:ceiling` says.
pub(in crate::courses) fn valleys() -> WorldgenSettings {
    let point = |x, y| game_content::worldgen::SplinePoint { x, y };
    let mut settings = with(|courses| {
        courses.grid = 64;
        courses.catchment = 1.0;
    });
    let rise = FieldNode::Spline {
        of: Box::new(FieldNode::Course(CourseValue::Distance)),
        points: vec![point(50.0, 2.0), point(100.0, 4.0), point(220.0, 400.0)],
    };
    let ceiling = FieldNode::Sum(vec![FieldNode::Course(CourseValue::Level), rise]);
    settings.fields.insert("t:ceiling".into(), ceiling);
    settings.course_relief = vec![ShapeChange {
        slot: ShapeName::Height,
        how: ShapeOperation::Lower,
        by: "t:ceiling".into(),
        mask: None,
    }];
    settings
}

#[test]
fn a_valley_follows_its_course() {
    let settings = valleys();
    let bare = WorldgenSettings {
        course_relief: Vec::new(),
        ..settings.clone()
    };
    let generator =
        |settings: &WorldgenSettings| WorldGenerator::new(42, settings, &registry()).unwrap();
    let (before, after) = (generator(&bare), generator(&settings));
    let ceiling = FieldSampler::new(42, &settings, "t:ceiling")
        .unwrap()
        .unwrap();
    let (mut lowered, mut kept) = (0, 0);
    for i in 0..6000_i32 {
        let (x, z) = (i * 41 % 24_000 - 12_000, i * 97 % 24_000 - 12_000);
        // Beside a course its banks have the last word.
        if after
            .sampler
            .courses_near(x.div_euclid(32), z.div_euclid(32))
            .is_some()
        {
            continue;
        }
        let (was, is) = (before.estimate(x, z), after.estimate(x, z));
        let most = ceiling.at(x, z).floor() as i32;
        assert_eq!(is.surface, was.surface.min(most), "({x}, {z})");
        let alone = after.sampler.exact_column(x, z);
        assert_eq!(alone.climate, was.climate);
        // What a tree of the next chunk reads is what this chunk is made of.
        if i % 50 == 0 {
            assert_eq!(alone, after.column(x, z), "({x}, {z})");
        }
        if is.surface < was.surface {
            lowered += 1;
        } else {
            kept += 1;
        }
    }
    assert!(
        lowered > 10 && kept > 1000,
        "{lowered} lowered, {kept} kept"
    );
    // A chunk and an estimate agree in a valley as elsewhere.
    for (cx, cz) in [(0, 0), (-90, 40), (130, -77)] {
        let data = after.sampler.chunk_column(cx, cz);
        for (i, column) in data.columns.iter().enumerate().step_by(37) {
            let (x, z) = (cx * 32 + i as i32 % 32, cz * 32 + i as i32 / 32);
            assert_eq!(after.estimate(x, z).climate, column.climate);
        }
    }
}

/// Where the courses go is found on the land as it was.
#[test]
fn the_pass_does_not_see_what_it_makes_of_the_land() {
    let settings = valleys();
    let bare = WorldgenSettings {
        course_relief: Vec::new(),
        ..settings.clone()
    };
    assert_eq!(courses(42, &settings), courses(42, &bare));
}
