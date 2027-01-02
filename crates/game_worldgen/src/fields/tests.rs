//! The evaluation against the definition: a batch gives a single column's bits, every value lies
//! in the bounds its graph announces, and each node computes what its name says.

use proptest::prelude::*;

use game_content::worldgen::WorldgenSettings;

use super::{BATCH, Program};
use crate::FieldSampler;

/// Settings whose only field, `t:a`, is written `node`.
fn settings(node: &str) -> WorldgenSettings {
    settings_of(&[("t:a", node)])
}

/// Settings with each of `fields`, a name and what it is.
pub(super) fn settings_of(fields: &[(&str, &str)]) -> WorldgenSettings {
    let fields = fields
        .iter()
        .map(|(name, node)| format!("{name:?}: {node}"));
    let fields = fields.collect::<Vec<String>>().join(", ");
    let text = format!(
        r#"(
            version: 1, sea_level: 0, default_block: "t:b", shore_block: "t:b",
            surface_depth: 1, floor: None, biomes: [],
            fields: {{{fields}}},
            climate: (temperature: const(0), humidity: const(0), erosion: const(0)),
            shape: (
                height: (value: const(0), range: (0, 0)),
                amplitude: (value: const(0), range: (0, 0)),
                overhang: (
                    noise: (salt: "t:o", period: 48, octaves: 1, gain: 0.5, lacunarity: 2),
                    y_scale: 0.5,
                ),
            ),
        )"#
    );
    game_content::worldgen::parse_worldgen(&text).unwrap()
}

/// The field `t:a` written `node`.
fn field(node: &str) -> FieldSampler {
    FieldSampler::new(42, &settings(node), "t:a")
        .unwrap()
        .unwrap()
}

fn value(node: &str, x: i32, z: i32) -> f32 {
    field(node).at(x, z)
}

#[test]
fn each_node_computes_what_it_says() {
    assert_eq!(value("const(2.5)", 7, 9), 2.5);
    assert_eq!(value("x", 7, 9), 7.0);
    assert_eq!(value("z", 7, 9), 9.0);
    assert_eq!(value("distance(x: 4, z: 5)", 7, 9), 5.0);
    assert_eq!(value("sum([x, z, const(1)])", 7, 9), 17.0);
    assert_eq!(value("product([x, const(2), const(-3)])", 7, 9), -42.0);
    assert_eq!(value("min([x, z, const(8)])", 7, 9), 7.0);
    assert_eq!(value("max([x, z, const(8)])", 7, 9), 9.0);
    assert_eq!(value("abs(x)", -7, 9), 7.0);
    assert_eq!(value("clamp(of: x, low: -2, high: 3)", 7, 9), 3.0);
    assert_eq!(value("clamp(of: x, low: -2, high: 3)", -7, 9), -2.0);
    let spline = "spline(of: x, points: [(x: 0, y: 10), (x: 10, y: 20)])";
    assert_eq!(value(spline, -5, 0), 10.0);
    assert_eq!(value(spline, 5, 0), 15.0);
    let mix = "mix(from: const(10), to: const(20), by: x)";
    assert_eq!(
        [-3, 0, 1, 9].map(|x| value(mix, x, 0)),
        [10.0, 10.0, 20.0, 20.0]
    );
}

/// A land of more operations than a register file holds runs on the next, with the same values.
#[test]
fn many_operations_compute_as_few_do() {
    let list = |count: i32| {
        let terms: Vec<String> = (1..=count)
            .map(|i| format!("product([clamp(of: x, low: -9, high: 9), const({i})])"))
            .collect();
        format!("sum([{}])", terms.join(", "))
    };
    // x × (1 + 2 + ... + count), on 2 × count + 3 registers.
    assert_eq!(value(&list(5), 3, 0), 45.0);
    assert_eq!(value(&list(40), 3, 0), 2460.0);
    assert_eq!(value(&list(120), 3, 0), 21_780.0);
}

/// The noises and the other operations of `field` that may be left out.
fn gated(field: &FieldSampler) -> usize {
    let steps = field.program.steps.iter();
    steps.filter(|step| step.gate.is_some()).count()
}

