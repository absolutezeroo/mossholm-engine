//! Components (step B1-6a): the three `ron` behaviours the two-pass read relies on, the file
//! syntax, every rule, and positioned errors.

use ron::value::RawValue;

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use crate::{LoadError, load_engine_pack};

#[derive(serde::Deserialize)]
struct Shell<'a> {
    #[serde(borrow)]
    list: Vec<&'a RawValue>,
}

/// The report's three unverified `ron` behaviours, pinned: a `&RawValue` in a `Vec` borrows a
/// part of the source, `trim` keeps it one, and an error in a raw value parsed alone is
/// placed from the value's own 1:1.
#[test]
fn raw_values_are_parts_of_the_source_and_errors_start_at_their_own_origin() {
    let src = "(list: [\n    half ,\n    orientable(family: sideways),\n])";
    let shell: Shell<'_> = ron::from_str(src).unwrap();
    let range = src.as_ptr() as usize..src.as_ptr() as usize + src.len();
    for raw in &shell.list {
        assert!(range.contains(&(raw.get_ron().as_ptr() as usize)));
        assert!(range.contains(&(raw.trim().get_ron().as_ptr() as usize)));
    }
    assert_eq!(shell.list[0].trim().get_ron(), "half");
    let error = parse::parse_component(shell.list[1].trim().get_ron()).unwrap_err();
    // `sideways` starts at the 20th character of `orientable(family: sideways)`.
    assert_eq!(
        (error.span.start.line, error.span.start.col),
        (1, 20),
        "{error}"
    );
    assert_eq!(parse::start_of(src, shell.list[1].trim().get_ron()), (3, 5));
}

fn block(name: &str, src: &str) -> (String, String) {
    (format!("{name}.ron"), src.to_owned())
}

const AIR: &str = "(solid: false, opaque: false, color: (0, 0, 0))";

fn load(files: &[(String, String)]) -> Result<game_voxel::BlockRegistry, LoadError> {
    let mut all = vec![block("air", AIR)];
    all.extend(files.iter().cloned());
    all.sort();
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &all)
}

/// Every message of a refused load.
fn errors(files: &[(String, String)]) -> Vec<String> {
    match load(files) {
        Err(LoadError::Invalid(errors)) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected a refused load, got {other:?}"),
    }
}

fn assert_has(errors: &[String], expected: &str) {
    assert!(
        errors.iter().any(|error| error.contains(expected)),
        "{expected:?} not in {errors:#?}"
    );
}

/// The syntax, pinned: a unit component is a bare name, a struct one has named fields, and
/// traits generate their properties with their defaults.
#[test]
fn traits_generate_their_properties() {
    let registry = load(&[
        block(
            "furnace",
            r#"(color: (9, 9, 9), properties: { "lit": bool }, components: [orientable(family: horizontal), replaceable])"#,
        ),
        block(
            "log",
            "(color: (1, 1, 1), components: [orientable(family: axis)])",
        ),
        block(
            "slab",
            r#"(color: (2, 2, 2), components: [half], default: { "half": "top" })"#,
        ),
        block(
            "piston",
            "(color: (3, 3, 3), components: [orientable(family: facing)])",
        ),
    ])
    .unwrap();
    let default = |name: &str| {
        let block = registry.type_of(name).unwrap();
        registry
            .default_state(block)
            .and_then(|id| registry.name(id))
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        default("mossholm:furnace"),
        "mossholm:furnace[facing=north,lit=false]"
    );
    assert_eq!(default("mossholm:log"), "mossholm:log[axis=y]");
    assert_eq!(default("mossholm:slab"), "mossholm:slab[half=top]");
    assert_eq!(default("mossholm:piston"), "mossholm:piston[facing=north]");
    let furnace = registry.type_of("mossholm:furnace").unwrap();
    let facing = registry.property_id(furnace, "facing").unwrap();
    let values = &registry.properties(furnace)[usize::from(facing.0)].values;
    assert_eq!(values, &["north", "east", "south", "west"]);
    let piston = registry.type_of("mossholm:piston").unwrap();
    assert_eq!(registry.properties(piston)[0].values.len(), 6);
}

/// Every bad component of a file is reported, each at its own line and column, together
/// with the other files' errors.
#[test]
fn every_component_error_is_positioned() {
    let found = errors(&[
        block(
            "bad",
            "(\n    color: (1, 1, 1),\n    components: [\n        sparkle,\n        orientable(family: sideways),\n        orientable(family: axis, extra: 1),\n    ],\n)",
        ),
        block("worse", "(color: (1, 1, 1), components: [half(top: true)])"),
    ]);
    let file = format!("{ENGINE_DIR}/blocks/bad.ron");
    assert_has(&found, &format!("{file}:4:9: components[0]:"));
    assert_has(&found, &format!("{file}:5:28: components[1]:"));
    assert_has(&found, &format!("{file}:6:34: components[2]:"));
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/worse.ron:1:"));
    assert_eq!(found.len(), 4, "{found:#?}");
}

/// A permutation over the block's own properties: values as booleans, integers, texts or
/// lists of them; components replacing the root's; a component of every kind once per list.
#[test]
fn permutations_load_and_their_conditions_are_checked() {
    let ok = r#"(
        color: (1, 1, 1),
        properties: { "lit": bool, "age": int(0, 3) },
        components: [orientable(family: horizontal), script(id: "mossholm:press", params: { "cycle": 200, "names": ["a"], "on": true })],
        permutations: [
            (when: { "lit": true }, components: [script(id: "mossholm:press", params: { "cycle": 100 })]),
            (when: { "age": [2, 3], "facing": "north", "lit": false }, components: [replaceable]),
        ],
    )"#;
    load(&[block("press", ok)]).unwrap();
    let bad = r#"(
        color: (1, 1, 1),
        properties: { "lit": bool },
        components: [half],
        permutations: [
            (when: { "wet": true }, components: [replaceable]),
            (when: { "lit": "maybe" }, components: [replaceable]),
            (when: {}, components: [replaceable]),
            (when: { "lit": true }, components: [orientable(family: axis)]),
        ],
    )"#;
    let found = errors(&[block("bad", bad)]);
    assert_has(
        &found,
        "permutations[0].when: the block has no property `wet`",
    );
    assert_has(
        &found,
        "permutations[1].when: `maybe` is not a value of `lit`",
    );
    assert_has(&found, "permutations[2].when: an empty condition");
    assert_has(
        &found,
        "`orientable` is the same for every state: it belongs in the root `components` list",
    );
}

