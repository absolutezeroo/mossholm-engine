//! The settings of the pass: read, bounded, and every mistake refused at its path.

use crate::test_support::shipped_registry;
use crate::{
    parse_ron,
    worldgen::{
        CourseFluid, CourseHead, CourseMouth, CoursePool, CourseSettings, CourseShore, CourseValue,
        FieldNode, NoiseSettings, SplinePoint, WorldgenSettings, course_heads, course_mouths,
        course_pools, load_worldgen, parse_worldgen, validate_worldgen,
    },
};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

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
    mask: None,
};

fn fan(name: &str) -> CourseMouth {
    CourseMouth {
        name: name.into(),
        priority: 0,
        chance: 1.0,
        mask: None,
        width_from: 12.0,
        reach: (160.0, 380.0),
        arms: (3, 5),
        arm_width: 0.5,
        depth: 2.0,
        rise: 1.5,
        spread: 0.2,
    }
}

/// `fan` with one thing wrong.
fn bad_fan(c: &mut CourseSettings, change: fn(&mut CourseMouth)) {
    let mut mouth = fan("t:fan");
    change(&mut mouth);
    c.mouths = vec![mouth];
}

/// A kind that stands alone.
fn alone(name: &str) -> CoursePool {
    CoursePool {
        name: name.into(),
        priority: 0,
        cell: 256,
        chance: 0.5,
        mask: None,
        radius: (5.0, 8.0),
        depth: 2.0,
        uneven: 4.0,
        lobes: 3,
        lobe_radius: (0.3, 0.55),
        lobe_depth: 0.7,
        core: 0.6,
    }
}

fn block(name: &str) -> CourseFluid {
    CourseFluid::Block(name.into())
}

const fn point(x: f32, y: f32) -> SplinePoint {
    SplinePoint { x, y }
}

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

/// A field that asks where the fluid is cannot say where it goes, nor how much there is.
#[test]
fn the_fluid_does_not_decide_of_itself() {
    let registry = shipped_registry();
    for path in ["order", "supply"] {
        let mut settings: WorldgenSettings = load_worldgen(SHIPPED_WORLDGEN, &registry).unwrap();
        let wet = FieldNode::Course(CourseValue::Distance);
        settings.fields.insert("t:wet".into(), wet);
        let courses = settings.courses.as_mut().unwrap();
        match path {
            "order" => courses.order = "t:wet".into(),
            _ => courses.supply = Some("t:wet".into()),
        }
        let found = validate_worldgen(&settings, &registry);
        let found: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert!(
            found.len() == 1 && found[0].contains(&format!("courses.{path}")),
            "{found:#?}"
        );
    }
}

