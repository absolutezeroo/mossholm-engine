//! What a pack may write as fields: names, cycles, bounds, cost and merging, and one refusal
//! per rule with the place it is at.

use super::*;
use crate::ContentError;
use crate::worldgen::NoiseSettings;

/// A graph whose height is `height`, the named `fields` beside it, in a dry world.
fn graph(fields: &str, height: &str) -> Result<FieldGraph, Vec<ContentError>> {
    graph_by(fields, height, "const(0)", KnownCourses::default())
}

/// [`graph`] with the temperature `temperature`, by the fluid `fluid`.
fn graph_by(
    fields: &str,
    height: &str,
    temperature: &str,
    fluid: KnownCourses<'_>,
) -> Result<FieldGraph, Vec<ContentError>> {
    let fields: BTreeMap<String, FieldNode> = crate::parse_ron(fields).unwrap();
    let axis = || FieldNode::Const(0.0);
    let slot = |value: FieldNode, range| ShapeSlot { value, range };
    FieldGraph::new(
        &fields,
        &ClimateFields {
            temperature: crate::parse_ron(temperature).unwrap(),
            humidity: axis(),
            erosion: axis(),
        },
        &ShapeSettings {
            height: slot(crate::parse_ron(height).unwrap(), (-100.0, 100.0)),
            amplitude: slot(FieldNode::Const(2.0), (0.0, 8.0)),
            overhang: OverhangSettings {
                noise: NoiseSettings {
                    salt: "t:overhang".into(),
                    period: 48.0,
                    octaves: 1,
                    gain: 0.5,
                    lacunarity: 2.0,
                },
                y_scale: 0.5,
            },
        },
        &[],
        fluid,
        None,
    )
}