/// Two permutations that match one state and set one kind are refused, never "the later
/// wins"; disjoint conditions, or other kinds, are fine.
#[test]
fn permutations_setting_one_kind_for_one_state_are_refused() {
    let file = |second: &str| {
        format!(
            r#"(
            color: (1, 1, 1),
            properties: {{ "lit": bool, "age": int(0, 3) }},
            permutations: [
                (when: {{ "lit": true }}, components: [replaceable]),
                (when: {second}, components: [replaceable]),
            ],
        )"#
        )
    };
    let found = errors(&[block("clash", &file(r#"{ "age": [1, 2] }"#))]);
    assert_has(
        &found,
        "permutations[1]: permutations[0] also sets `replaceable` for some state both match",
    );
    load(&[block("apart", &file(r#"{ "lit": false, "age": 1 }"#))]).unwrap();
}

/// The other rules: one component of a kind per list, a trait's property not declared again,
/// two traits for one property, script ids, params, the caps.
#[test]
fn component_rules_are_enforced() {
    let many = (0..=MAX_COMPONENTS)
        .map(|index| format!(r#"script(id: "mossholm:s{index}", params: {{}})"#))
        .collect::<Vec<_>>()
        .join(", ");
    let deep = format!(
        r#"script(id: "mossholm:deep", params: {}1{})"#,
        "[".repeat(MAX_PARAM_DEPTH),
        "]".repeat(MAX_PARAM_DEPTH)
    );
    let found = errors(&[
        block(
            "twice",
            "(color: (1, 1, 1), components: [replaceable, replaceable])",
        ),
        block(
            "declared",
            r#"(color: (1, 1, 1), properties: { "half": bool }, components: [half])"#,
        ),
        block(
            "facing",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), orientable(family: facing)])",
        ),
        block(
            "foreign",
            r#"(color: (1, 1, 1), components: [script(id: "othermod:x", params: {})])"#,
        ),
        block(
            "badid",
            r#"(color: (1, 1, 1), components: [script(id: "no namespace", params: {})])"#,
        ),
        block(
            "float",
            r#"(color: (1, 1, 1), components: [script(id: "mossholm:f", params: { "speed": 1.5 })])"#,
        ),
        block("deep", &format!("(color: (1, 1, 1), components: [{deep}])")),
        block("many", &format!("(color: (1, 1, 1), components: [{many}])")),
    ]);
    assert_has(
        &found,
        "components[1]: `replaceable` is already components[0]",
    );
    assert_has(&found, "`half` is reserved: the `half` trait generates it");
    assert_has(&found, "`orientable` is already components[0]");
    assert_has(
        &found,
        "`othermod` is neither this pack nor one of its dependencies",
    );
    assert_has(
        &found,
        "script id `no namespace` is not a `namespace:name` id",
    );
    assert_has(&found, "never floats");
    assert_has(
        &found,
        &format!("params nest deeper than {MAX_PARAM_DEPTH}"),
    );
    assert_has(&found, &format!("more than {MAX_COMPONENTS} components"));
}

/// A component's text past its cap is refused before it is parsed.
#[test]
fn a_component_past_its_byte_cap_is_refused() {
    let long = "a".repeat(MAX_COMPONENT_BYTES);
    let found = errors(&[block(
        "long",
        &format!(
            r#"(color: (1, 1, 1), components: [script(id: "mossholm:x", params: {{ "t": "{long}" }})])"#
        ),
    )]);
    assert_has(
        &found,
        &format!("past the {MAX_COMPONENT_BYTES} a component may take"),
    );
}

/// Script params are plain data: what each value becomes.
#[test]
fn script_params_become_plain_data() {
    let registry_ok = load(&[block(
        "p",
        r#"(color: (1, 1, 1), components: [script(id: "mossholm:p", params: { "n": -3, "t": "x", "b": false, "l": [1, 2], "m": { "k": 4 } })])"#,
    )]);
    registry_ok.unwrap();
    let raw = RawValue::from_ron(
        r#"script(id: "mossholm:p", params: { "n": -3, "l": [true], "m": { "k": "v" } })"#,
    )
    .unwrap();
    let Component::Script { params, .. } = parse::parse_component(raw.get_ron()).unwrap() else {
        panic!("a script");
    };
    let expected = ScriptParam::Map(
        [
            (
                "l".to_owned(),
                ScriptParam::List(vec![ScriptParam::Bool(true)]),
            ),
            (
                "m".to_owned(),
                ScriptParam::Map(
                    [("k".to_owned(), ScriptParam::Text("v".to_owned()))]
                        .into_iter()
                        .collect(),
                ),
            ),
            ("n".to_owned(), ScriptParam::Int(-3)),
        ]
        .into_iter()
        .collect(),
    );
    assert_eq!(params, expected);
}

/// Every component has a scope, traits are the generating ones.
#[test]
fn scopes_classify_every_component() {
    assert_eq!(
        scope(&Component::Orientable {
            family: Family::Axis
        }),
        Scope::Trait
    );
    assert_eq!(scope(&Component::Half), Scope::Trait);
    assert_eq!(scope(&Component::Replaceable), Scope::Shared);
    assert_eq!(
        scope(&Component::Script {
            id: "a:b".to_owned(),
            params: ScriptParam::Bool(true)
        }),
        Scope::Server
    );
}

/// Step B1-6b: a trait's property name is reserved even without the trait.
#[test]
fn trait_property_names_are_reserved() {
    let found = errors(&[block(
        "plain",
        r#"(color: (1, 1, 1), properties: { "facing": enum(["up", "down"]), "axis": bool, "rotation": int(0, 3) })"#,
    )]);
    assert_has(
        &found,
        "`rotation` is reserved: the `orientable` trait generates it",
    );
    assert_has(
        &found,
        "`facing` is reserved: the `orientable` trait generates it",
    );
    assert_has(
        &found,
        "`axis` is reserved: the `orientable` trait generates it",
    );
}

/// Step K6: a block of eight or sixteen ways has a `rotation` whose values mean the same in both,
/// and its shapes make the nearest quarter turn.
#[test]
fn a_block_turns_by_eighths_or_sixteenths() {
    let shaped = |family: &str| {
        format!(
            "(color: (1, 1, 1), components: [orientable(family: {family}), \
             shape(collision: boxes([(2, 0, 7, 14, 16, 9)]))])"
        )
    };
    let registry = load(&[
        block("eight", &shaped("eight_way")),
        block("sixteen", &shaped("sixteen_way")),
    ])
    .unwrap();
    let values = |name: &str| {
        let block = registry.type_of(name).unwrap();
        let [property] = registry.properties(block) else {
            panic!("{name}: one property");
        };
        assert_eq!(property.name, "rotation");
        property.values.clone()
    };
    let sixteen: Vec<String> = (0..16).map(|value| value.to_string()).collect();
    assert_eq!(values("mossholm:sixteen"), sixteen);
    let eight: Vec<String> = sixteen.iter().step_by(2).cloned().collect();
    assert_eq!(values("mossholm:eight"), eight);
    for name in ["eight", "sixteen"] {
        let block = registry.type_of(&format!("mossholm:{name}")).unwrap();
        let default = registry.default_state(block).unwrap();
        assert_eq!(
            registry.name(default),
            Some(format!("mossholm:{name}[rotation=0]").as_str())
        );
        for (rotation, along_x) in [(0, true), (2, true), (4, false), (6, false), (8, true)] {
            let id = registry
                .id_of(&format!("mossholm:{name}[rotation={rotation}]"))
                .unwrap();
            let [one] = registry.collision(id).boxes() else {
                panic!("one box");
            };
            assert_eq!(one.max[0] - one.min[0] == 12, along_x, "{name} {rotation}");
        }
    }
}

/// What cannot be drawn turned in its cell is refused at the component that turns it, once: a
/// block that fills its cell, or hides a neighbour's face; and halves, which share their cell.
#[test]
fn a_block_that_fills_its_cell_never_turns_finely() {
    let expected = "whole.ron:2:15: orientable: a block that turns by less than a quarter turn";
    for rest in [
        "",
        ", requires_support(side: below)",
        ", shape(collision: full)",
        // Opaque, it hides the whole of what is under it.
        ", shape(collision: boxes([(0, 0, 0, 16, 1, 16)]))",
    ] {
        let src =
            format!("(color: (1, 1, 1),\n components: [orientable(family: eight_way){rest}])");
        let found = errors(&[block("whole", &src)]);
        assert_has(&found, expected);
        assert_eq!(found.len(), 1, "{rest}: {found:#?}");
    }
    let seen_through = "(color: (1, 1, 1), opaque: false, components: [orientable(family: \
                        eight_way), shape(collision: boxes([(0, 0, 0, 16, 1, 16)]))])";
    assert!(load(&[block("whole", seen_through)]).is_ok());
    for family in ["eight_way", "sixteen_way"] {
        let found = errors(&[block(
            "whole",
            &format!(
                "(color: (1, 1, 1), opaque: false, components: [orientable(family: {family}), \
                 half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])"
            ),
        )]);
        assert_has(
            &found,
            &format!("`half_cell` and `orientable(family: {family})` on one block"),
        );
    }
}

/// Step B1-6b: per-state flags. `replaceable` reaches the states its list holds it for
/// (root, or a matching permutation); `PLACEABLE` is on the default state only.
#[test]
fn components_compile_into_per_state_flags() {
    use game_voxel::BlockFlags;
    let registry = load(&[block(
        "snow",
        r#"(
            color: (1, 1, 1),
            properties: { "deep": bool, "age": int(0, 2) },
            default: { "age": "1" },
            components: [half],
            permutations: [(when: { "deep": false, "age": [0, 1] }, components: [replaceable])],
        )"#,
    )])
    .unwrap();
    let flags = |key: &str| registry.flags(registry.id_of(key).unwrap());
    for (key, replaceable, placeable) in [
        ("mossholm:snow[age=0,deep=false,half=bottom]", true, false),
        ("mossholm:snow[age=1,deep=false,half=bottom]", true, true),
        ("mossholm:snow[age=1,deep=false,half=top]", true, false),
        ("mossholm:snow[age=2,deep=false,half=bottom]", false, false),
        ("mossholm:snow[age=1,deep=true,half=bottom]", false, false),
    ] {
        assert_eq!(
            flags(key).contains(BlockFlags::REPLACEABLE),
            replaceable,
            "{key}"
        );
        assert_eq!(
            flags(key).contains(BlockFlags::PLACEABLE),
            placeable,
            "{key}"
        );
    }
    // Air has no `replaceable` (placing into air is the plain rule).
    let air = registry.id_of(game_voxel::AIR_NAME).unwrap();
    assert!(!registry.flags(air).contains(BlockFlags::REPLACEABLE));
}

/// Step B1-10: `requires_support` and `connects` are carried by the block type; both are per
/// type (root list only), and a group is a `namespace:name` id of any pack.
#[test]
fn support_and_connection_groups_compile_into_the_type() {
    let registry = load(&[
        block(
            "fence",
            r#"(color: (1, 1, 1), components: [connects(group: "othermod:wooden_fences")])"#,
        ),
        block(
            "gate",
            r#"(color: (1, 1, 1), components: [connects(group: "othermod:wooden_fences"), orientable(family: horizontal)])"#,
        ),
        block(
            "flower",
            "(solid: false, color: (1, 1, 1), components: [requires_support(side: below)])",
        ),
        block("stone", "(color: (1, 1, 1))"),
    ])
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (fence, gate, flower, stone) = (
        id("mossholm:fence"),
        id("mossholm:gate[facing=east]"),
        id("mossholm:flower"),
        id("mossholm:stone"),
    );
    assert!(registry.connects(fence, gate) && registry.connects(gate, fence));
    assert!(!registry.connects(fence, stone) && !registry.connects(stone, stone));
    // Step B3-5a: what a state needs to stand (the whole face below by default).
    assert_eq!(
        registry.required_support(flower),
        Some(game_voxel::Need {
            face: game_voxel::Face::NegY,
            area: game_voxel::FaceSupport::Full,
        })
    );
    assert_eq!(registry.required_support(fence), None);
    let found = errors(&[
        block(
            "badgroup",
            r#"(color: (1, 1, 1), components: [connects(group: "no namespace")])"#,
        ),
        block(
            "perstate",
            r#"(color: (1, 1, 1), properties: { "lit": bool }, permutations: [(when: { "lit": true }, components: [requires_support(side: below)])])"#,
        ),
        block(
            "side",
            "(color: (1, 1, 1), components: [requires_support(side: beside)])",
        ),
        block(
            "longgroup",
            &format!(
                r#"(color: (1, 1, 1), components: [connects(group: "a:{}")])"#,
                "a".repeat(game_voxel::MAX_BLOCK_NAME_LEN)
            ),
        ),
    ]);
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/longgroup.ron:1:"));
    assert_has(
        &found,
        "connection group `no namespace` is not a `namespace:name` id",
    );
    assert_has(
        &found,
        "`requires_support` is the same for every state: it belongs in the root `components` list",
    );
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/side.ron:1:"));
}

/// Step B3-5a: `on` names the blocks a type stands on, blocks of the pack, each once; a bad
/// name is reported at its component's line.
#[test]
fn the_blocks_a_type_stands_on_are_blocks_of_the_pack() {
    let registry = load(&[
        block("dirt", "(color: (1, 1, 1))"),
        block(
            "flower",
            r#"(solid: false, color: (1, 1, 1), components: [requires_support(side: below, on: ["mossholm:grass", "mossholm:dirt"])])"#,
        ),
        block("grass", "(color: (1, 1, 1))"),
        block("stone", "(color: (1, 1, 1))"),
    ])
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let flower = id("mossholm:flower");
    // Sorted whatever the file's order.
    assert_eq!(
        registry.support_on(flower),
        ["mossholm:dirt".to_owned(), "mossholm:grass".to_owned()]
    );
    assert!(registry.stands_on(flower, id("mossholm:dirt")));
    assert!(registry.stands_on(flower, id("mossholm:grass")));
    assert!(!registry.stands_on(flower, id("mossholm:stone")));
    let found = errors(&[
        block("dirt", "(color: (1, 1, 1))"),
        block(
            "flower",
            "(solid: false, color: (1, 1, 1), components: [\n  requires_support(side: below, on: [\"mossholm:dirt\", \"mossholm:dirt\", \"mossholm:moss\"]),\n])",
        ),
    ]);
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/flower.ron:2:"));
    assert_has(&found, "`on` names `mossholm:dirt` twice");
    assert_has(
        &found,
        "`on` names `mossholm:moss`, which is no block of the pack",
    );
    // All lists together name at most one block per block of the pack (the snapshot's bound,
    // review of B3-5a): three blocks with air, four names in all, refused at the list that
    // crosses it.
    let found = errors(&[
        block(
            "dirt",
            r#"(color: (1, 1, 1), components: [requires_support(side: below, on: ["mossholm:air", "mossholm:flower"])])"#,
        ),
        block(
            "flower",
            "(solid: false, color: (1, 1, 1), components: [\n  requires_support(side: below, on: [\"mossholm:dirt\", \"mossholm:flower\"]),\n])",
        ),
    ]);
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/flower.ron:2:"));
    assert_has(
        &found,
        "the `on` lists of the pack name more blocks in all than the pack has (3)",
    );
}

/// The owner's audit, F04-A: one type using every B1 component at once (a trait of four
/// facings, a half, a support, a group, a script, two permutations), checked on this type
/// alone: its states, flags, default, the script's params per state, and the refusals around
/// it (one more property past the 64 states, two permutations setting one kind, a per-type
/// component in a permutation).
#[test]
fn the_audit_fixture_uses_every_component_and_its_limits_hold() {
    const FIXTURE: &str = r#"(
        color: (85, 110, 125),
        solid: true,
        opaque: false,
        properties: { "active": bool, "level": int(0, 3) },
        default: { "active": "false", "level": "0" },
        components: [
            orientable(family: horizontal),
            half,
            requires_support(side: below),
            connects(group: "mossholm:fixture_group"),
            script(id: "mossholm:fixture", params: { "cost": 10 }),
            shape(collision: boxes([(0, 0, 0, 16, 8, 16)])),
        ],
        permutations: [
            (when: { "active": false }, components: [replaceable]),
            (when: { "level": [2, 3] }, components: [support(faces: { up: full })]),
            (when: { "active": true }, components: [
                script(id: "mossholm:fixture", params: { "cost": 20 }),
            ]),
        ],
    )"#;
    use game_voxel::BlockFlags;
    let registry = load(&[block("fixture", FIXTURE)]).unwrap();
    let fixture = registry.type_of("mossholm:fixture").unwrap();
    let states: Vec<_> = registry
        .ids()
        .filter(|&id| registry.block_type(id) == Some(fixture))
        .collect();
    let count = |flag: BlockFlags| states.iter().filter(|&&id| registry.is(id, flag)).count();
    assert_eq!(
        states.len(),
        64,
        "4 facings x 2 halves x 2 actives x 4 levels"
    );
    assert_eq!(count(BlockFlags::REPLACEABLE), 32, "the inactive half");
    assert_eq!(count(BlockFlags::SOLID), 64);
    assert_eq!(count(BlockFlags::OPAQUE), 0);
    assert_eq!(count(BlockFlags::PLACEABLE), 1, "the default state only");
    assert_eq!(
        registry
            .default_state(fixture)
            .and_then(|id| registry.name(id)),
        Some("mossholm:fixture[active=false,facing=north,half=bottom,level=0]")
    );
    assert_eq!(
        registry.required_support(states[0]).map(|need| need.face),
        Some(game_voxel::Face::NegY)
    );
    // Step B3-1b: every state declares shapes; a slab collides, so all stay solid; its top is
    // offered where the slab is flipped up (32) or the permutation names it (levels 2 and 3
    // of the bottom half: 16).
    assert_eq!(registry.type_shape_sets(fixture).len(), 64);
    let top_offered = states
        .iter()
        .filter(|&&id| {
            registry.support_offered(id, game_voxel::Face::PosY) == game_voxel::FaceSupport::Full
        })
        .count();
    assert_eq!(top_offered, 48);
    assert_eq!(
        registry.connects_group(states[0]),
        Some("mossholm:fixture_group")
    );
    // The script's params per state, before any projection into shared columns: 10 where
    // inactive, 20 where active (the permutation replaces the root's script).
    let pack = crate::parse_manifest(ENGINE_MANIFEST).unwrap();
    let (entries, parse_errors) =
        crate::blocks::parse_block_files(&pack, ENGINE_DIR, &[("fixture.ron", FIXTURE)]);
    assert!(parse_errors.is_empty(), "{parse_errors:?}");
    let entry = entries.first().unwrap();
    let def = entry.block_type().unwrap();
    for (index, key) in def.state_keys().iter().enumerate() {
        let cost = of_state(entry, &def, index)
            .into_iter()
            .find_map(|component| match component {
                Component::Script { params, .. } => Some(params.clone()),
                _ => None,
            })
            .unwrap();
        let is_active = key.contains("active=true");
        let expected = if is_active { 20 } else { 10 };
        assert_eq!(
            cost,
            ScriptParam::Map([("cost".to_owned(), ScriptParam::Int(expected))].into()),
            "{key}"
        );
    }
    // One independent bool more: 128 states, refused without raising the cap.
    let more = FIXTURE.replace(r#""active": bool,"#, r#""active": bool, "wet": bool,"#);
    let found = errors(&[block("fixture", &more)]);
    assert_has(&found, "has more than 16 properties or 64 states");
    // Two active permutations setting the same component: refused where it is.
    let clash = FIXTURE.replace(
        r#"(when: { "active": false }, components: [replaceable]),"#,
        r#"(when: { "active": false }, components: [replaceable]), (when: { "level": 0 }, components: [replaceable]),"#,
    );
    let found = errors(&[block("fixture", &clash)]);
    assert_has(&found, "also sets `replaceable` for some state both match");
    // `connects` moved into a permutation: a per-type component, refused there.
    let moved = FIXTURE
        .replace(r#"connects(group: "mossholm:fixture_group"),"#, "")
        .replace(
            "components: [replaceable]),",
            r#"components: [replaceable, connects(group: "mossholm:fixture_group")]),"#,
        );
    let found = errors(&[block("fixture", &moved)]);
    assert_has(
        &found,
        "`connects` is the same for every state: it belongs in the root `components` list",
    );
}

const GATE: &str = r#"(
    color: (1, 2, 3),
    properties: { "open": enum(["closed", "front", "back"]) },
    components: [orientable(family: horizontal), swing(property: "open")],
)"#;

/// ADR 0041: `swing` names an enum of three values; an interact opens a closed gate away from
/// the player and closes an open one, the facing untouched; the swing goes through the
/// snapshot.
#[test]
fn a_swing_opens_away_from_the_player_and_closes() {
    let registry = crate::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("gate.ron", GATE),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let closed = id("mossholm:gate[facing=east,open=closed]");
    assert_eq!(registry.front_face(closed), Some(game_voxel::Face::PosX));
    assert_eq!(
        registry.swung(closed, true),
        Some(id("mossholm:gate[facing=east,open=back]")),
        "a player in front opens it toward the back"
    );
    assert_eq!(
        registry.swung(closed, false),
        Some(id("mossholm:gate[facing=east,open=front]"))
    );
    for open in ["front", "back"] {
        let state = id(&format!("mossholm:gate[facing=east,open={open}]"));
        assert_eq!(registry.swung(state, true), Some(closed));
        assert_eq!(registry.swung(state, false), Some(closed));
    }
    assert_eq!(registry.swung(game_voxel::BlockId::AIR, true), None);
    let built = crate::build_snapshot(&registry).unwrap();
    let verified =
        crate::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry(), &registry.without_aliases());
}

/// A `swing` without a horizontal facing, naming an undeclared property, or a property that is
/// not three values, is refused at its line.
#[test]
fn a_swing_is_refused_where_it_cannot_work() {
    let refused = |src: &str| {
        let result = crate::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("gate.ron", src),
            ],
        );
        match result {
            Err(crate::LoadError::Invalid(errors)) => errors.iter().any(|e| {
                matches!(e, ContentError::Component { at, message, .. }
                    if at == "swing" || message.starts_with("`swing` needs"))
            }),
            other => panic!("expected content errors, got {other:?}"),
        }
    };
    assert!(refused(
        &GATE.replace("orientable(family: horizontal), ", "")
    ));
    assert!(refused(&GATE.replace(
        r#"swing(property: "open")"#,
        r#"swing(property: "shut")"#
    )));
    assert!(refused(
        &GATE.replace(r#"enum(["closed", "front", "back"])"#, "bool")
    ));
}

/// ADR 0042: a block glows per state: a furnace lit through its permutation emits its light
/// tinted by its colour, unlit it emits nothing, and a plain `light` is white.
#[test]
fn a_lit_state_glows_through_its_permutation() {
    let registry = crate::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "furnace.ron",
                r#"(color: (1, 1, 1), properties: { "lit": bool },
                    permutations: [(when: { "lit": true },
                        components: [light(level: 13, color: (255, 170, 90))])])"#,
            ),
            (
                "lantern.ron",
                "(color: (1, 1, 1), components: [light(level: 15)])",
            ),
        ],
    )
    .unwrap();
    let emits = |key: &str| registry.emission(registry.id_of(key).unwrap()).channels();
    // 13 × 170 / 255 = 8.67 and 13 × 90 / 255 = 4.59, each rounded.
    assert_eq!(emits("mossholm:furnace[lit=true]"), [13, 9, 5]);
    assert_eq!(emits("mossholm:furnace[lit=false]"), [0, 0, 0]);
    assert_eq!(emits("mossholm:lantern"), [15, 15, 15]);
    assert_eq!(emits("mossholm:air"), [0, 0, 0]);
}

