//! What goes with a block or takes its place: `collapse`, `falls`, `becomes`, and the cells of a
//! block of several.

use super::fluids::{MOTION, SPREAD, fluid_file};
use super::*;

/// ADR 0045: a `collapse` component is read per type into the pack set's server-side table
/// (never the registry: it is not shared), its `owns` names blocks of the pack.
#[test]
fn a_collapse_is_read_per_type_into_the_server_table() {
    let stem = (
        "stem.ron",
        r#"(color: (1, 1, 1), components: [branching(solid_from: 3), collapse(structure: "test:growth", cap: 300, owns: Some((blocks: ["mossholm_survival:cover"], around: 2, radius: 2, height: 1)))])"#,
    );
    let pillar = (
        "pillar.ron",
        r#"(color: (1, 1, 1), components: [collapse(structure: "test:growth", cap: 12)])"#,
    );
    let cover = (
        "cover.ron",
        "(solid: false, opaque: false, color: (1, 1, 1))",
    );
    let loaded = crate::test_support::shipped_with(&[stem, pillar, cover]).unwrap();
    assert_eq!(
        loaded.rules.collapse.get("mossholm_survival:stem"),
        Some(&CollapseRule {
            structure: "test:growth".to_owned(),
            cap: 300,
            owns: Some(CollapseOwns {
                blocks: vec!["mossholm_survival:cover".to_owned()],
                around: 2,
                radius: 2,
                height: 1,
            }),
        })
    );
    assert_eq!(
        loaded
            .rules
            .collapse
            .get("mossholm_survival:pillar")
            .map(|rule| (rule.cap, rule.owns.is_none())),
        Some((12, true))
    );
    assert_eq!(loaded.rules.collapse.len(), 2);
    assert_eq!(
        scope(&Component::Collapse {
            structure: String::new(),
            cap: 1,
            owns: None
        }),
        Scope::Server
    );
}

/// Every mistake of a `collapse` component is reported at its line, all at once.
#[test]
fn a_collapse_is_refused_where_it_cannot_work() {
    let found = errors(&[
        block(
            "stem",
            "(color: (1, 1, 1), components: [\n  collapse(structure: \"no namespace\", cap: 0, owns: Some((blocks: [\"mossholm:leaf\", \"mossholm:leaf\", \"mossholm:moss\"], around: 0, radius: 5, height: 4))),\n])",
        ),
        block("leaf", "(solid: false, opaque: false, color: (1, 1, 1))"),
        block(
            "twig",
            r#"(color: (1, 1, 1), components: [collapse(structure: "test:twigs", cap: 4, owns: Some((blocks: ["mossholm:stem"], around: 1, radius: 1, height: 0)))])"#,
        ),
        block(
            "pillar",
            "(color: (1, 1, 1), components: [collapse(structure: \"test:pillar\", cap: 4097, owns: Some((blocks: [], around: 9, radius: 0, height: 0)))])",
        ),
        block(
            "lamp",
            "(color: (1, 1, 1), properties: { \"lit\": bool }, permutations: [(when: { \"lit\": true }, components: [\n  collapse(structure: \"test:lamp\", cap: 4),\n])])",
        ),
    ]);
    let stem = format!("{ENGINE_DIR}/blocks/stem.ron:2:3");
    for expected in [
        "structure `no namespace` is not a `namespace:name` id",
        "`cap: 0` is not a number of cells from 1 to 4096",
        "`around: 0` is not a radius from 1 to 8",
        "`radius: 5` is past 4",
        "`height: 4` is past 3",
        "`owns` names `mossholm:leaf` twice",
        "`owns` names `mossholm:moss`, which is no block of the pack",
    ] {
        assert!(
            found
                .iter()
                .any(|error| error.contains(&stem) && error.contains(expected)),
            "no `{expected}` at {stem} in {found:#?}"
        );
    }
    assert_has(
        &found,
        "`owns` names `mossholm:stem`, a member of a structure: members fall by their links",
    );
    assert_has(
        &found,
        "`cap: 4097` is not a number of cells from 1 to 4096",
    );
    assert_has(&found, "`owns` names 0 blocks: from 1 to 16");
    assert_has(&found, "`around: 9` is not a radius from 1 to 8");
    assert_has(
        &found,
        "`collapse` is the same for every state: it belongs in the root `components` list",
    );
}