/// The bounds of the field `t:a` written `node`.
fn bounds(node: &str) -> (f32, f32) {
    let graph = graph(&format!(r#"{{"t:a": {node}}}"#), "const(0)").unwrap();
    graph.bounds(graph.field("t:a").unwrap()).unwrap()
}

fn refused(fields: &str, height: &str) -> String {
    let errors = graph(fields, height).unwrap_err();
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[test]
fn every_node_knows_its_bounds() {
    assert_eq!(bounds("const(-3)"), (-3.0, -3.0));
    assert_eq!(bounds("noise(period: 64, octaves: 2)"), (-1.0, 1.0));
    assert_eq!(
        bounds("sum([const(5), noise(salt: Some(\"t:n\"), period: 64, octaves: 1)])"),
        (4.0, 6.0)
    );
    assert_eq!(
        bounds("product([const(-4), noise(salt: Some(\"t:n\"), period: 64, octaves: 1)])"),
        (-4.0, 4.0)
    );
    let n = "noise(salt: Some(\"t:n\"), period: 64, octaves: 1)";
    assert_eq!(bounds(&format!("abs({n})")), (0.0, 1.0));
    assert_eq!(bounds(&format!("min([{n}, const(0.5)])")), (-1.0, 0.5));
    assert_eq!(bounds(&format!("max([{n}, const(0.5)])")), (0.5, 1.0));
    assert_eq!(
        bounds(&format!("clamp(of: {n}, low: -0.25, high: 9)")),
        (-0.25, 1.0)
    );
    assert_eq!(
        bounds(&format!(
            "spline(of: {n}, points: [(x: -1, y: 7), (x: 0, y: -2), (x: 1, y: 3)])"
        )),
        (-2.0, 7.0)
    );
    assert_eq!(
        bounds(&format!("mix(from: const(10), to: {n}, by: x)")),
        (-1.0, 10.0)
    );
    let far = FIELD_COORDINATE_LIMIT as f32;
    assert_eq!(bounds("x"), (-far, far));
    assert_eq!(bounds("distance(x: 0, z: 0)").0, 0.0);
}

#[test]
fn a_slot_is_kept_within_its_range() {
    let graph = graph("{}", "const(5000)").unwrap();
    assert_eq!(graph.bounds(graph.slots().height), Some((100.0, 100.0)));
}

#[test]
fn equal_nodes_are_computed_once_and_come_after_what_they_read() {
    let graph = graph(
        r#"{
            "t:n": noise(period: 64, octaves: 3),
            "t:a": sum([field("t:n"), const(1)]),
            "t:b": sum([field("t:n"), const(1)]),
            "t:unused": noise(period: 65536, octaves: 16),
        }"#,
        r#"product([field("t:a"), field("t:b")])"#,
    )
    .unwrap();
    assert_eq!(graph.field("t:a"), graph.field("t:b"));
    for (i, node) in graph.nodes().iter().enumerate() {
        assert!(node.inputs().iter().all(|&input| input < i), "{node:?}");
    }
    assert_eq!(graph.octaves(), 3, "an unread field costs nothing");
    let height = graph.slots().height;
    let needed = graph.needed(&[height]);
    assert!(!needed.contains(&graph.field("t:unused").unwrap()));
    assert_eq!(needed.last(), Some(&height));
}

#[test]
fn a_name_is_read_before_or_after_it_is_written() {
    let graph = graph(
        r#"{"t:a": field("t:z"), "t:z": const(4)}"#,
        r#"field("t:a")"#,
    )
    .unwrap();
    assert_eq!(graph.field("t:a"), graph.field("t:z"));
}

#[test]
fn cycles_and_unknown_names_are_refused_once_with_their_path() {
    let cycle = refused(
        r#"{"t:a": field("t:b"), "t:b": sum([const(1), field("t:a")])}"#,
        r#"field("t:a")"#,
    );
    assert!(cycle.contains("t:a, t:b"), "{cycle}");
    assert_eq!(cycle.matches("cycle").count(), 1, "{cycle}");
    let unknown = refused(r#"{"t:a": sum([const(1), field("t:gone")])}"#, "const(0)");
    assert_eq!(unknown, r#"fields."t:a"[1]: unknown field `t:gone`"#);
    // A user of a refused field adds nothing.
    let once = refused(r#"{"t:a": const(NaN)}"#, r#"field("t:a")"#);
    assert_eq!(once, r#"fields."t:a": expected a finite number"#);
}

#[test]
fn values_that_could_overflow_are_refused() {
    let huge = refused(
        r#"{"t:a": product([const(1000000), const(2)])}"#,
        "const(0)",
    );
    assert!(huge.contains("between -1,000,000"), "{huge}");
    let spline = refused(
        r#"{"t:a": spline(of: x, points: [(x: 0, y: 1e30)])}"#,
        "const(0)",
    );
    assert!(spline.contains(r#"fields."t:a".points"#), "{spline}");
    assert!(refused("{}", "const(inf)").contains("shape.height.value"));
}

#[test]
fn every_error_is_listed() {
    let errors = refused(
        r#"{
            "t:a": sum([noise(period: 0, octaves: 99), const(1)]),
            "t:b": spline(of: x, points: [(x: 1, y: 0), (x: 1, y: 2)]),
            "t:c": min([]),
            "t:d": clamp(of: x, low: 2, high: 1),
            "Bad Name": const(0),
        }"#,
        "const(0)",
    );
    for part in [
        r#"fields."t:a"[0].salt"#,
        r#"fields."t:a"[0].period"#,
        r#"fields."t:a"[0].octaves"#,
        r#"fields."t:b".points: x must strictly increase"#,
        r#"fields."t:c": must not be empty"#,
        r#"fields."t:d""#,
        "`Bad Name`",
    ] {
        assert!(errors.contains(part), "{part} in {errors}");
    }
}

#[test]
fn the_cost_and_the_size_are_capped() {
    let noises = |n: usize| {
        (0..n)
            .map(|i| format!("noise(salt: Some(\"t:n{i}\"), period: 65536, octaves: 16)"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    assert!(graph("{}", &format!("sum([{}])", noises(3))).is_ok());
    let over = refused("{}", &format!("sum([{}])", noises(4)));
    assert!(over.contains("48 noise octaves"), "{over}");

    let nested = |n: usize| format!("{}const(1){}", "abs(".repeat(n), ")".repeat(n));
    assert!(graph("{}", &nested(MAX_FIELD_DEPTH - 1)).is_ok());
    assert!(refused("{}", &nested(MAX_FIELD_DEPTH)).contains("at most 32"));

    let constants = (0..MAX_FIELD_NODES)
        .map(|i| format!("const({i})"))
        .collect::<Vec<_>>()
        .join(", ");
    let many = refused("{}", &format!("max([{constants}])"));
    assert!(many.contains("at most 256 nodes"), "{many}");
}

/// Depth counts through names: a chain of fields cannot recurse past the cap.
#[test]
fn a_long_chain_of_names_is_refused() {
    let chain = |n: usize| {
        let mut fields: String = (0..n)
            .map(|i| format!("\"t:f{i:03}\": field(\"t:f{:03}\"),", i + 1))
            .collect();
        fields.push_str(&format!("\"t:f{n:03}\": const(1)"));
        format!("{{{fields}}}")
    };
    assert!(graph(&chain(MAX_FIELD_DEPTH / 2), "const(0)").is_ok());
    assert!(refused(&chain(2000), "const(0)").contains("at most 32"));
}

#[test]
fn unknown_nodes_and_options_do_not_parse() {
    for written in [
        "divide([const(1)])",
        "noise(period: 1, octaves: 1, seed: 4)",
        "noise(period: 1, octaves: 1, basis: cellular)",
    ] {
        assert!(crate::parse_ron::<FieldNode>(written).is_err(), "{written}");
    }
}

/// Courses that run at the field `t:level`, felt as far as 256 blocks.
fn courses() -> crate::worldgen::CourseSettings {
    crate::parse_ron(
        r#"(
            salt: "t:courses", order: "t:level", level: "t:level", near: 256, outlet_area: 1,
            wander: 0, max_cut: 12, catchment: 1, min_length: 0,
            width: [(x: 1, y: 4)], depth: [(x: 1, y: 2)],
        )"#,
    )
    .unwrap()
}

#[test]
fn what_the_fluid_is_like_has_bounds() {
    let level = r#""t:level": spline(of: x, points: [(x: 0, y: 5), (x: 9, y: 80)])"#;
    let of = |value: &str, fluid: KnownCourses<'_>| {
        let fields = format!(r#"{{{level}, "t:a": course({value})}}"#);
        let graph = graph_by(&fields, "const(0)", "const(0)", fluid).unwrap();
        graph.bounds(graph.field("t:a").unwrap()).unwrap()
    };
    let courses = courses();
    let fluid = KnownCourses {
        courses: Some(&courses),
        sea_level: 0,
        relief: &[],
    };
    assert_eq!(of("distance", fluid), (0.0, 256.0));
    // Cut 12 under the level at most, and never under the sea.
    assert_eq!(of("level", fluid), (-7.0, 80.0));
    // A pool without a course lies on the land, as high as the shape may be.
    let mut strewn = courses.clone();
    let pool = r#"(name: "t:pool", cell: 512, radius: (3, 9), depth: 2, uneven: 2)"#;
    strewn.pools = vec![crate::parse_ron(pool).unwrap()];
    let strewn = KnownCourses {
        courses: Some(&strewn),
        ..fluid
    };
    assert_eq!(of("level", strewn), (-7.0, 100.0));
    assert_eq!(of("width", fluid), (0.0, 64.0));
    assert_eq!(of("mouth", fluid), (0.0, 65_535.0));
    // Without courses, what there is far from all of them: a pack may take them away.
    let dry = KnownCourses {
        courses: None,
        sea_level: 9,
        relief: &[],
    };
    assert_eq!(of("distance", dry), (0.0, 512.0));
    assert_eq!(of("level", dry), (9.0, 9.0));
}

#[test]
fn a_rank_is_the_highest_it_reads() {
    let fields = r#"{
        "t:plain": noise(period: 64, octaves: 1),
        "t:wet": course(distance),
        "t:named": sum([field("t:wet"), const(1)]),
        "t:warped": noise(period: 64, octaves: 1, warp: Some((x: field("t:named"), z: const(0)))),
        "t:mixed": mix(from: const(0), to: const(1), by: field("t:warped")),
    }"#;
    let graph = graph(fields, "const(0)").unwrap();
    let rank = |name: &str| graph.rank(graph.field(name).unwrap());
    assert_eq!(rank("t:plain"), 0);
    for name in ["t:wet", "t:named", "t:warped", "t:mixed"] {
        assert_eq!(rank(name), 2, "{name}");
    }
    assert!(graph.reads_fluid());
}

/// The fluid runs once over the land: nothing it depends on may ask where it went.
#[test]
fn the_fluid_is_refused_behind_itself() {
    let fields = r#"{"t:wet": course(distance), "t:level": const(3)}"#;
    let of = |fields: &str, height: &str, temperature: &str| {
        let courses = courses();
        let fluid = KnownCourses {
            courses: Some(&courses),
            sea_level: 0,
            relief: &[],
        };
        let errors = graph_by(fields, height, temperature, fluid).unwrap_err();
        let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
        errors.join("; ")
    };
    let wet = r#"field("t:wet")"#;
    assert!(of(fields, wet, "const(0)").contains("shape.height.value"));
    assert!(of(fields, "const(0)", wet).contains("behind the climate"));
    let itself = r#"{"t:level": course(level)}"#;
    assert!(of(itself, "const(0)", "const(0)").contains("t:level"));
}

/// What changes the shape beside the courses: in the order of the packs' changes, within the same range,
/// and the height the courses are found on is not touched.
#[test]
fn the_relief_beside_the_courses_is_a_slot_of_its_own() {
    let relief: Vec<ShapeChange> = crate::parse_ron(
        r#"[
            (slot: height, how: lower, by: "t:ceiling"),
            (slot: height, how: add, by: "t:bump", mask: Some("t:where")),
        ]"#,
    )
    .unwrap();
    let fields = r#"{
        "t:ceiling": sum([const(60), course(distance)]),
        "t:bump": const(5),
        "t:where": noise(period: 64, octaves: 1),
    }"#;
    let of = |relief: &[ShapeChange]| {
        let fluid = KnownCourses {
            relief,
            ..KnownCourses::default()
        };
        graph_by(fields, "const(70)", "const(0)", fluid)
    };
    let graph = of(&relief).unwrap();
    let slots = graph.slots();
    assert_eq!(graph.bounds(slots.height), Some((70.0, 70.0)));
    // 70 and up to 5 more, then 60 at least and 572 at most.
    assert_eq!(graph.bounds(slots.land_height), Some((60.0, 75.0)));
    assert_eq!(
        (graph.rank(slots.height), graph.rank(slots.land_height)),
        (0, 2)
    );
    assert_eq!(slots.land_amplitude, slots.amplitude);
    let none = of(&[]).unwrap().slots();
    assert_eq!(none.land_height, none.height);
    let unknown = [ShapeChange {
        by: "t:none".into(),
        ..relief[0].clone()
    }];
    let errors = of(&unknown).unwrap_err();
    assert!(
        errors.len() == 1 && errors[0].to_string().contains("course_relief[0].by"),
        "{errors:?}"
    );
}

/// Between how far a place may be from the one box and from the other.
#[test]
fn a_province_has_bounds_and_reads_the_place_alone() {
    let geology: crate::worldgen::GeologySettings = crate::parse_ron(
        r#"(
            axes: ("t:a", "t:b"),
            provinces: [
                (name: "t:west", at: (-1, 0), spread: (0.5, 0), layers: [(block: "t:b")]),
                (name: "t:east", at: (2, 0), layers: [(block: "t:b")]),
            ],
        )"#,
    )
    .unwrap();
    let fields: BTreeMap<String, FieldNode> = crate::parse_ron(
        r#"{
            "t:a": clamp(of: x, low: -1, high: 2), "t:b": const(0),
            "t:in": province("t:west"),
        }"#,
    )
    .unwrap();
    let axis = || FieldNode::Const(0.0);
    let slot = || ShapeSlot {
        value: axis(),
        range: (0.0, 0.0),
    };
    let climate = ClimateFields {
        temperature: FieldNode::Field("t:in".into()),
        humidity: axis(),
        erosion: axis(),
    };
    let shape = ShapeSettings {
        height: slot(),
        amplitude: slot(),
        overhang: OverhangSettings {
            noise: NoiseSettings {
                salt: "t:overhang".into(),
                period: 48.0,
                octaves: 1,
                gain: 0.5,
                lacunarity: 2.0,
            },
            y_scale: 0.5,
        },
    };
    let fluid = KnownCourses::default();
    let graph = FieldGraph::new(&fields, &climate, &shape, &[], fluid, Some(&geology)).unwrap();
    let node = graph.field("t:in").unwrap();
    // 2.5 from the edge of the one at the other's point, 3 from the other's point at the one's middle.
    assert_eq!(graph.bounds(node), Some((-2.5, 3.0)));
    assert_eq!(graph.rank(node), 0);
}