/// ADR 0042: a level past 15 is refused at the component's line, in the root list as in a
/// permutation.
#[test]
fn a_light_past_fifteen_is_refused_at_its_line() {
    for src in [
        "(color: (1, 1, 1),\n components: [light(level: 16)])",
        "(color: (1, 1, 1), properties: { \"lit\": bool },\n permutations: [(when: { \"lit\": true }, components: [light(level: 200)])])",
    ] {
        let result = crate::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("lamp.ron", src),
            ],
        );
        match result {
            Err(LoadError::Invalid(errors)) => assert!(
                errors.iter().any(|e| matches!(
                    e,
                    ContentError::Component { at, line: 2, message, .. }
                        if at.ends_with("components[0]") && message.contains("past 15")
                )),
                "{errors:?}"
            ),
            other => panic!("expected content errors, got {other:?}"),
        }
    }
}

/// ADR 0051: a `surface` moves bodies per state. A field left out keeps ordinary ground's
/// value, a permutation's `surface` replaces the root's for its states, a state without one
/// is ordinary ground, and a type all of whose states are ordinary ground keeps no list.
#[test]
fn a_surface_moves_bodies_per_state_through_its_permutation() {
    use game_voxel::Surface;
    let registry = load(&[
        block(
            "floor",
            r#"(color: (1, 1, 1), properties: { "wet": bool }, components: [surface(slip: 980)], permutations: [(when: { "wet": true }, components: [surface(speed: 400, jump: 0, bounce: 50, sneak_bounce: 25, bounce_max: 1.5, sprint: false)])])"#,
        ),
        block("plain", "(color: (1, 1, 1))"),
        block("neutral", "(color: (1, 1, 1), components: [surface()])"),
    ])
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.surface(id("mossholm:floor[wet=false]")),
        Surface {
            slip: 980,
            ..Surface::DEFAULT
        }
    );
    // The permutation's surface replaces the root's whole: its slip is ordinary again.
    assert_eq!(
        registry.surface(id("mossholm:floor[wet=true]")),
        Surface {
            slip: 600,
            speed: 400,
            jump: 0,
            bounce: 50,
            sneak_bounce: 25,
            bounce_max: 1500,
            sprint: false,
        }
    );
    assert_eq!(registry.surface(id("mossholm:plain")), Surface::DEFAULT);
    for name in ["mossholm:plain", "mossholm:neutral"] {
        let block = registry.block_type(id(name)).unwrap();
        assert!(registry.type_surface(block).is_empty(), "{name}");
    }
}