/// ADR 0045: a `falls` component is read per type into the pack set's server-side table, its
/// defaults with it, and changes nothing a client receives.
#[test]
fn falling_is_read_per_type_into_the_server_table() {
    let plain = r#"(color: (1, 1, 1))"#;
    let packs = |heap: &str, grit: &str| {
        crate::test_support::shipped_with(&[
            ("heap.ron", heap),
            ("grit.ron", grit),
            ("crust.ron", plain),
        ])
        .unwrap()
    };
    let loaded = packs(
        "(color: (1, 1, 1), components: [falls()])",
        r#"(color: (1, 1, 1), components: [falls(area: area([(4, 4, 12, 12)]), delay_ms: 250, max_distance: 40, bad_landing: becomes("mossholm_survival:crust"), in_fluid: becomes("mossholm_survival:crust"), becomes: "mossholm_survival:heap", span: 4, chance: 0.25)])"#,
    );
    let rule = |name: &str| loaded.rules.falls.get(&format!("mossholm_survival:{name}"));
    assert_eq!(
        rule("heap"),
        Some(&FallRule {
            area: game_voxel::shape::FaceSupport::Full,
            delay_ms: 0,
            max_distance: None,
            bad_landing: BadLanding::Breaks,
            in_fluid: InFluid::Sinks,
            becomes: None,
            span: 0,
            chance: 1000,
        })
    );
    let grit = rule("grit").unwrap();
    assert_eq!((grit.delay_ms, grit.max_distance), (250, Some(40)));
    assert_eq!((grit.span, grit.chance), (4, 250));
    assert_eq!(
        grit.bad_landing,
        BadLanding::Becomes("mossholm_survival:crust".to_owned())
    );
    assert_eq!(
        grit.in_fluid,
        InFluid::Becomes("mossholm_survival:crust".to_owned())
    );
    assert_eq!(grit.becomes.as_deref(), Some("mossholm_survival:heap"));
    assert!(game_voxel::shape::FaceSupport::Full.covers(grit.area));
    assert!(!grit.area.covers(game_voxel::shape::FaceSupport::Full));
    assert_eq!(rule("crust"), None);

    let without = packs(plain, plain);
    assert_eq!(
        crate::content_hash(
            &loaded.registry,
            &loaded.items,
            &loaded.bodies,
            &loaded.screens,
            &loaded.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        ),
        crate::content_hash(
            &without.registry,
            &without.items,
            &without.bodies,
            &without.screens,
            &without.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
    );
}

/// Every mistake of a `falls` component is reported at its line, all at once.
#[test]
fn falling_is_refused_where_it_cannot_work() {
    let found = errors(&[
        block(
            "heap",
            "(color: (1, 1, 1), components: [\n  falls(area: none, delay_ms: 60001, max_distance: 0, bad_landing: becomes(\"mossholm:gone\"), becomes: \"mossholm:heap\", span: 9, chance: 0.0),\n])",
        ),
        block(
            "grit",
            "(color: (1, 1, 1), components: [\n  falls(area: area([(4, 4, 4, 12)]), max_distance: 257, in_fluid: becomes(\"mossholm:mud\"), becomes: \"mossholm:flow\", chance: 1.5),\n])",
        ),
        block("flow", &fluid_file(SPREAD, MOTION)),
    ]);
    for (file, expected) in [
        ("heap", "`falls` with `area: none` never falls"),
        ("heap", "`delay_ms: 60001` is past 60000 milliseconds"),
        (
            "heap",
            "`max_distance: 0` is not a number of cells from 1 to 256",
        ),
        (
            "heap",
            "`bad_landing` names `mossholm:gone`, which is no block of the pack",
        ),
        ("heap", "`becomes` names `mossholm:heap`, the block itself"),
        ("heap", "`span: 9` is past 8 cells"),
        ("heap", "`chance: 0` is not between 0.001 and 1"),
        ("grit", "`chance: 1.5` is not between 0.001 and 1"),
        ("grit", "the rectangle (4, 4, 4, 12) is empty"),
        ("grit", "`max_distance: 257` is not a number of cells"),
        ("grit", "`becomes` names `mossholm:flow`, a fluid"),
        (
            "grit",
            "`in_fluid` names `mossholm:mud`, which is no block of the pack",
        ),
    ] {
        let at = format!("{ENGINE_DIR}/blocks/{file}.ron:2:3");
        assert!(
            found
                .iter()
                .any(|error| error.contains(&at) && error.contains(expected)),
            "no `{expected}` at {at} in {found:#?}"
        );
    }
    for other in [
        "requires_support(side: below)",
        "branching(solid_from: 3)",
        r#"collapse(structure: "mossholm:heaps", cap: 12)"#,
    ] {
        let kind = other.split('(').next().unwrap();
        let src = format!("(color: (1, 1, 1), components: [falls(), {other}])");
        let found = errors(&[block("heap", &src)]);
        assert_has(&found, &format!("`falls` and `{kind}` on one block"));
    }
}

/// ADR 0033's amendment of 2026-12-23: what a block leaves in its place reaches the registry by
/// what took it, with the properties both blocks have.
#[test]
fn a_block_leaves_what_its_file_names() {
    use game_voxel::{BlockId, registry::Loss};
    let loaded = crate::test_support::shipped_with(&[
        (
            "trunk.ron",
            r#"(color: (1, 1, 1), components: [orientable(family: axis), floodable(), requires_support(side: below), becomes(on_break: "mossholm_survival:bare", on_wash: "mossholm_survival:mud")])"#,
        ),
        (
            "bare.ron",
            "(color: (1, 1, 1), components: [orientable(family: axis)])",
        ),
        ("mud.ron", "(color: (1, 1, 1))"),
        (
            "post.ron",
            r#"(color: (1, 1, 1), components: [orientable(family: axis), requires_support(side: below), becomes(on_unsupported: "mossholm_survival:bare", keeps: false)])"#,
        ),
    ])
    .unwrap();
    let registry = &loaded.registry;
    let id = |key: &str| registry.id_of(&format!("mossholm_survival:{key}")).unwrap();
    let trunk = id("trunk[axis=x]");
    assert_eq!(registry.left_by(trunk, Loss::Broken), id("bare[axis=x]"));
    assert_eq!(registry.left_by(trunk, Loss::Washed), id("mud"));
    assert_eq!(registry.left_by(trunk, Loss::Unsupported), BlockId::AIR);
    let post = id("post[axis=x]");
    assert_eq!(
        registry.left_by(post, Loss::Unsupported),
        id("bare[axis=y]")
    );
    assert_eq!(registry.left_by(post, Loss::Broken), BlockId::AIR);
}

/// ADR 0056: a block of several cells has one state per part, whose place turns with the state,
/// and each part is told apart in the permutations; a part that stands on another needs no other
/// support, nor does one its file leaves out.
#[test]
fn a_block_of_several_cells_knows_where_they_lie() {
    use game_voxel::{BlockPos, Face};
    let bench = |supported: &str| {
        let src = format!(
            r#"(color: (1, 1, 1), components: [orientable(family: horizontal), half, requires_support(side: below), multi_cell(cells: [(0, 1, 0), (1, 0, 0)], anchors: [0, 2]{supported})], permutations: [(when: {{ "part": "1" }}, components: [light(level: 3)])])"#
        );
        load(&[block("bench", &src)]).unwrap()
    };
    let registry = bench("");
    let id = |facing: &str, half: &str, part: u8| {
        let key = format!("mossholm:bench[facing={facing},half={half},part={part}]");
        registry.id_of(&key).unwrap()
    };
    let first = id("north", "bottom", 0);
    let kind = registry.block_type(first).unwrap();
    assert_eq!(registry.default_state(kind), Some(first));
    let declared = registry.type_multi_cell(kind).unwrap();
    assert_eq!(
        (declared.anchors.as_slice(), declared.replaces),
        (&[0, 2][..], true)
    );
    // To its right as it faces, and up, or down once turned over.
    let origin = BlockPos::new(0, 0, 0);
    for (facing, half, up, right) in [
        ("north", "bottom", [0, 1, 0], [1, 0, 0]),
        ("east", "bottom", [0, 1, 0], [0, 0, 1]),
        ("south", "bottom", [0, 1, 0], [-1, 0, 0]),
        ("west", "bottom", [0, 1, 0], [0, 0, -1]),
        ("north", "top", [0, -1, 0], [1, 0, 0]),
    ] {
        let others: Vec<_> = registry
            .other_parts(id(facing, half, 0), origin)
            .map(|(at, part)| ([at.x, at.y, at.z], part))
            .collect();
        assert_eq!(
            others,
            [(up, id(facing, half, 1)), (right, id(facing, half, 2))]
        );
    }
    let [upper, aside] = [1, 2].map(|part| id("north", "bottom", part));
    assert_eq!(registry.emission(upper).channels(), [3; 3]);
    assert_eq!(registry.emission(first).channels(), [0; 3]);
    let stands = |registry: &game_voxel::BlockRegistry, id| {
        registry.required_support(id).map(|need| need.face)
    };
    assert_eq!(stands(&registry, first), Some(Face::NegY));
    assert_eq!(stands(&registry, upper), None);
    assert_eq!(registry.part_across(upper, Face::NegY), Some(first));
    assert_eq!(stands(&registry, aside), Some(Face::NegY));
    let hung = bench(", supported_parts: [0]");
    assert_eq!(stands(&hung, first), Some(Face::NegY));
    assert_eq!(stands(&hung, aside), None);
}

/// Every mistake of a `multi_cell` component is reported, and what cannot share its block or name
/// it is refused.
#[test]
fn a_block_of_several_cells_is_refused_where_it_cannot_be_one() {
    let refused = |rest: &str, expected: &str| {
        let src = format!("(color: (1, 1, 1), {rest})");
        assert_has(&errors(&[block("bench", &src)]), expected);
    };
    let sixteen: Vec<String> = (1..=16).map(|y| format!("(0, {y}, 0)")).collect();
    let sixteen = format!("cells: [{}]", sixteen.join(", "));
    for (fields, expected) in [
        ("cells: []", "`cells` lists 0 cells"),
        (sixteen.as_str(), "`cells` lists 16 cells"),
        (
            "cells: [(0, 0, 0)]",
            "(0, 0, 0) is the cell the block is placed in",
        ),
        ("cells: [(0, 1, 0), (0, 1, 0)]", "(0, 1, 0) comes twice"),
        (
            "cells: [(0, -9, 0)]",
            "(0, -9, 0) is more than 8 cells away",
        ),
        (
            "cells: [(0, 1, 0), (1, 2, 0)]",
            "(1, 2, 0) touches no other part by a face",
        ),
        ("cells: [(0, 1, 0)], anchors: []", "`anchors` is empty"),
        (
            "cells: [(0, 1, 0)], anchors: [2]",
            "`anchors`: 2 is no part of a block of 2",
        ),
        (
            "cells: [(0, 1, 0)], anchors: [1, 1]",
            "`anchors`: 1 comes twice",
        ),
        (
            "cells: [(0, 1, 0)], supported_parts: [0]",
            "it needs `requires_support`",
        ),
    ] {
        refused(&format!("components: [multi_cell({fields})]"), expected);
    }
    let tall = "multi_cell(cells: [(0, 1, 0)])";
    refused(
        &format!(r#"default: {{ "part": "1" }}, components: [{tall}]"#),
        "`default` gives `part` another value than 0",
    );
    refused(r#"properties: { "part": bool }"#, "`part`");
    for other in [
        "orientable(family: eight_way)",
        "corners",
        "branching(solid_from: 3)",
        r#"collapse(structure: "mossholm:heaps", cap: 12)"#,
        "falls()",
    ] {
        let kind = other.split('(').next().unwrap();
        refused(
            &format!("components: [{tall}, {other}]"),
            &format!("`multi_cell` and `{kind}"),
        );
    }
    // A block that ends in one cell never leaves a part alone; a player's break takes every
    // part, and leaves another block of the same cells in their place.
    let with = |component: &str| {
        let src = format!("(color: (1, 1, 1), components: [{component}])");
        let bed = format!("(color: (1, 1, 1), components: [half, {tall}])");
        crate::test_support::shipped_with(&[("bench.ron", src.as_str()), ("bed.ron", bed.as_str())])
    };
    let bed = "\"mossholm_survival:bed\"";
    for (component, expected) in [
        (
            format!("falls(becomes: {bed})"),
            "a block of several cells, and a fall ends in one",
        ),
        (
            format!("becomes(on_break: {bed})"),
            "it needs `keeps`, and the same `multi_cell` cells",
        ),
        (
            format!("becomes(on_break: {bed}), {tall}"),
            "it needs `keeps`, and the same `multi_cell` cells",
        ),
        (
            format!("becomes(on_break: {bed}, keeps: false), half, {tall}"),
            "it needs `keeps`, and the same `multi_cell` cells",
        ),
        (
            format!("becomes(on_wash: {bed}), floodable(), half, {tall}"),
            "which only a player's break leaves whole",
        ),
    ] {
        let Err(error) = with(&component) else {
            panic!("{component} loads");
        };
        let text = error.to_string();
        assert!(text.contains(expected), "no `{expected}` in {text}");
    }
    let whole = with(&format!("becomes(on_break: {bed}), half, {tall}"));
    assert!(whole.is_ok(), "{:?}", whole.err());
}

/// Every mistake of a `becomes` component is reported at its line, all at once.
#[test]
fn what_a_block_leaves_is_refused_where_it_cannot_be() {
    let water = fluid_file(SPREAD, MOTION);
    let pack = |src: &str| {
        crate::test_support::shipped_with(&[
            ("heap.ron", src),
            ("foam.ron", "(color: (1, 1, 1), components: [floodable()])"),
            ("stone.ron", "(color: (1, 1, 1))"),
            ("water.ron", water.as_str()),
        ])
    };
    let refused = |src: &str, expected: &str| {
        let Err(error) = pack(src) else {
            panic!("{src} loads");
        };
        let text = error.to_string();
        assert!(
            text.contains("heap.ron:2:3") && text.contains(expected),
            "no `{expected}` in {text}"
        );
    };
    for (component, expected) in [
        ("becomes()", "`becomes` names no block"),
        ("becomes(keeps: false)", "`becomes` names no block"),
        (
            r#"becomes(on_break: "mossholm:gone")"#,
            "`on_break` names `mossholm:gone`, which is no block of the packs",
        ),
        (
            r#"becomes(on_break: "mossholm:air")"#,
            "`on_break` names `mossholm:air`, which is nothing",
        ),
        (
            r#"becomes(on_break: "mossholm_survival:heap")"#,
            "`on_break` names `mossholm_survival:heap`, the block itself",
        ),
        (
            r#"becomes(on_break: "mossholm_survival:water")"#,
            "`on_break` names `mossholm_survival:water`, a fluid",
        ),
        (
            r#"becomes(on_wash: "mossholm_survival:stone")"#,
            "it needs `floodable`",
        ),
        (
            r#"becomes(on_unsupported: "mossholm_survival:stone")"#,
            "it needs `requires_support`",
        ),
        (
            r#"becomes(on_wash: "mossholm_survival:foam"), floodable()"#,
            "`on_wash` names `mossholm_survival:foam`, which a fluid washes away too",
        ),
    ] {
        refused(
            &format!("(color: (1, 1, 1), components: [\n  {component},\n])"),
            expected,
        );
    }
    refused(
        "(color: (1, 1, 1), breakable: false, components: [\n  becomes(on_break: \"mossholm_survival:stone\"),\n])",
        "`on_break` on a block no player breaks",
    );
    // Losses that come by themselves never lead back to a block, by a wash, a lost support or
    // both; a player's break may.
    let leaves = |heap: &str, mud: &str| {
        let file = |component: &str| {
            format!(
                "(color: (1, 1, 1), components: [\n  {component}, floodable(), \
                 requires_support(side: above),\n])"
            )
        };
        let [heap, mud] = [heap, mud].map(file);
        crate::test_support::shipped_with(&[("heap.ron", heap.as_str()), ("mud.ron", mud.as_str())])
    };
    let [heap, mud] = ["heap", "mud"].map(|name| format!("\"mossholm_survival:{name}\""));
    let round = leaves(
        &format!("becomes(on_unsupported: {mud})"),
        &format!("becomes(on_unsupported: {heap})"),
    );
    let text = round
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    for file in ["heap.ron:2:3", "mud.ron:2:3"] {
        assert!(
            text.contains(file) && text.contains("they would go on for ever"),
            "{file}: {text}"
        );
    }
    let broken = leaves(
        &format!("becomes(on_unsupported: {mud}, on_break: {mud})"),
        &format!("becomes(on_break: {heap})"),
    );
    assert!(broken.is_ok(), "{:?}", broken.err());
    // Never beside a half, which shares its cell.
    let found = errors(&[block(
        "heap",
        r#"(color: (1, 1, 1), components: [becomes(on_break: "mossholm:dirt"), half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])"#,
    )]);
    assert_has(&found, "`becomes` and `half_cell` on one block");
}