/// What only multiplies a 0 is not computed; what is read elsewhere too always is, as is a first
/// factor.
#[test]
fn what_only_multiplies_a_zero_is_left_out() {
    let noise = |salt: &str| format!(r#"noise(salt: Some("t:{salt}"), period: 40, octaves: 3)"#);
    let (a, b) = (noise("a"), noise("b"));
    let right = "clamp(of: x, low: 0, high: 1)";
    // The noise alone.
    let hill = format!("product([{right}, {a}])");
    assert_eq!(gated(&field(&hill)), 1);
    assert_eq!(value(&hill, -7, 5).to_bits(), 0);
    assert_eq!(value(&hill, 7, 5), value(&a, 7, 5));
    // Written the other way, the gate is the noise: nothing but `x` and its clamp to spare.
    assert_eq!(gated(&field(&format!("product([{a}, {right}])"))), 2);
    // Read elsewhere as well: always computed.
    let both = format!("sum([product([{right}, {a}]), {a}])");
    assert_eq!(gated(&field(&both)), 0);
    assert_eq!(value(&both, -7, 5), value(&a, -7, 5));
    // A constant is no gate, nor has a product of one factor anything behind it.
    assert_eq!(gated(&field(&format!("product([const(2), {a}])"))), 0);
    assert_eq!(gated(&field(&format!("product([{a}])"))), 0);
    // One in the other, each half shut at its own place. The sum, two noises, the inner product,
    // `z` and its clamp.
    let up = "clamp(of: z, low: 0, high: 1)";
    let nested = format!("product([{right}, sum([{b}, product([{up}, {a}])])])");
    assert_eq!(gated(&field(&nested)), 6);
    assert_eq!(value(&nested, -7, 5), 0.0);
    assert_eq!(value(&nested, 7, -5), value(&b, 7, -5));
    assert_eq!(value(&nested, 7, 5), value(&b, 7, 5) + value(&a, 7, 5));
}

/// A biome's field: 1 in its box, 0 past the fade, in proportion between; its bounds hold.
#[test]
fn a_biome_is_whole_in_its_box_and_fades_outside() {
    let mut settings = settings(r#"biome(name: "t:hot", fade: 0.5)"#);
    // The temperature is x / 100.
    let text = "product([x, const(0.01)])";
    let hot = game_content::worldgen::parse_worldgen(&format!(
        r#"(
            version: 1, sea_level: 0, default_block: "t:b", shore_block: "t:b",
            surface_depth: 1, floor: None,
            biomes: [(
                name: "t:hot",
                climate: (temperature: 1, humidity: 0, erosion: 0, spread: Some((temperature: 0.25))),
                top: "t:b", filler: "t:b",
            )],
            fields: {{}},
            climate: (
                temperature: clamp(of: {text}, low: -1, high: 1),
                humidity: const(0), erosion: const(0),
            ),
            shape: (
                height: (value: const(0), range: (0, 0)),
                amplitude: (value: const(0), range: (0, 0)),
                overhang: (
                    noise: (salt: "t:o", period: 48, octaves: 1, gain: 0.5, lacunarity: 2),
                    y_scale: 0.5,
                ),
            ),
        )"#
    ))
    .unwrap();
    settings.biomes = hot.biomes;
    settings.climate = hot.climate;
    let field = FieldSampler::new(42, &settings, "t:a").unwrap().unwrap();
    assert_eq!(field.bounds(), (0.0, 1.0));
    assert_eq!([75, 90, 500].map(|x| field.at(x, 0)), [1.0; 3]);
    assert!((field.at(50, 0) - 0.5).abs() < 1e-5, "{}", field.at(50, 0));
    assert_eq!([25, 0, -500].map(|x| field.at(x, 0)), [0.0; 3]);
}

/// A warp reads the noise elsewhere: by a constant, the same noise moved.
#[test]
fn a_warp_moves_where_the_noise_is_read() {
    let plain = r#"noise(salt: Some("t:n"), period: 40, octaves: 3)"#;
    let warped = r#"noise(salt: Some("t:n"), period: 40, octaves: 3,
        warp: Some((x: const(12), z: const(-5))))"#;
    for (x, z) in [(0, 0), (100, -300), (-4000, 77)] {
        assert_eq!(value(warped, x, z), value(plain, x + 12, z - 5));
    }
}

