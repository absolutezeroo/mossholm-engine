//! Components: the three `ron` behaviours the two-pass read relies on, the file
//! syntax, every rule, and positioned errors.

mod bodies;
mod combinations;
mod connects;
mod fluids;
mod leads;
mod light;
mod matches;
mod movers;
mod pressed;
mod removed;
mod reservoirs;
mod senses;

use ron::value::RawValue;

use super::*;
use crate::ContentError;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use crate::{LoadError, blocks::load_engine_pack};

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

/// A trait's property name is reserved even without the trait.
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

/// A block of eight or sixteen ways has a `rotation` whose values mean the same in both,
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

/// Per-state flags. `replaceable` reaches the states its list holds it for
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

/// The owner's audit, F04-A: one type using every B1 component at once (a trait of four
/// facings, a half, a support, a group, a script, two permutations), checked on this type
/// alone: its states, flags, default, the script's params per state, and the refusals around
/// it (one more property past the 256 states, two permutations setting one kind, a per-type
/// component in a permutation).
#[test]
fn the_audit_fixture_uses_every_component_and_its_limits_hold() {
    const FIXTURE: &str = r#"(
        color: (85, 110, 125),
        solid: true,
        opaque: false,
        properties: { "active": bool, "level": int(0, 15) },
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
        256,
        "4 facings x 2 halves x 2 actives x 16 levels"
    );
    assert_eq!(count(BlockFlags::REPLACEABLE), 128, "the inactive half");
    assert_eq!(count(BlockFlags::SOLID), 256);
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
    // Every state declares shapes; a slab collides, so all stay solid; its top is
    // offered where the slab is flipped up (128) or the permutation names it (levels 2 and 3
    // of the bottom half: 16).
    assert_eq!(registry.type_shape_sets(fixture).len(), 256);
    let top_offered = states
        .iter()
        .filter(|&&id| {
            registry.support_offered(id, game_voxel::Face::PosY)
                == game_voxel::shape::FaceSupport::Full
        })
        .count();
    assert_eq!(top_offered, 144);
    assert_eq!(
        registry.connects_group(states[0]),
        Some("mossholm:fixture_group")
    );
    // The script's params per state, before any projection into shared columns: 10 where
    // inactive, 20 where active (the permutation replaces the root's script).
    let pack = crate::pack::parse_manifest(ENGINE_MANIFEST).unwrap();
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
    // One independent bool more: 512 states, refused without raising the cap.
    let more = FIXTURE.replace(r#""active": bool,"#, r#""active": bool, "wet": bool,"#);
    let found = errors(&[block("fixture", &more)]);
    assert_has(&found, "has 512 states (");
    assert_has(&found, "wet 2");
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