#[test]
fn every_mistake_is_refused_at_its_path() {
    type Change = fn(&mut CourseSettings);
    let cases: Vec<(&str, Change)> = vec![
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
        ("courses.near", |c| c.near = 63),
        ("courses.meander.reach", |c| c.meander.reach = 25.0),
        ("courses.meander.width_from", |c| c.meander.width_from = 0.0),
        ("courses.near", |c| c.near = 2048),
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
        ("courses.scatter", |c| c.scatter = 1.1),
        ("courses.scatter", |c| c.scatter = f32::NAN),
        ("courses.shown_from", |c| c.shown_from = 0.5),
        ("courses.fluid", |c| c.fluid = block("t:none")),
        ("courses.fluid", |c| {
            c.fluid = block("mossholm_survival:stone");
        }),
        ("courses.bed", |c| c.bed = vec![point(0.0, 1.5)]),
        ("courses.bed", |c| {
            c.bed = vec![point(0.5, 1.0), point(0.5, 0.0)];
        }),
        ("courses.bed", |c| {
            c.bed = (0..65).map(|i| point(i as f32 / 65.0, 0.0)).collect();
        }),
        // Banks that never give the land back would end in a wall.
        ("courses.banks", |c| {
            c.banks = vec![point(0.0, 1.0), point(1.0, 0.1)];
        }),
        ("courses.banks", |c| c.banks = vec![point(-0.1, 0.0)]),
        ("courses.shore.uneven", |c| c.shore.uneven = -0.5),
        ("courses.shore.gap", |c| c.shore.gap = 1.2),
        ("courses.shore.gap", |c| c.shore.gap = 2.9),
        ("courses.shore.gap", |c| c.shore.gap_uneven = -0.1),
        ("courses.shore.rise", |c| c.shore.rise = 0.0),
        ("courses.shore.octaves", |c| c.shore.octaves = 0),
        ("courses.shore.period", |c| c.shore.period = Some(0.0)),
        ("courses.heads[0].name", |c| c.heads[0].name = "Bad".into()),
        ("courses.heads[1].name", |c| {
            c.heads[0].name = "t:twice".into();
            c.heads[1].name = "t:twice".into();
        }),
        ("courses.heads[0].priority", |c| c.heads[0].priority = 1001),
        ("courses.heads[0].lobes", |c| c.heads[0].lobes = 9),
        ("courses.heads[0].lobe_radius", |c| {
            c.heads[0].lobe_radius = (0.5, 0.4);
        }),
        ("courses.heads[0].lobe_radius", |c| {
            c.heads[0].lobe_radius = (0.0, 0.4);
        }),
        ("courses.heads[0].lobe_depth", |c| {
            c.heads[0].lobe_depth = 1.5;
        }),
        ("courses.heads[0].core", |c| c.heads[0].core = 0.0),
        ("courses.heads[0].where", |c| {
            c.heads[0].mask = Some("t:gone".into());
        }),
        ("courses.mouths", |c| {
            c.mouths = (0..9).map(|i| fan(&format!("t:m{i}"))).collect();
        }),
        ("courses.mouths[0].name", |c| {
            c.heads[0].name = "t:fan".into();
            c.mouths = vec![fan("t:fan")];
        }),
        ("courses.mouths[0].width_from", |c| {
            bad_fan(c, |m| m.width_from = 0.5);
        }),
        ("courses.mouths[0].reach", |c| {
            bad_fan(c, |m| m.reach = (100.0, f32::NAN));
        }),
        ("courses.mouths[0].arms", |c| {
            bad_fan(c, |m| m.arms = (1, 3));
        }),
        ("courses.mouths[0].arms", |c| {
            bad_fan(c, |m| m.arms = (3, 8));
        }),
        ("courses.mouths[0].arm_width", |c| {
            bad_fan(c, |m| m.arm_width = 1.5);
        }),
        ("courses.mouths[0].depth", |c| bad_fan(c, |m| m.depth = 0.0)),
        ("courses.mouths[0].rise", |c| bad_fan(c, |m| m.rise = 5.0)),
        ("courses.mouths[0].spread", |c| {
            bad_fan(c, |m| m.spread = 0.5);
        }),
        ("courses.mouths[0].where", |c| {
            bad_fan(c, |m| m.mask = Some("t:gone".into()));
        }),
        ("courses.pools", |c| {
            let few = |i: i32| CoursePool {
                cell: 1024,
                ..alone(&format!("t:p{i}"))
            };
            c.pools = (0..17).map(few).collect();
        }),
        ("courses.pools", |c| {
            let crowded = |name: &str| CoursePool {
                cell: 128,
                chance: 0.7,
                ..alone(name)
            };
            c.pools = ["t:a", "t:b", "t:c"].map(crowded).to_vec();
        }),
        ("courses.pools[0].name", |c| c.pools = vec![alone("")]),
        ("courses.pools[0].name", |c| {
            c.heads[0].name = "t:twice".into();
            c.pools = vec![alone("t:twice")];
        }),
        ("courses.pools[0].cell", |c| {
            c.pools = vec![CoursePool {
                cell: 96,
                ..alone("t:p")
            }];
        }),
        ("courses.pools[1].radius", |c| {
            c.pools = vec![alone("t:a"), alone("t:b")];
            c.pools[1].radius = (9.0, 65.0);
        }),
        ("courses.pools[0].where", |c| {
            c.pools = vec![CoursePool {
                mask: Some("t:gone".into()),
                ..alone("t:p")
            }];
        }),
    ];
    for (path, change) in cases {
        let found = with(change);
        assert!(
            found.len() == 1 && found[0].contains(path),
            "`{path}` expected alone in {found:#?}"
        );
    }
}