#[test]
fn salts_folds_and_bases_change_the_noise() {
    let noise = |options: &str| value(&format!("noise(period: 40, octaves: 3{options})"), 13, 57);
    let plain = noise("");
    for options in [
        r#", salt: Some("t:other")"#,
        ", fractal: ridged",
        ", basis: perlin",
        ", basis: open_simplex2s",
    ] {
        assert_ne!(noise(options), plain, "{options}");
    }
    assert_eq!(
        noise(r#", salt: Some("t:a")"#),
        plain,
        "the field's own name"
    );
}

#[test]
fn an_unknown_field_is_none() {
    assert!(
        FieldSampler::new(42, &settings("x"), "t:gone")
            .unwrap()
            .is_none()
    );
}

/// The most a pack may ask of a noise stays finite and never overflows the library's grid (an
/// overflow panics in a debug build).
#[test]
fn the_extreme_noises_hold() {
    for (period, octaves, lacunarity) in [(1, 1, 4), (1, 16, 1), (65_536, 9, 4), (32_768, 16, 2)] {
        for fractal in ["fbm", "ridged"] {
            let far = "const(1000000)";
            let field = field(&format!(
                "noise(period: {period}, octaves: {octaves}, lacunarity: {lacunarity}, gain: 2, \
                 fractal: {fractal}, warp: Some((x: {far}, z: {far})))"
            ));
            for (x, z) in [(i32::MIN, i32::MAX), (i32::MAX, 0), (32_767, -32_768)] {
                let value = field.at(x, z);
                assert!((-1.0..=1.0).contains(&value), "{value}");
            }
        }
    }
}

/// A branch is worked out once it is asked for, and the fluid near is asked for once it is read.
#[test]
fn a_branch_costs_only_who_asks_for_it() {
    let settings = settings_of(&[
        ("t:a", "sum([x, const(1)])"),
        ("t:b", "product([x, const(3)])"),
        ("t:wet", "sum([x, course(width)])"),
    ]);
    let graph = settings.field_graph().unwrap();
    let node = |name: &str| graph.field(name).unwrap();
    let program = Program::branching(42, &graph, [node("t:a")], &[node("t:b"), node("t:wet")]);
    let asked = std::cell::Cell::new(0);
    let near = || {
        asked.set(asked.get() + 1);
        [[0.0], [0.0], [7.0], [0.0]]
    };
    assert_eq!(program.run_near(&[5], &[0], &near), [[6.0]]);
    let found = program.run_asking(&[5], &[0], &near, |[a], branch| (*a, branch(0)));
    assert_eq!((found, asked.get()), (([6.0], [15.0]), 0));
    let found = program.run_asking(&[5], &[0], &near, |_, branch| [branch(1), branch(1)]);
    assert_eq!((found, asked.get()), ([[12.0]; 2], 1));
}

/// However many places are asked for at once, each has its own value, by the fluid near itself.
#[test]
fn a_list_of_places_gives_each_its_own() {
    let noise = r#"product([noise(salt: Some("t:n"), period: 90, octaves: 2), x])"#;
    let settings = settings_of(&[("t:a", noise), ("t:wet", "sum([x, course(width)])")]);
    let graph = settings.field_graph().unwrap();
    let node = |name: &str| graph.field(name).unwrap();
    let dry = Program::new(42, &graph, [node("t:a")]);
    let both = Program::new(42, &graph, [node("t:a"), node("t:wet")]);
    for count in [0, 1, BATCH as i32, 2 * BATCH as i32 + 1] {
        let places: Vec<(i32, i32)> = (0..count).map(|i| (7 * i - 100, 13 * i)).collect();
        let alone: Vec<[f32; 1]> = places.iter().map(|&(x, z)| dry.at(x, z)).collect();
        assert_eq!(dry.over(&places), alone, "{count}");
        let wet = both.over_near(&places, |_, z| [0.0, 0.0, z as f32, 0.0]);
        let expected = alone.iter().zip(&places);
        let expected = expected.map(|(&[a], &(x, z))| [a, (x + z) as f32]);
        assert_eq!(wet, expected.collect::<Vec<_>>(), "{count}");
    }
}

/// Written pieces that nest into any node.
fn written() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        (-50i32..50).prop_map(|v| format!("const({v})")),
        // Near enough that no sum of them leaves the values a field may have.
        Just("clamp(of: x, low: -5000, high: 5000)".to_owned()),
        Just("min([distance(x: 100, z: -30), const(5000)])".to_owned()),
        (1u32..4, 0..3usize, any::<bool>()).prop_map(|(octaves, basis, ridged)| {
            let basis = ["open_simplex2", "open_simplex2s", "perlin"][basis];
            let fractal = if ridged { "ridged" } else { "fbm" };
            format!(
                "noise(salt: Some(\"t:n{octaves}\"), period: 90, octaves: {octaves}, \
                 basis: {basis}, fractal: {fractal})"
            )
        }),
    ];
    leaf.prop_recursive(3, 12, 3, |inner| {
        let list = proptest::collection::vec(inner.clone(), 1..4).prop_map(|l| l.join(", "));
        // Coordinates multiplied together leave the allowed values: kept small first.
        let small = inner
            .clone()
            .prop_map(|v| format!("clamp(of: {v}, low: -20, high: 20)"));
        prop_oneof![
            list.clone().prop_map(|l| format!("sum([{l}])")),
            (small.clone(), small.clone()).prop_map(|(a, b)| format!("product([{a}, {b}])")),
            // A first factor that is 0 in about half the columns.
            (inner.clone(), small)
                .prop_map(|(a, b)| format!("product([clamp(of: {a}, low: 0, high: 20), {b}])")),
            list.clone().prop_map(|l| format!("min([{l}])")),
            list.prop_map(|l| format!("max([{l}])")),
            inner.clone().prop_map(|v| format!("abs({v})")),
            inner.clone().prop_map(|v| format!(
                "spline(of: {v}, points: [(x: -9, y: 4), (x: 0, y: -3), (x: 30, y: 8)])"
            )),
            (inner.clone(), inner.clone(), inner)
                .prop_map(|(a, b, t)| format!("mix(from: {a}, to: {b}, by: {t})")),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// A branch gives the bits its field has alone, whichever is asked first and whatever the first outputs left out.
    #[test]
    fn a_branch_is_its_field_alone(
        nodes in proptest::array::uniform3(written()),
        at in proptest::array::uniform7((-32_768i32..32_768, -32_768i32..32_768)),
    ) {
        let [a, b, c] = &nodes;
        let settings = settings_of(&[("t:a", a.as_str()), ("t:b", b.as_str()), ("t:c", c.as_str())]);
        let graph = settings.field_graph().unwrap();
        let node = |name: &str| graph.field(name).unwrap();
        let (xs, zs) = (at.map(|c| c.0), at.map(|c| c.1));
        let bits = |[values]: [[f32; 7]; 1]| values.map(f32::to_bits);
        let alone = ["t:a", "t:b", "t:c"]
            .map(|name| bits(Program::new(42, &graph, [node(name)]).run(&xs, &zs)));
        let program = Program::branching(42, &graph, [node("t:a")], &[node("t:b"), node("t:c")]);
        prop_assert_eq!(bits(program.run(&xs, &zs)), alone[0], "{:?}", nodes);
        for order in [[0, 1], [1, 0]] {
            let dry = || [[0.0; 7]; 4];
            let (first, branches) = program.run_asking(&xs, &zs, &dry, |outputs, branch| {
                (bits(*outputs), order.map(|i| bits([branch(i)])))
            });
            prop_assert_eq!(first, alone[0], "{:?}", nodes);
            for (i, found) in order.into_iter().zip(branches) {
                prop_assert_eq!(found, alone[i + 1], "{} of {:?}", i, nodes);
            }
        }
    }

    /// A batch gives each column the bits it gets alone, and no value leaves its bounds: what
    /// the early exits and the anchors in a neighbouring chunk column rely on.
    #[test]
    fn a_batch_is_its_columns_and_stays_in_bounds(
        node in written(),
        at in proptest::array::uniform7((-32_768i32..32_768, -32_768i32..32_768)),
    ) {
        let (field, mut whole) = (field(&node), field(&node));
        let (low, high) = field.bounds();
        let (xs, zs) = (at.map(|c| c.0), at.map(|c| c.1));
        let [batch] = field.program.run(&xs, &zs);
        // And the bits it would have with nothing left out.
        whole.program.steps.iter_mut().for_each(|step| step.gate = None);
        let [whole] = whole.program.run(&xs, &zs);
        prop_assert_eq!(whole.map(f32::to_bits), batch.map(f32::to_bits), "{}", node);
        for ((x, z), value) in at.into_iter().zip(batch) {
            prop_assert_eq!(value.to_bits(), field.at(x, z).to_bits(), "{}", node);
            prop_assert!(low <= value && value <= high, "{} in {}..={}: {}", value, low, high, node);
        }
    }
}
