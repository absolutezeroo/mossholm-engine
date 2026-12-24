//! The settings of the pass: read, bounded, and every mistake refused at its path.

use crate::test_support::shipped_registry;
use crate::{CourseHead, CourseSettings, WorldgenSettings, load_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/worldgen.ron");

const HEAD: CourseHead = CourseHead {
    name: String::new(),
    priority: 0,
    chance: 1.0,
    radius: (5.0, 8.0),
    depth: 2.0,
    uneven: 4.0,
    lobes: 3,
    lobe_radius: (0.3, 0.55),
    lobe_depth: 0.7,
    core: 0.6,
};

fn with(change: impl FnOnce(&mut CourseSettings)) -> Vec<String> {
    let registry = shipped_registry();
    let mut settings: WorldgenSettings = load_worldgen(SHIPPED_WORLDGEN, &registry).unwrap();
    change(settings.courses.as_mut().unwrap());
    validate_worldgen(&settings, &registry)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn the_shipped_courses_hold() {
    assert_eq!(with(|_| {}), [""; 0]);
}

#[test]
fn every_mistake_is_refused_at_its_path() {
    type Change = fn(&mut CourseSettings);
    let cases: [(&str, Change); 28] = [
        ("courses.salt", |c| c.salt = "Bad".into()),
        ("courses.salt", |c| c.salt = "core:height".into()),
        ("courses.grid", |c| c.grid = 100),
        ("courses.grid", |c| c.grid = 16),
        ("courses.order", |c| c.order = "t:none".into()),
        ("courses.level", |c| c.level = "t:none".into()),
        ("courses.supply", |c| c.supply = Some("t:none".into())),
        ("courses.outlet_area", |c| c.outlet_area = f32::NAN),
        ("courses.wander", |c| c.wander = -1.0),
        ("courses.max_cut", |c| c.max_cut = 65.0),
        ("courses.catchment", |c| c.catchment = 0.0),
        ("courses.min_length", |c| c.min_length = 70_000),
        ("courses.width", |c| c.width.clear()),
        ("courses.width", |c| c.width[1].x = c.width[0].x),
        ("courses.depth", |c| c.depth.clear()),
        ("courses.depth", |c| c.depth[0].y = 17.0),
        ("courses.bank", |c| c.bank = -1.0),
        ("courses.blend", |c| c.blend = f32::NAN),
        ("courses.ramp", |c| c.ramp = 0),
        ("courses.ramp", |c| c.ramp = 8),
        ("courses.fall_from", |c| c.fall_from = 1),
        ("courses.heads", |c| c.heads = vec![HEAD; 17]),
        ("courses.heads[0].chance", |c| c.heads[0].chance = 1.5),
        ("courses.heads[1].radius", |c| {
            c.heads[1].radius = (2.0, 9.0);
        }),
        ("courses.heads[1].radius", |c| {
            c.heads[1].radius = (9.0, 65.0);
        }),
        ("courses.heads[1].radius", |c| {
            c.heads[1].radius = (9.0, 8.0);
        }),
        ("courses.heads[2].depth", |c| c.heads[2].depth = f32::NAN),
        ("courses.heads[2].uneven", |c| c.heads[2].uneven = -1.0),
    ];
    for (path, change) in cases {
        let found = with(change);
        assert!(
            found.len() == 1 && found[0].contains(path),
            "`{path}` expected alone in {found:#?}"
        );
    }
}