/// ADR 0051: a body climbs the states holding `climbable`, a permutation's replacing the root's
/// whole; a field left out is the ordinary climb's; each speed out of range is refused at the
/// component's line; never a fluid.
#[test]
fn a_block_is_climbed_as_its_state_says() {
    use game_voxel::Climb;
    let registry = load(&[
        block(
            "rope",
            r#"(color: (1, 1, 1), solid: false, properties: { "wet": bool }, components: [climbable(up: 1.5, push: false)], permutations: [(when: { "wet": true }, components: [climbable(up: 0.75, down: 8, sideways: 1, sneak_down: 2, jump: false)])])"#,
        ),
        block("vine", "(color: (1, 1, 1), solid: false, components: [climbable()])"),
    ])
    .unwrap();
    let climb = |key: &str| registry.climb(registry.id_of(key).unwrap());
    assert_eq!(
        climb("mossholm:rope[wet=false]"),
        Some(Climb {
            up: 1500,
            push: false,
            ..Climb::DEFAULT
        })
    );
    assert_eq!(
        climb("mossholm:rope[wet=true]"),
        Some(Climb {
            up: 750,
            down: 8000,
            sideways: 1000,
            sneak_down: 2000,
            push: true,
            jump: false,
        })
    );
    assert_eq!(climb("mossholm:vine"), Some(Climb::DEFAULT));
    assert_eq!(climb("mossholm:air"), None);
    for field in ["up", "down", "sideways", "sneak_down"] {
        for value in ["20.1", "-0.5", "NaN", "inf"] {
            let found = errors(&[block(
                "vine",
                &format!("(color: (1, 1, 1),\n components: [climbable({field}: {value})])"),
            )]);
            assert_has(&found, "vine.ron:2:");
            assert_has(
                &found,
                &format!("`{field}: {value}` is not a speed from 0 to 20"),
            );
        }
    }
    let fluid =
        fluid_file(SPREAD, MOTION).replacen("components: [", "components: [climbable(), ", 1);
    let found = errors(&[block("flow", &fluid)]);
    assert_has(&found, "`climbable` and `fluid` on one block");
}

/// ADR 0051: `drag`, `carries` and `lift` give each state its motion, a field left out its
/// ordinary value, the directions turned as the state is.
#[test]
fn a_block_moves_bodies_as_its_state_says() {
    use game_voxel::{Carry, Drag, Face, Lift, Motion};
    let registry = load(&[
        block(
            "belt",
            r#"(color: (1, 1, 1), properties: { "on": bool }, components: [orientable(family: horizontal)], permutations: [(when: { "on": true }, components: [carries(speed: 1.5, direction: right, walking: false)])])"#,
        ),
        block(
            "fan",
            "(color: (1, 1, 1), components: [orientable(family: facing), carries(), lift(direction: front, reach: 4, floats: true)])",
        ),
        block(
            "web",
            "(color: (1, 1, 1), solid: false, components: [drag(speed: 250, fall: 1.5, jump: 0, sprint: false)])",
        ),
        block("stream", "(color: (1, 1, 1), solid: false, components: [lift(), drag()])"),
    ])
    .unwrap();
    let motion = |key: &str| registry.motion(registry.id_of(key).unwrap());
    assert_eq!(motion("mossholm:belt[facing=north,on=false]"), Motion::NONE);
    let carried = |facing: &str| motion(&format!("mossholm:belt[facing={facing},on=true]")).carry;
    let carry = Carry {
        toward: Face::PosX,
        speed: 1500,
        walking: false,
        sneaking: true,
    };
    assert_eq!(carried("north"), Some(carry));
    assert_eq!(
        carried("east"),
        Some(Carry {
            toward: Face::PosZ,
            ..carry
        })
    );
    let fan = motion("mossholm:fan[facing=west]");
    assert_eq!(fan.carry.map(|carry| carry.toward), Some(Face::NegX));
    let lift = Lift {
        toward: Face::NegX,
        speed: 5000,
        time_ms: 500,
        reach: 4,
        fades: false,
        floats: true,
        sneaking: true,
    };
    assert_eq!(fan.lift, Some(lift));
    let up = motion("mossholm:fan[facing=up]");
    assert_eq!(up.carry, None, "no side to carry to");
    assert_eq!(up.lift.map(|lift| lift.toward), Some(Face::PosY));
    assert_eq!(
        motion("mossholm:web").drag,
        Some(Drag {
            speed: 250,
            fall: 1500,
            jump: 0,
            sprint: false,
            ..Drag::NONE
        })
    );
    let stream = motion("mossholm:stream");
    assert_eq!(stream.drag, Some(Drag::NONE));
    assert_eq!(stream.lift.map(|lift| lift.toward), Some(Face::PosY));
    assert_eq!(registry.motion_reach(), Some([4; 6]));
}

/// ADR 0051: each value of `drag`, `carries` and `lift` out of its range is refused at the
/// component's line; never on a fluid.
#[test]
fn hostile_motions_are_refused_where_they_are() {
    for (component, message) in [
        ("drag(speed: 1001)", "`speed: 1001` is past 1000"),
        ("drag(jump: 1001)", "`jump: 1001` is past 1000"),
        ("drag(fall: -1)", "`fall: -1` is not a speed from 0 to 60"),
        ("drag(rise: NaN)", "`rise: NaN` is not a speed from 0 to 60"),
        (
            "carries(speed: 20.1)",
            "`speed: 20.1` is not a speed from 0 to 20",
        ),
        ("carries(direction: up)", "`direction: up` is not a side"),
        (
            "lift(speed: inf)",
            "`speed: inf` is not a speed from 0 to 20",
        ),
        ("lift(time_ms: 10001)", "`time_ms: 10001` is past 10000"),
        ("lift(reach: 17)", "`reach: 17` is past 16 cells"),
    ] {
        let found = errors(&[block(
            "bad",
            &format!("(color: (1, 1, 1),\n components: [{component}])"),
        )]);
        assert_has(&found, "bad.ron:2:");
        assert_has(&found, message);
    }
    for name in ["drag", "carries", "lift"] {
        let with = format!("components: [{name}(), ");
        let fluid = fluid_file(SPREAD, MOTION).replacen("components: [", &with, 1);
        let found = errors(&[block("flow", &fluid)]);
        assert_has(&found, &format!("`{name}` and `fluid` on one block"));
    }
}

/// ADR 0051: each value out of its range is refused at the component's line, in the root list
/// or a permutation; a surface on a fluid is refused by the combination rules.
#[test]
fn a_surface_out_of_range_is_refused_at_its_line() {
    for (field, expected) in [
        ("slip: 599", "`slip: 599` is not a slipperiness"),
        ("slip: 991", "`slip: 991` is not a slipperiness"),
        ("speed: 2001", "`speed: 2001` is past 2000"),
        ("jump: 2001", "`jump: 2001` is past 2000"),
        ("bounce: 101", "`bounce: 101` is past 100"),
        ("sneak_bounce: 101", "`sneak_bounce: 101` is past 100"),
        (
            "bounce_max: 64.5",
            "`bounce_max: 64.5` is not a height from 0 to 64",
        ),
        ("bounce_max: NaN", "`bounce_max: NaN` is not a height"),
    ] {
        for src in [
            format!("(color: (1, 1, 1),\n components: [surface({field})])"),
            format!(
                "(color: (1, 1, 1), properties: {{ \"wet\": bool }},\n permutations: [(when: {{ \"wet\": true }}, components: [surface({field})])])"
            ),
        ] {
            let found = errors(&[block("floor", &src)]);
            assert_has(&found, "floor.ron:2:");
            assert_has(&found, expected);
        }
    }
    let found = errors(&[block(
        "pool",
        "(color: (1, 1, 1), solid: false, opaque: false, components: [surface(slip: 900), fluid(spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4), motion: (half_life_ms: 300, sprint_half_life_ms: 400, swim: 2.0, sprint: 4.0, rise: 2.0, sink: 1.0, current: 1.0), contact: (breathable: false, damage: 0, ignites: false, extinguishes: true, resets_fall: true))])",
    )]);
    assert_has(&found, "`surface` and `fluid` on one block");
}

/// ADR 0042: a permutation's `light(level: 0)` turns a root light off for its states; a type
/// all of whose states end dark keeps no light at all.
#[test]
fn a_permutation_turns_a_root_light_off() {
    let registry = crate::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "lantern.ron",
                r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [light(level: 15)],
                    permutations: [(when: { "lit": false }, components: [light(level: 0)])])"#,
            ),
            (
                "dead_lamp.ron",
                r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [light(level: 0)])"#,
            ),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry
            .emission(id("mossholm:lantern[lit=true]"))
            .channels(),
        [15; 3]
    );
    assert_eq!(
        registry
            .emission(id("mossholm:lantern[lit=false]"))
            .channels(),
        [0; 3]
    );
    let dead = registry
        .block_type(id("mossholm:dead_lamp[lit=true]"))
        .unwrap();
    assert!(registry.type_light(dead).is_empty());
}

/// ADR 0042 amendment of 2026-12-23: `dampens` is each state's, its `level` for the channels
/// that name none of their own, a permutation replacing the root's whole; one that takes nothing,
/// or a level past 15, is refused at its line.
#[test]
fn a_block_dampens_each_channel_of_light() {
    let registry = load(&[
        block(
            "shade",
            r#"(color: (1, 1, 1), opaque: false, properties: { "shut": bool },
                components: [dampens(level: 2, red: 0)],
                permutations: [(when: { "shut": true }, components: [dampens(blue: 15)])])"#,
        ),
        block(
            "veil",
            "(color: (1, 1, 1), components: [dampens(level: 0)])",
        ),
    ])
    .unwrap();
    let taken = |key: &str| registry.dampening(registry.id_of(key).unwrap()).channels();
    assert_eq!(taken("mossholm:shade[shut=false]"), [0, 2, 2]);
    assert_eq!(taken("mossholm:shade[shut=true]"), [0, 0, 15]);
    assert_eq!(taken("mossholm:air"), [0; 3]);
    let veil = registry.type_of("mossholm:veil").unwrap();
    assert!(registry.type_dampening(veil).is_empty());

    for (component, message) in [
        ("dampens()", "`dampens` takes nothing"),
        ("dampens(level: 16)", "level: 16 is past 15"),
        ("dampens(level: 1, green: 200)", "green: 200 is past 15"),
    ] {
        let src = format!("(color: (1, 1, 1),\n components: [{component}])");
        let found = errors(&[block("bad", &src)]);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_has(&found, "bad.ron:2:15: ");
        assert_has(&found, message);
    }
}