/// What a pack may ask for beyond what is shipped.
#[test]
fn every_shape_and_fluid_a_pack_may_want_holds() {
    let changes: [fn(&mut CourseSettings); 6] = [
        |c| {
            // Where there is fluid may be asked of any field but of one that asks where there is.
            c.heads[0].mask = Some(c.order.clone());
            c.pools = vec![alone("t:a"), alone("t:b")];
            c.pools[1].mask = Some(c.level.clone());
            c.mouths = vec![fan("t:fan")];
        },
        |c| c.fluid = CourseFluid::Dry,
        |c| c.fluid = block("mossholm_survival:lava"),
        |c| {
            c.bed = vec![point(0.0, 1.0)];
            c.banks = vec![point(0.5, 1.0), point(0.6, 0.0)];
        },
        |c| {
            c.scatter = 0.0;
            c.shore = CourseShore {
                uneven: 0.0,
                gap: 2.0,
                gap_uneven: 0.0,
                ..CourseShore::default()
            };
        },
        |c| {
            let round = CourseHead {
                name: "t:round".into(),
                priority: 10,
                lobes: 0,
                core: 1.0,
                ..HEAD
            };
            c.heads.push(round);
        },
    ];
    for change in changes {
        assert_eq!(with(change), [""; 0]);
    }
}

/// The world files written before these settings existed say what they said: every one left out
/// is what the generator used to do, and what the shipped file now spells out.
#[test]
fn what_is_left_out_is_what_it_was() {
    let text = r#"(
        salt: "t:courses", order: "t:order", level: "t:level", outlet_area: 1, wander: 8,
        max_cut: 12, catchment: 0.25, min_length: 512, width: [(x: 1, y: 4)],
        depth: [(x: 1, y: 1)], heads: [(radius: (5, 8), depth: 2.5, uneven: 64)],
    )"#;
    let courses: CourseSettings = parse_ron(text).unwrap();
    let shipped = parse_worldgen(SHIPPED_WORLDGEN).unwrap().courses.unwrap();
    assert_eq!(courses.grid, shipped.grid);
    assert_eq!(shipped.shore.period, Some(shipped.grid as f32));
    assert_eq!(
        CourseShore {
            period: shipped.shore.period,
            ..courses.shore.clone()
        },
        shipped.shore
    );
    assert_eq!((shipped.scatter, shipped.shown_from), (1.0, 6.0));
    assert_eq!(shipped.fluid, CourseFluid::Sea);
    assert!(shipped.bed.is_empty() && shipped.banks.is_empty());
    assert_eq!((courses.scatter, courses.shown_from), (1.0, 6.0));
    assert_eq!(courses.meander.reach, 0.0);
    assert_eq!(courses.fluid, CourseFluid::Sea);
    assert!(courses.bed.is_empty() && courses.banks.is_empty());
    assert_eq!(
        courses.shore_noise(),
        NoiseSettings {
            salt: format!("{}/shore", courses.salt),
            period: courses.grid as f32,
            octaves: 2,
            gain: 0.5,
            lacunarity: 2.0,
        }
    );
    let shore = &courses.shore;
    assert_eq!(
        (shore.uneven, shore.gap, shore.gap_uneven, shore.rise),
        (1.0, 1.3, 0.2, 8.0)
    );
    for head in courses.heads.iter().chain(&shipped.heads) {
        assert_eq!((head.priority, head.lobes, head.core), (0, 3, 0.6));
        assert_eq!((head.lobe_radius, head.lobe_depth), ((0.3, 0.55), 0.7));
    }
}

