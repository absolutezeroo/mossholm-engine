use std::collections::BTreeMap;

use super::*;

fn kinds(list: &[(&str, PropertyKind)]) -> BTreeMap<String, PropertyKind> {
    list.iter()
        .map(|(name, kind)| ((*name).to_owned(), kind.clone()))
        .collect()
}

fn defaults(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

fn enumeration(values: &[&str]) -> PropertyKind {
    PropertyKind::Enum(values.iter().map(|value| (*value).to_owned()).collect())
}

#[test]
fn properties_expand_in_canonical_order_with_their_default() {
    let def = block_type(
        "core:furnace",
        &kinds(&[
            ("lit", PropertyKind::Bool),
            ("facing", enumeration(&["north", "east", "south", "west"])),
            ("age", PropertyKind::Int(1, 3)),
        ]),
        &defaults(&[("facing", "south"), ("age", "2")]),
    )
    .unwrap();
    let names: Vec<&str> = def.properties.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["age", "facing", "lit"], "sorted by name");
    assert_eq!(def.properties[0].values, ["1", "2", "3"]);
    assert_eq!(def.properties[2].values, ["false", "true"]);
    assert_eq!(def.default, [1, 2, 0], "left out: the first value");
    assert_eq!(def.state_keys().len(), 3 * 4 * 2);
    assert_eq!(
        def.state_keys()[0],
        "core:furnace[age=1,facing=north,lit=false]"
    );
    // No property: one state, the bare name.
    let stone = block_type("core:stone", &BTreeMap::new(), &BTreeMap::new()).unwrap();
    assert_eq!(stone.state_keys(), ["core:stone"]);
}

/// Every problem of a block is reported at once.
#[test]
fn every_property_error_is_reported() {
    let errors = block_type(
        "core:thing",
        &kinds(&[
            ("Bad", PropertyKind::Bool),
            ("empty", enumeration(&[])),
            ("twice", enumeration(&["a", "a"])),
            ("upper", enumeration(&["A"])),
            ("range", PropertyKind::Int(3, 1)),
        ]),
        &defaults(&[("missing", "x"), ("twice", "b")]),
    )
    .unwrap_err();
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for expected in [
        "property `Bad`: its name",
        "property `empty`: it has no value",
        "property `twice`: a value is listed twice",
        "property `upper`: a value is not",
        "property `range`: its range is empty",
        "default of `missing`: the block has no such property",
        "default of `twice`: not one of the property's values",
    ] {
        assert!(
            reasons.iter().any(|reason| reason.contains(expected)),
            "{expected} not in {reasons:?}"
        );
    }
}

/// 5 × 5 × 5 = 125 states: refused from the counts, before anything is expanded; and a
/// range of 256 values alone is past the cap too.
#[test]
fn too_many_states_are_refused_before_expanding() {
    let five = || PropertyKind::Int(0, 4);
    let errors = block_type(
        "core:thing",
        &kinds(&[("a", five()), ("b", five()), ("c", five())]),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(errors[..], [ContentError::TooManyStates { .. }]));
    let wide = block_type(
        "core:thing",
        &kinds(&[("a", PropertyKind::Int(0, 255))]),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(wide[..], [ContentError::TooManyStates { .. }]));
}

/// A key past the name bound is refused (a long block name with long values).
#[test]
fn a_state_key_past_the_name_bound_is_refused() {
    let long = "x".repeat(40);
    let errors = block_type(
        &format!("core:{long}"),
        &kinds(&[("property_name", enumeration(&[&long]))]),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(errors[..], [ContentError::NameTooLong { .. }]));
}