/// ADR 0042 amendment of 2026-12-20: `sky_cap` caps the sky entering every state of its type;
/// a level outside 1 to 14 is refused at its line.
#[test]
fn a_sky_cap_is_read_per_type_and_bounded() {
    let registry = crate::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "leaves.ron",
                "(color: (1, 1, 1), opaque: false, components: [sky_cap(level: 11)])",
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        registry.sky_cap(registry.id_of("mossholm:leaves").unwrap()),
        11
    );
    assert_eq!(registry.sky_cap(game_voxel::BlockId::AIR), 15);
    for level in [0, 15] {
        let src = format!("(color: (1, 1, 1),\n components: [sky_cap(level: {level})])");
        let result = crate::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("leaves.ron", &src),
            ],
        );
        match result {
            Err(LoadError::Invalid(errors)) => assert!(
                errors.iter().any(|e| matches!(
                    e,
                    ContentError::Component { line: 2, message, .. }
                        if message.contains("sky cap")
                )),
                "{errors:?}"
            ),
            other => panic!("expected content errors for {level}, got {other:?}"),
        }
    }
}

/// ADR 0022 stage D: `render: cutout` puts every state of the block in the cutout bucket
/// (`BlockFlags::CUTOUT`, through the snapshot as through the content), and a cutout block
/// declared opaque is refused.
#[test]
fn a_cutout_block_is_flagged_and_never_opaque() {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "leaves.ron",
            r#"(color: (1, 1, 1), opaque: false, render: cutout,
                properties: { "persistent": bool })"#,
        ),
    ];
    let registry = crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    for key in [
        "mossholm:leaves[persistent=false]",
        "mossholm:leaves[persistent=true]",
    ] {
        assert!(
            registry
                .flags(registry.id_of(key).unwrap())
                .contains(game_voxel::BlockFlags::CUTOUT),
            "{key}"
        );
    }
    assert!(
        !registry
            .flags(game_voxel::BlockId::AIR)
            .contains(game_voxel::BlockFlags::CUTOUT)
    );
    let built = crate::build_snapshot(&registry).unwrap();
    let verified =
        crate::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry(), &registry.without_aliases());
    let opaque = crate::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("leaves.ron", "(color: (1, 1, 1), render: cutout)"),
        ],
    );
    match opaque {
        Err(LoadError::Invalid(errors)) => assert!(
            errors.iter().any(
                |e| matches!(e, ContentError::OpaqueCutout(name) if name == "mossholm:leaves")
            ),
            "{errors:?}"
        ),
        other => panic!("expected the opaque cutout refused, got {other:?}"),
    }
}

/// Caves step C7: a speleothem's segment shows the part its stack gives it, read from the
/// cells below and above (never stored): the base against the rock, middles, the tip at the
/// free end; a stalactite (`half=top`) the same upside down.
#[test]
fn a_speleothem_takes_its_part_from_its_stack() {
    use game_voxel::{BlockId, Cell, Face, ShapeVariant};
    let registry = crate::test_support::shipped_registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let up = id("mossholm_survival:dripstone_spike[half=bottom]");
    let down = id("mossholm_survival:dripstone_spike[half=top]");
    let stone = id("mossholm_survival:stone");
    assert!(registry.derives_from_neighbours(up));
    // The x span of the part `id` shows between `below` and `above`.
    let part = |id: BlockId, below: BlockId, above: BlockId| {
        let variant = registry.variant_at(id, |face| match face {
            Face::NegY => Some(Cell::single(below)),
            Face::PosY => Some(Cell::single(above)),
            _ => Some(Cell::single(BlockId::AIR)),
        });
        assert!(matches!(variant, Some(ShapeVariant::Connected(_))));
        let shape = registry.selection_at(id, variant);
        let first = shape.boxes()[0];
        (first.min[0], first.max[0])
    };
    // The x span of each part's first (lowest) box: a flared foot, a column, a tip's step.
    let (base, middle, tip) = ((1, 15), (3, 13), (4, 12));
    // A stalagmite: rock below and more stack above is the base.
    assert_eq!(part(up, stone, up), base);
    assert_eq!(part(up, up, up), middle);
    assert_eq!(part(up, up, BlockId::AIR), tip);
    // Alone on the rock: a tip.
    assert_eq!(part(up, stone, BlockId::AIR), tip);
    // A stalactite: rock above and more stack below is the base, the tip hangs.
    assert_eq!(part(down, down, stone), base);
    assert_eq!(part(down, down, down), middle);
    assert_eq!(part(down, BlockId::AIR, down), tip);
    // A stalactite meeting a stalagmite: both continue, a column.
    assert_eq!(part(up, up, down), middle);
    // It stands on what it grows from: a centred 2 × 2 the tip's point itself offers.
    assert!(registry.stands_on(up, up) && registry.stands_on(up, stone));
    assert!(registry.stands_on(down, down) && registry.stands_on(down, stone));
    assert!(!registry.stands_on(up, BlockId::AIR));
}

/// `tapered` needs `half` and `connects`, and no other shape-giving component.
#[test]
fn a_speleothem_is_refused_where_its_stack_cannot_work() {
    let tapered = "tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])";
    let alone = errors(&[block(
        "spike",
        &format!("(color: (1, 2, 3), opaque: false, components: [{tapered}])"),
    )]);
    assert_has(&alone, "`tapered` needs `connects`");
    assert_has(&alone, "`tapered` needs `half`");
    let with_slab = errors(&[block(
        "spike",
        &format!(
            "(color: (1, 2, 3), opaque: false, components: [half, half_cell, connects(group: \"mossholm:g\"), {tapered}])"
        ),
    )]);
    assert_has(&with_slab, "`tapered` and `half_cell` on one block");
    let rising = errors(&[block(
        "spike",
        "(color: (1, 2, 3), opaque: false, components: [half, connects(group: \"mossholm:g\"), tapered(base: [(2, 0, 2, 14, 20, 14)], middle: [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])])",
    )]);
    assert_has(&rising, "rises past the cell");
}