/// The kinds of pools are tried by priority, then as listed.
#[test]
fn kinds_are_tried_by_priority_then_as_listed() {
    let head = |name: &str, priority| CourseHead {
        name: name.into(),
        priority,
        ..HEAD
    };
    let heads = [
        head("t:a", 0),
        head("t:b", 5),
        head("t:c", 0),
        head("t:d", 5),
        head("t:e", -1),
    ];
    let order: Vec<&str> = course_heads(&heads)
        .into_iter()
        .map(|head| head.name.as_str())
        .collect();
    assert_eq!(order, ["t:b", "t:d", "t:a", "t:c", "t:e"]);
}

/// Those that stand alone are laid by priority, then by name: in which order packs come changes nothing.
/// Every kind of fluid counts in the heights, each alone: one forgotten leaves the world or is cut off.
#[test]
fn every_kind_counts_in_the_heights() {
    let heights = |change: &dyn Fn(&mut CourseSettings)| {
        let settings = parse_worldgen(SHIPPED_WORLDGEN).unwrap();
        let mut courses = settings.courses.unwrap();
        (courses.heads, courses.pools, courses.mouths) = (vec![], vec![], vec![]);
        courses.depth = vec![SplinePoint { x: 0.0, y: 2.0 }];
        (courses.bank, courses.max_cut, courses.shore.uneven) = (1.0, 0.0, 0.0);
        change(&mut courses);
        let own = courses.heights();
        (own.deepest, own.raised, own.strays, own.cut, own.is_on_land)
    };
    assert_eq!(heights(&|_| ()), (2.0, 1.0, 0.0, 1.0, false));
    let (mut head, mut pool, mut mouth) = (HEAD, alone("t:pool"), fan("t:fan"));
    (head.depth, pool.depth, mouth.depth, mouth.rise) = (9.0, 8.0, 7.0, 3.0);
    let heads = |c: &mut CourseSettings| c.heads = vec![head.clone()];
    assert_eq!(heights(&heads), (9.0, 1.0, 0.0, 1.0, false));
    let pools = |c: &mut CourseSettings| c.pools = vec![pool.clone()];
    assert_eq!(heights(&pools), (8.0, 1.0, 0.0, 1.0, true));
    let mouths = |c: &mut CourseSettings| c.mouths = vec![mouth.clone()];
    assert_eq!(heights(&mouths), (7.0, 3.0, 0.0, 1.0, false));
    let land = |c: &mut CourseSettings| {
        (c.bank, c.max_cut, c.shore.uneven) = (4.0, 6.0, 5.0);
    };
    assert_eq!(heights(&land), (2.0, 4.0, 5.0, 6.0, false));
}

#[test]
fn lone_pools_are_laid_by_priority_then_by_name() {
    let pools = [("t:c", 0), ("t:a", 0), ("t:b", 7)].map(|(name, priority)| CoursePool {
        priority,
        ..alone(name)
    });
    let order: Vec<&str> = course_pools(&pools)
        .into_iter()
        .map(|pool| pool.name.as_str())
        .collect();
    assert_eq!(order, ["t:b", "t:a", "t:c"]);
    let mouths = [fan("t:z"), fan("t:y")];
    assert_eq!(course_mouths(&mouths)[0].name, "t:y");
}

/// What asks where there is fluid cannot say where there is.
#[test]
fn no_spring_waits_for_itself() {
    let mut settings = parse_worldgen(SHIPPED_WORLDGEN).unwrap();
    let wet = FieldNode::Course(CourseValue::Distance);
    settings.fields.insert("t:wet".into(), wet);
    let courses = settings.courses.as_mut().unwrap();
    courses.heads[0].mask = Some("t:wet".into());
    courses.pools = vec![CoursePool {
        mask: Some("t:wet".into()),
        ..alone("t:p")
    }];
    let errors = validate_worldgen(&settings, &shipped_registry());
    let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for list in ["heads", "pools"] {
        let path = format!("courses.{list}[0].where");
        assert!(errors.iter().any(|e| e.contains(&path)), "{errors:?}");
    }
    assert_eq!(errors.len(), 2, "{errors:?}");
}