/// A combination rule judges a permutation's components as it judges the root's: a state's
/// components are the root list with its permutations' in place (Bedrock's MCPE-238086 is the
/// same rule judged on one list). `shape` in a permutation of a connected or tapered block
/// would give that state a second shape beside the one its connections derive.
#[test]
fn a_component_in_a_permutation_breaks_a_combination_rule_as_in_the_root() {
    let tapered = "tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])";
    for (subject, roots) in [
        (
            "connected",
            r#"connects(group: "mossholm:g"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6)])"#.to_owned(),
        ),
        (
            "tapered",
            format!(r#"half, connects(group: "mossholm:g"), {tapered}"#),
        ),
    ] {
        let found = errors(&[block(
            "thing",
            &format!(
                r#"(color: (1, 1, 1), opaque: false, properties: {{ "wet": bool }}, components: [{roots}], permutations: [(when: {{ "wet": true }}, components: [shape(collision: full)])])"#
            ),
        )]);
        assert_has(&found, &format!("`{subject}` and `shape` on one block"));
    }
    // Reported where the excluded component is written: line 3, in its permutation.
    let found = errors(&[block(
        "post",
        "(color: (1, 1, 1), opaque: false, properties: { \"wet\": bool },\n components: [connects(group: \"mossholm:g\"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6)])],\n permutations: [(when: { \"wet\": true }, components: [shape(collision: full)])])",
    )]);
    assert_has(
        &found,
        "post.ron:3:54: permutations[0].components[0]: `connected` and `shape` on one block",
    );
}

/// One component of every kind, each in [`Component`]'s order: the `match` makes a new
/// kind a compile error here until it has its sample, and so its row in the rules.
fn one_of_each() -> Vec<Component> {
    let samples = vec![
        Component::Orientable {
            family: Family::Horizontal,
        },
        Component::Half,
        Component::HalfCell,
        Component::Replaceable,
        Component::RequiresSupport {
            side: SupportSide::Below,
            area: None,
            on: Vec::new(),
        },
        Component::Connects {
            group: "a:g".to_owned(),
        },
        Component::Shape {
            collision: None,
            selection: None,
        },
        Component::Support {
            faces: BTreeMap::new(),
        },
        Component::Corners,
        Component::Swing {
            property: "open".to_owned(),
        },
        Component::Interact {
            property: String::new(),
            action: InteractAction::Toggle,
            faces: None,
            sneaking: Sneaking::Refused,
            revert: None,
        },
        Component::Joins { groups: Vec::new() },
        Component::Connected {
            post: Vec::new(),
            arm: Vec::new(),
            full_faces: true,
            straight_post: true,
        },
        Component::Tapered {
            base: Vec::new(),
            middle: Vec::new(),
            tip: Vec::new(),
        },
        Component::Light {
            level: 1,
            color: None,
        },
        Component::SkyCap { level: 1 },
        Component::Dampens {
            level: Some(1),
            red: None,
            green: None,
            blue: None,
        },
        Component::Branching { solid_from: 1 },
        Component::Collapse {
            structure: "a:s".to_owned(),
            cap: 1,
            owns: None,
        },
        Component::Placed,
        Component::Fluid {
            spread: FluidSpread {
                delay_ms: 1,
                drain_delay_ms: 1,
                drop_off: 1,
                slope_search: 0,
                renewable: None,
            },
            motion: FluidMotionSpec {
                half_life_ms: 1,
                sprint_half_life_ms: 1,
                swim: 1.0,
                sprint: 1.0,
                rise: 1.0,
                sink: 1.0,
                current: 0.0,
            },
            contact: FluidContact {
                breathable: false,
                damage: 0,
                ignites: false,
                extinguishes: false,
                resets_fall: false,
            },
            reactions: Vec::new(),
        },
        Component::HoldsFluid,
        Component::Falls {
            area: None,
            delay_ms: 0,
            max_distance: None,
            bad_landing: BadLanding::Breaks,
            in_fluid: InFluid::Sinks,
            becomes: None,
            span: 0,
            chance: None,
        },
        Component::Floodable { by: None },
        Component::Becomes {
            on_break: None,
            on_wash: None,
            on_unsupported: None,
            keeps: None,
        },
        Component::MultiCell {
            cells: vec![[0, 1, 0]],
            anchors: None,
            replaces: None,
            supported_parts: None,
        },
        Component::Pushes {
            when: BTreeMap::new(),
            direction: None,
            reach: None,
            strength: None,
            pulls: false,
            head: None,
            shaft: None,
            delay_ms: 0,
            step_ms: None,
        },
        Component::Push {
            reaction: PushReaction::Moves,
            weight: None,
            sticks: Sticks::None,
        },
        Component::Surface {
            slip: None,
            speed: None,
            jump: None,
            bounce: None,
            sneak_bounce: None,
            bounce_max: None,
            sprint: None,
        },
        Component::Climbable {
            up: None,
            down: None,
            sideways: None,
            sneak_down: None,
            push: None,
            jump: None,
        },
        Component::Drag {
            speed: None,
            fall: None,
            rise: None,
            jump: None,
            sprint: None,
            sneaking: None,
        },
        Component::Carries {
            speed: None,
            direction: None,
            walking: None,
            sneaking: None,
        },
        Component::Lift {
            speed: None,
            direction: None,
            time_ms: None,
            reach: None,
            fades: None,
            floats: None,
            sneaking: None,
        },
        Component::Responds { rules: Vec::new() },
        Component::Timed {
            property: None,
            stages: Vec::new(),
            jitter: 0,
            needs: Vec::new(),
            speeds: Vec::new(),
            on_complete: TimedEnd::Stops,
            while_unloaded: None,
        },
        Component::Spreads {
            onto: Vec::new(),
            within: 1,
            up: 1,
            down: 1,
            at_least: None,
            after: TimedSpan::S(1),
            jitter: None,
            needs: Vec::new(),
            target_needs: Vec::new(),
            keeps: None,
        },
        Component::Script {
            id: "a:b".to_owned(),
            params: ScriptParam::Bool(true),
        },
    ];
    let order = |component: &Component| match component {
        Component::Orientable { .. } => 0,
        Component::Half => 1,
        Component::HalfCell => 2,
        Component::Replaceable => 3,
        Component::RequiresSupport { .. } => 4,
        Component::Connects { .. } => 5,
        Component::Shape { .. } => 6,
        Component::Support { .. } => 7,
        Component::Corners => 8,
        Component::Swing { .. } => 9,
        Component::Interact { .. } => 10,
        Component::Joins { .. } => 11,
        Component::Connected { .. } => 12,
        Component::Tapered { .. } => 13,
        Component::Light { .. } => 14,
        Component::SkyCap { .. } => 15,
        Component::Dampens { .. } => 16,
        Component::Branching { .. } => 17,
        Component::Collapse { .. } => 18,
        Component::Placed => 19,
        Component::Fluid { .. } => 20,
        Component::HoldsFluid => 21,
        Component::Falls { .. } => 22,
        Component::Floodable { .. } => 23,
        Component::Becomes { .. } => 24,
        Component::MultiCell { .. } => 25,
        Component::Pushes { .. } => 26,
        Component::Push { .. } => 27,
        Component::Surface { .. } => 28,
        Component::Climbable { .. } => 29,
        Component::Drag { .. } => 30,
        Component::Carries { .. } => 31,
        Component::Lift { .. } => 32,
        Component::Responds { .. } => 33,
        Component::Timed { .. } => 34,
        Component::Spreads { .. } => 35,
        Component::Script { .. } => 36,
    };
    let orders: Vec<usize> = samples.iter().map(order).collect();
    assert_eq!(orders, (0..samples.len()).collect::<Vec<_>>());
    samples
}

/// The combination rules are one row per component, in its order, naming only components
/// (or `orientable` refined by its family), each pair once and never a component itself.
#[test]
fn every_component_has_one_combination_rule() {
    let samples = one_of_each();
    let subjects: Vec<&str> = rules::RULES.iter().map(|rule| rule.subject).collect();
    let names: Vec<&str> = samples.iter().map(Component::name).collect();
    assert_eq!(subjects, names);
    let known = |name: &str| {
        samples.iter().any(|sample| sample.name() == name)
            || [
                Family::Horizontal,
                Family::Facing,
                Family::Axis,
                Family::EightWay,
                Family::SixteenWay,
            ]
            .into_iter()
            .any(|family| rules::refined_name(&Component::Orientable { family }) == Some(name))
    };
    let mut pairs = std::collections::BTreeSet::new();
    for rule in rules::RULES {
        for need in rule.needs {
            assert!(
                known(need.name),
                "{}: unknown need `{}`",
                rule.subject,
                need.name
            );
            assert!(!need.why.is_empty(), "{}", rule.subject);
        }
        assert_eq!(
            rule.excludes.is_empty(),
            rule.excludes_because.is_empty(),
            "{}: a reason for its exclusions, and only then",
            rule.subject
        );
        for excluded in rule.excludes {
            assert!(
                known(excluded),
                "{}: unknown exclusion `{excluded}`",
                rule.subject
            );
            assert_ne!(rule.subject, *excluded);
            let pair = if rule.subject < *excluded {
                (rule.subject, *excluded)
            } else {
                (*excluded, rule.subject)
            };
            assert!(pairs.insert(pair), "{pair:?} is written twice");
        }
    }
}

/// Judging every list of a block together is exact (`rules.rs`): a component that needs
/// something is per type, and each excluded pair holds a per-type component. And no rule
/// contradicts another: nothing a component needs, directly or through its needs, is excluded
/// beside it or beside another of them.
#[test]
fn the_combination_rules_are_exact_and_never_contradict_each_other() {
    let samples = one_of_each();
    let sample = |name: &str| -> &Component {
        samples
            .iter()
            .find(|sample| rules::answers_to(sample, name))
            .unwrap_or_else(|| panic!("no sample answers to `{name}`"))
    };
    let base = |name: &str| sample(name).name();
    let excluded = |a: &str, b: &str| {
        let (a, b) = (base(a), base(b));
        rules::RULES.iter().any(|rule| {
            (rule.subject == a && rule.excludes.contains(&b))
                || (rule.subject == b && rule.excludes.contains(&a))
        })
    };
    for rule in rules::RULES {
        let subject = sample(rule.subject);
        if !rule.needs.is_empty() {
            assert!(
                subject.per_type(),
                "`{}` needs something: per type",
                rule.subject
            );
        }
        for other in rule.excludes {
            assert!(
                subject.per_type() || sample(other).per_type(),
                "`{}` and `{other}`: neither is per type",
                rule.subject
            );
        }
        // Its needs, closed over their own needs.
        let mut held = vec![rule.subject];
        let mut index = 0;
        while let Some(name) = held.get(index).copied() {
            if let Some(row) = rules::RULES.iter().find(|row| row.subject == base(name)) {
                for need in row.needs {
                    if !held.contains(&need.name) {
                        held.push(need.name);
                    }
                }
            }
            index += 1;
        }
        for (i, a) in held.iter().enumerate() {
            for b in held.iter().skip(i + 1) {
                assert!(
                    !excluded(a, b),
                    "`{}` needs `{a}` and `{b}`, which exclude each other",
                    rule.subject
                );
            }
        }
    }
}

/// A branching block (forests stage B2, ADR 0034 amendment of 2026-12-21): `branching`
/// generates the reserved `radius`, 1 to 8 (default 8), each state's radius read from its
/// value whatever the block's other properties; each state's own shapes are its core,
/// colliding from `solid_from`, offering and hiding faces at radius 8 only, `OPAQUE` there
/// only; never placeable when the file says so.
#[test]
fn a_branching_block_is_its_core_per_radius() {
    use game_voxel::{BlockFlags, Box16, Face, FaceSupport};
    let registry = load(&[block(
        "vine",
        r#"(color: (1, 1, 1), placeable: false, properties: { "mossy": bool }, components: [branching(solid_from: 3)])"#,
    )])
    .unwrap();
    let id = |mossy: bool, r: u8| {
        registry
            .id_of(&format!("mossholm:vine[mossy={mossy},radius={r}]"))
            .unwrap()
    };
    let vine = registry.block_type(id(false, 1)).unwrap();
    assert_eq!(registry.default_state(vine), Some(id(false, 8)));
    for mossy in [false, true] {
        for r in 1..=8 {
            let at = id(mossy, r);
            assert_eq!(registry.branch(at), Some((r, 3)), "radius {r}");
            assert!(registry.derives_from_neighbours(at));
            let core = vec![Box16 {
                min: [8 - r; 3],
                max: [8 + r; 3],
            }];
            assert_eq!(registry.selection(at).boxes(), core.as_slice(), "{r}");
            let solid = r >= 3;
            assert_eq!(!registry.collision(at).is_empty(), solid, "{r}");
            if solid {
                assert_eq!(registry.collision(at).boxes(), core.as_slice(), "{r}");
            }
            assert_eq!(registry.is(at, BlockFlags::SOLID), solid, "{r}");
            assert_eq!(registry.is(at, BlockFlags::OPAQUE), r == 8, "{r}");
            assert!(!registry.is(at, BlockFlags::PLACEABLE), "{r}");
            for face in Face::ALL {
                assert_eq!(registry.occludes(at, face), r == 8, "{r} {face:?}");
                let offered = if r == 8 {
                    FaceSupport::Full
                } else {
                    FaceSupport::None
                };
                assert_eq!(registry.support_offered(at, face), offered, "{r} {face:?}");
            }
        }
    }
    // `solid_from: 9`: nothing collides, even the full cube.
    let ghost = load(&[block(
        "ghost",
        "(color: (1, 1, 1), opaque: false, components: [branching(solid_from: 9)])",
    )])
    .unwrap();
    let full = ghost.id_of("mossholm:ghost[radius=8]").unwrap();
    assert!(ghost.collision(full).is_empty());
    assert!(!ghost.is(full, BlockFlags::OPAQUE) && !ghost.occludes(full, Face::PosY));
}

/// Each rule of `branching` is refused: `solid_from` outside 1 to 9 at its line, a component
/// that would shape or orient it (in the root list or a permutation), and a file declaring
/// the reserved `radius` itself.
#[test]
fn a_branching_block_is_refused_where_its_branches_cannot_be() {
    for solid_from in [0, 10] {
        let found = errors(&[block(
            "vine",
            &format!("(color: (1, 1, 1),\n components: [branching(solid_from: {solid_from})])"),
        )]);
        assert_has(&found, "vine.ron:2:");
        assert_has(
            &found,
            &format!("`solid_from: {solid_from}` is not a radius"),
        );
    }
    for other in [
        "half",
        "half_cell",
        "orientable(family: axis)",
        "corners",
        r#"connects(group: "mossholm:vines")"#,
        "connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6)])",
        "tapered(base: [(1, 0, 1, 15, 16, 15)], middle: [(3, 0, 3, 13, 16, 13)], tip: [(7, 0, 7, 9, 16, 9)])",
        "requires_support(side: below)",
        "shape(collision: full)",
        "support(faces: { up: full })",
    ] {
        let kind = other.split('(').next().unwrap();
        let found = errors(&[block(
            "vine",
            &format!("(color: (1, 1, 1), components: [branching(solid_from: 3), {other}])"),
        )]);
        assert_has(&found, &format!("`branching` and `{kind}` on one block"));
    }
    let found = errors(&[block(
        "vine",
        r#"(color: (1, 1, 1), properties: { "wet": bool }, components: [branching(solid_from: 3)], permutations: [(when: { "wet": true }, components: [shape(collision: full)])])"#,
    )]);
    assert_has(&found, "`branching` and `shape` on one block");
    let found = errors(&[block(
        "vine",
        r#"(color: (1, 1, 1), properties: { "radius": int(1, 4) })"#,
    )]);
    assert_has(
        &found,
        "`radius` is reserved: the `branching` trait generates it",
    );
    let found = errors(&[block(
        "vine",
        r#"(color: (1, 1, 1), properties: { "wet": bool }, permutations: [(when: { "wet": true }, components: [branching(solid_from: 3)])])"#,
    )]);
    assert_has(&found, "`branching` is the same for every state");
}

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
        loaded.collapse.get("mossholm_survival:stem"),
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
            .collapse
            .get("mossholm_survival:pillar")
            .map(|rule| (rule.cap, rule.owns.is_none())),
        Some((12, true))
    );
    assert_eq!(loaded.collapse.len(), 2);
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
    let rule = |name: &str| loaded.falls.get(&format!("mossholm_survival:{name}"));
    assert_eq!(
        rule("heap"),
        Some(&FallRule {
            area: game_voxel::FaceSupport::Full,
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
    assert!(game_voxel::FaceSupport::Full.covers(grit.area));
    assert!(!grit.area.covers(game_voxel::FaceSupport::Full));
    assert_eq!(rule("crust"), None);

    let without = packs(plain, plain);
    assert_eq!(
        crate::content_hash(&loaded.registry),
        crate::content_hash(&without.registry)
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
    use game_voxel::{BlockId, Loss};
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

/// A pack's fluid (ADR 0047), as written in a block file: `{motion}` and `{renewable}` filled in.
fn fluid_file(spread: &str, motion: &str) -> String {
    format!(
        "(color: (1, 1, 1), solid: false, opaque: false, placeable: false,\n components: [fluid(\n spread: ({spread}),\n motion: ({motion}),\n contact: (breathable: false, damage: 0, ignites: false, extinguishes: true, resets_fall: true))])"
    )
}

const SPREAD: &str = "delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4, renewable: Some((sources: 2, needs_support: true))";
const MOTION: &str = "half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4";

/// ADR 0047: the `fluid` trait generates `fluid_level` (0 to 7) and `fluid_falling`, every state is
/// `LIQUID` and neither solid nor opaque, the registry reads each state's level and the
/// type's motion, and the server's spread and contact go to the pack set's table, never the
/// registry.
/// Review of K2 (ADR 0051): the registry never takes a surface on a fluid type, as a
/// hostile server's snapshot could send, just as the loader refuses one (`RULES`).
#[test]
fn a_registry_refuses_a_surface_on_a_fluid() {
    let registry = load(&[block("flow", &fluid_file(SPREAD, MOTION))]).unwrap();
    let blocks: Vec<game_voxel::BlockDef> = registry
        .iter()
        .map(|(_, name, flags, color)| game_voxel::BlockDef {
            name: name.to_owned(),
            flags,
            color,
        })
        .collect();
    let types = registry.type_defs();
    assert!(game_voxel::BlockRegistry::with_types(blocks.clone(), types.clone()).is_ok());
    let surfaced = types
        .into_iter()
        .map(|mut def| {
            if def.name == "mossholm:flow" {
                let sliding = game_voxel::Surface {
                    slip: 900,
                    ..game_voxel::Surface::DEFAULT
                };
                def.surface = vec![sliding; def.state_keys().len()];
            }
            def
        })
        .collect();
    assert!(matches!(
        game_voxel::BlockRegistry::with_types(blocks, surfaced),
        Err(game_voxel::RegistryError::Type(
            game_voxel::TypeError::BadFluid(_)
        ))
    ));
}

#[test]
fn a_fluid_generates_its_levels_and_is_liquid() {
    let registry = load(&[block("flow", &fluid_file(SPREAD, MOTION))]).unwrap();
    let flow = registry.type_of("mossholm:flow").unwrap();
    let source = registry
        .id_of("mossholm:flow[fluid_falling=false,fluid_level=0]")
        .unwrap();
    let thin = registry
        .id_of("mossholm:flow[fluid_falling=true,fluid_level=7]")
        .unwrap();
    assert_eq!(
        registry.fluid(source),
        Some(game_voxel::FluidState {
            level: 0,
            falling: false
        })
    );
    assert_eq!(
        registry.fluid(thin),
        Some(game_voxel::FluidState {
            level: 7,
            falling: true
        })
    );
    let states: Vec<_> = registry
        .ids()
        .filter(|id| registry.block_type(*id) == Some(flow))
        .collect();
    assert_eq!(states.len(), 16);
    for id in states {
        let flags = registry.flags(id);
        assert!(flags.contains(game_voxel::BlockFlags::LIQUID));
        assert!(!flags.contains(game_voxel::BlockFlags::SOLID));
        assert!(!flags.contains(game_voxel::BlockFlags::OPAQUE));
        assert_eq!(
            registry.fluid_motion(id),
            Some(&game_voxel::FluidMotion {
                half_life_ms: 155,
                sprint_half_life_ms: 329,
                swim: 2000,
                sprint: 4000,
                rise: 3500,
                sink: 500,
                current: 1400,
            })
        );
    }
    // Air and every other id are no fluid.
    assert_eq!(registry.fluid(game_voxel::BlockId::AIR), None);
    assert!(!registry.is(game_voxel::BlockId::AIR, game_voxel::BlockFlags::LIQUID));
    // The server's part goes to the pack set's table.
    let file = ("flow.ron", fluid_file(SPREAD, MOTION));
    let loaded = crate::test_support::shipped_with(&[(file.0, file.1.as_str())]).unwrap();
    let rule = loaded.fluids.get("mossholm_survival:flow").unwrap();
    assert_eq!(
        rule.spread,
        FluidSpreadRule {
            delay_ms: 250,
            drain_delay_ms: 100,
            drop_off: 1,
            slope_search: 4,
            renewable: Some(FluidRenewal {
                sources: 2,
                needs_support: true
            }),
        }
    );
    assert!(rule.contact.extinguishes && rule.contact.resets_fall);
}

/// ADR 0047: every out-of-range value of a fluid is an error at the component's line, all at
/// once, and so are another trait or a shape beside it, `solid` or `opaque`, and the reserved
/// `fluid_level` and `fluid_falling` declared as properties.
#[test]
fn a_fluid_is_refused_where_it_cannot_flow() {
    let found = errors(&[block(
        "flow",
        &fluid_file(
            "delay_ms: 0, drain_delay_ms: 60001, drop_off: 8, slope_search: 9, renewable: Some((sources: 1, needs_support: true))",
            "half_life_ms: 0, sprint_half_life_ms: 10001, swim: -1.0, sprint: 20.5, rise: 1.0, sink: 1.0, current: 1.0",
        ),
    )]);
    for expected in [
        "flow.ron:2:",
        "`spread.delay_ms: 0`",
        "`spread.drain_delay_ms: 60001`",
        "`spread.drop_off: 8`",
        "`spread.slope_search: 9`",
        "`spread.renewable.sources: 1`",
        "motion: `swim: -1`",
        "motion: `sprint: 20.5`",
        "motion: `half_life_ms: 0`",
        "motion: `sprint_half_life_ms: 10001`",
    ] {
        assert_has(&found, expected);
    }
    for other in [
        "half",
        "placed",
        "replaceable",
        "orientable(family: axis)",
        "branching(solid_from: 3)",
        "shape(collision: full)",
        "requires_support(side: below)",
        r#"collapse(structure: "mossholm:flows", cap: 12)"#,
    ] {
        let kind = other.split('(').next().unwrap();
        let src = fluid_file(SPREAD, MOTION).replace("))])", &format!(")), {other}])"));
        let found = errors(&[block("flow", &src)]);
        assert_has(&found, &format!("`fluid` and `{kind}` on one block"));
    }
    for flag in ["solid: true", "opaque: true"] {
        let field = flag.split(':').next().unwrap();
        let src = fluid_file(SPREAD, MOTION).replace(&format!("{field}: false"), flag);
        let found = errors(&[block("flow", &src)]);
        assert_has(&found, "a `fluid` is never `solid` nor `opaque`");
    }
    for reserved in ["fluid_level", "fluid_falling"] {
        let found = errors(&[block(
            "flow",
            &format!(r#"(color: (1, 1, 1), properties: {{ "{reserved}": bool }})"#),
        )]);
        assert_has(
            &found,
            &format!("`{reserved}` is reserved: the `fluid` trait generates it"),
        );
    }
}

/// ADR 0047's pair rule from a pack: `holds_fluid` reaches the registry, which lets a fluid
/// share the cells of a passable holder but not those of a full cube that declares it, nor of
/// a block without it; a fluid never declares it.
#[test]
fn holds_fluid_reaches_the_pair_rule() {
    let registry = load(&[
        block("flow", &fluid_file(SPREAD, MOTION)),
        block(
            "weed",
            "(color: (1, 1, 1), solid: false, opaque: false, components: [holds_fluid])",
        ),
        block("post", "(color: (1, 1, 1), components: [holds_fluid])"),
        block("rock", "(color: (1, 1, 1))"),
    ])
    .unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    let cell = |name: &str| game_voxel::Cell::single(id(name));
    let source = id("mossholm:flow[fluid_falling=false,fluid_level=0]");
    assert!(registry.type_holds_fluid(registry.type_of("mossholm:weed").unwrap()));
    assert!(registry.fits_fluid(cell("mossholm:weed"), source));
    assert!(
        !registry.fits_fluid(cell("mossholm:post"), source),
        "a full cube"
    );
    assert!(
        !registry.fits_fluid(cell("mossholm:rock"), source),
        "no holds_fluid"
    );
    let src = fluid_file(SPREAD, MOTION).replace("))])", ")), holds_fluid])");
    let found = errors(&[block("flow", &src)]);
    assert!(
        found
            .iter()
            .any(|error| error.contains("`holds_fluid`") && error.contains("`fluid`")),
        "{found:?}"
    );
}

/// Step W7 (ADR 0047): what a fluid makes with another and which fluids wash a block away are
/// server data under the block's name, and every name must be a block of the packs of the right
/// kind.
#[test]
fn reactions_and_floodable_name_blocks_of_the_packs() {
    let with = |reactions: &str| {
        fluid_file(SPREAD, MOTION).replace(
            "resets_fall: true))])",
            &format!("resets_fall: true), reactions: [{reactions}])])"),
        )
    };
    let good = "(with: \"mossholm:oil\", side: below, state: source, gives: \"mossholm:rock\")";
    let files = |flow: &str, reed: &str| {
        [
            block("flow", flow),
            block("oil", &fluid_file(SPREAD, MOTION)),
            block("rock", "(color: (1, 1, 1))"),
            block(
                "reed",
                &format!("(color: (1, 1, 1), solid: false, opaque: false, components: [{reed}])"),
            ),
        ]
    };
    // Names are judged once every pack is loaded: one may name another's blocks.
    let load = |files: &[(String, String)]| {
        let mut all = vec![block("air", AIR)];
        all.extend(files.iter().cloned());
        all.sort();
        crate::load_packs(&[crate::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &all,
            tag_files: &[],
        }])
    };
    let washed = "floodable(by: Some([\"mossholm:flow\"]))";
    assert!(load(&files(&with(good), washed)).is_ok());
    assert!(load(&files(&with(good), "floodable()")).is_ok());
    // A fluid may eat a block away.
    let eats = "(with: \"mossholm:rock\", side: any, turns: other, gives: \"mossholm:air\")";
    assert!(load(&files(&with(eats), washed)).is_ok());
    let rich = "(with: \"mossholm:oil\", side: any, state: source, turns: own, delay_ms: 60000, \
                gives: [(name: \"mossholm:rock\", weight: 9), (name: \"mossholm:oil\", weight: 1)]), \
                (with: \"mossholm:rock\", side: beside, turns: other, gives: \"mossholm:oil\")";
    let loaded = load(&files(&with(rich), washed)).unwrap();
    let [first, second] = loaded.fluids["mossholm:flow"].reactions.as_slice() else {
        panic!("two reactions");
    };
    assert_eq!((first.gives.0.len(), first.gives.0[0].weight), (2, 9));
    assert_eq!((second.gives.0.len(), second.delay_ms), (1, 0));
    for (flow, reed, expected) in [
        (
            with(&good.replace("oil", "flow")),
            washed,
            "no other fluid nor block of the packs",
        ),
        (
            with(&good.replace("oil", "none")),
            washed,
            "no other fluid nor block of the packs",
        ),
        (
            with(&good.replace("rock", "none")),
            washed,
            "is no block of the packs",
        ),
        // What it makes is washed away at once, and made again, for ever.
        (
            with(&good.replace("rock", "reed")),
            washed,
            "which has `floodable`",
        ),
        (
            with(&good.replace("rock", "reed")),
            "requires_support(side: below)",
            "which has `requires_support`",
        ),
        (
            with(&good.replace("rock", "reed")),
            "holds_fluid",
            "which has `holds_fluid`",
        ),
        // Step W11: a fluid takes the place of a source or a block, never of a flow.
        (
            with(
                &good
                    .replace("rock", "oil")
                    .replace("state: source", "state: any"),
            ),
            washed,
            "(`state: source`)",
        ),
        (
            with(
                &good
                    .replace("rock", "flow")
                    .replace("state: source", "turns: other"),
            ),
            washed,
            "(`with_state: source`)",
        ),
        (
            with(&good.replace("oil", "rock").replace("state:", "with_state:")),
            washed,
            "is for a fluid, and `mossholm:rock` is a block",
        ),
        (
            with(&format!(
                "{good}, (with: \"mossholm:rock\", side: any, turns: other, gives: \"mossholm:flow\")"
            )),
            washed,
            "they would go on for ever",
        ),
        // Nothing takes a fluid's place: it would stay, and turn again.
        (
            with(&good.replace("mossholm:rock", "mossholm:air")),
            washed,
            "`gives` `mossholm:air` in place of a fluid",
        ),
        (
            with(&good.replace("\"mossholm:rock\"", "[]")),
            washed,
            "gives` 0 things",
        ),
        (
            with(&good.replace(
                "\"mossholm:rock\"",
                "[(name: \"mossholm:rock\", weight: 0)]",
            )),
            washed,
            "with `weight: 0`",
        ),
        (
            with(&good.replace("side:", "delay_ms: 60001, side:")),
            washed,
            "`delay_ms: 60001` is past",
        ),
        (with(good), "floodable(by: Some([]))", "names 0 fluids"),
        (
            with(good),
            "floodable(by: Some([\"mossholm:rock\"]))",
            "is no fluid of the packs",
        ),
        (with(good), "floodable(), holds_fluid", "`floodable`"),
    ] {
        let Err(LoadError::Invalid(found)) = load(&files(&flow, reed)) else {
            panic!("loaded: {expected}");
        };
        let found: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_has(&found, expected);
    }
}

/// A pack that leaves its fluid placeable is refused: a source written among the blocks would
/// make its chunk unreadable.
#[test]
fn a_fluid_is_never_placeable() {
    let file = fluid_file(SPREAD, MOTION).replace(" placeable: false,", "");
    assert_has(
        &errors(&[block("flow", &file)]),
        "a `fluid` is never placed as a block",
    );
}

/// A block of two properties, a lamp and a dial, pressed as `interact` says.
fn pressed_block(interact: &str) -> Result<game_voxel::BlockRegistry, String> {
    let source = format!(
        r#"(color: (1, 2, 3), properties: {{ "lit": bool, "mode": enum(["low", "mid", "high"]) }},
            components: [orientable(family: horizontal), {interact}])"#
    );
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("dial.ron", source.as_str()),
    ];
    crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).map_err(|error| error.to_string())
}

/// ADR 0041's amendment: each action writes one property and keeps the others, from the values
/// it answers and on the faces it names, turned with the block; all of it reaches a client.
#[test]
fn a_press_changes_one_property() {
    use game_voxel::{Face, SneakPress};
    // From each mode, unlit and facing east, what a press on the top makes of the block.
    let after = |interact: &str| {
        let registry = pressed_block(interact).unwrap();
        let built = crate::build_snapshot(&registry).unwrap();
        let client =
            crate::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
        assert_eq!(client.registry(), &registry.without_aliases());
        ["low", "mid", "high"].map(|mode| {
            let key = format!("mossholm:dial[facing=east,lit=false,mode={mode}]");
            let id = registry.id_of(&key).unwrap();
            registry.pressed(id, Face::PosY).map(|new| {
                registry
                    .state_key(new)
                    .unwrap()
                    .replace("mossholm:dial", "")
            })
        })
    };
    let state = |lit: bool, mode: &str| Some(format!("[facing=east,lit={lit},mode={mode}]"));
    assert_eq!(
        after(r#"interact(property: "lit", action: toggle)"#),
        [state(true, "low"), state(true, "mid"), state(true, "high")]
    );
    let mode = |action: &str| after(&format!(r#"interact(property: "mode", action: {action})"#));
    let to = |mode: &str| state(false, mode);
    assert_eq!(mode("cycle()"), [to("mid"), to("high"), to("low")]);
    assert_eq!(mode("cycle(wraps: false)"), [to("mid"), to("high"), None]);
    assert_eq!(
        mode(r#"cycle(values: ["high", "low"])"#),
        [to("high"), None, to("low")]
    );
    assert_eq!(mode(r#"set(value: "mid")"#), [to("mid"), None, to("mid")]);
    assert_eq!(
        mode(r#"set(value: "mid", from: ["high"])"#),
        [None, None, to("mid")]
    );

    let registry = pressed_block(
        r#"interact(property: "lit", action: toggle, faces: [front, up], sneaking: required)"#,
    )
    .unwrap();
    let east = registry
        .id_of("mossholm:dial[facing=east,lit=false,mode=low]")
        .unwrap();
    let answering = Face::ALL.map(|face| registry.pressed(east, face).is_some());
    let expected = Face::ALL.map(|face| matches!(face, Face::PosX | Face::PosY));
    assert_eq!(answering, expected, "its front is east");
    let interact = registry.interact_on(east, Face::PosY).unwrap();
    assert_eq!(interact.sneaking, SneakPress::Required);
}

/// A press that goes back by itself: a `toggle` then answers at rest only, the other actions as
/// they did; the client's table says so, and the time is the server's alone, in neither the
/// registry nor its hash.
#[test]
fn a_press_that_goes_back_answers_at_rest_only() {
    use game_voxel::Face;
    let answers = |interact: &str, property: &str, values: &[&str]| -> Vec<bool> {
        let registry = pressed_block(interact).unwrap();
        let default = registry.default_state(registry.type_of("mossholm:dial").unwrap());
        let property = registry
            .property_id(registry.type_of("mossholm:dial").unwrap(), property)
            .unwrap();
        (0..values.len())
            .map(|value| {
                let id = registry
                    .with_property(default.unwrap(), property, u16::try_from(value).unwrap())
                    .unwrap();
                registry.pressed(id, Face::PosY).is_some()
            })
            .collect()
    };
    let lit = |revert: &str| {
        let interact = format!(r#"interact(property: "lit", action: toggle, revert: {revert})"#);
        answers(&interact, "lit", &["false", "true"])
    };
    assert_eq!(lit("(after_ms: 500)"), [true, false]);
    assert_eq!(lit(r#"(after_ms: 500, to: "true")"#), [false, true]);
    let mode = |action: &str| {
        let interact = format!(
            r#"interact(property: "mode", action: {action}, revert: (after_ms: 500, to: "low"))"#
        );
        answers(&interact, "mode", &["low", "mid", "high"])
    };
    assert_eq!(mode("cycle()"), [true, true, true]);
    assert_eq!(mode(r#"set(value: "high")"#), [true, true, false]);

    let hash = |after: u32| {
        let interact =
            format!(r#"interact(property: "lit", action: toggle, revert: (after_ms: {after}))"#);
        crate::content_hash(&pressed_block(&interact).unwrap())
    };
    assert_eq!(hash(500), hash(5000));
}

/// An `interact` that could not work is refused at its line, saying why.
#[test]
fn a_press_is_refused_where_it_cannot_work() {
    for (interact, why) in [
        (
            r#"property: "open", action: toggle"#,
            "no property declared",
        ),
        (
            r#"property: "facing", action: cycle()"#,
            "no property declared",
        ),
        (r#"property: "mode", action: toggle"#, "to be a `bool`"),
        (
            r#"property: "mode", action: set(value: "off")"#,
            "no value of `mode`",
        ),
        (
            r#"property: "mode", action: cycle(values: ["low"])"#,
            "two values",
        ),
        (
            r#"property: "mode", action: cycle(values: ["low", "low"])"#,
            "twice",
        ),
        (
            r#"property: "mode", action: set(value: "low", from: ["low"])"#,
            "from itself",
        ),
        (r#"property: "lit", action: toggle, faces: []"#, "no face"),
        (
            r#"property: "lit", action: toggle, revert: (after_ms: 99)"#,
            "out of 100 to 86400000",
        ),
        (
            r#"property: "lit", action: toggle, revert: (after_ms: 86400001)"#,
            "out of 100 to 86400000",
        ),
        (
            r#"property: "lit", action: toggle, revert: (after_ms: 500, to: "on")"#,
            "no value of `lit`",
        ),
        (
            r#"property: "mode", action: set(value: "low"), revert: (after_ms: 500)"#,
            "goes back to `low`, which is what `set` writes",
        ),
        (
            r#"property: "mode", action: set(value: "mid", from: ["low"]), revert: (after_ms: 500, to: "high")"#,
            "goes back to `high`, from which a press does nothing",
        ),
        (
            r#"property: "mode", action: cycle(values: ["mid", "high"]), revert: (after_ms: 500)"#,
            "goes back to `low`, from which a press does nothing",
        ),
        (
            r#"property: "lit", action: toggle, faces: [up, up]"#,
            "twice",
        ),
    ] {
        let error = pressed_block(&format!("interact({interact})")).unwrap_err();
        assert!(error.contains(why), "{interact}: {error}");
    }
    let both = r#"interact(property: "lit", action: toggle), swing(property: "mode")"#;
    let error = pressed_block(both).unwrap_err();
    assert!(error.contains("one press makes one transition"), "{error}");
}
