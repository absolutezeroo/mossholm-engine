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

/// `block_type` of a block named `name` with these properties and default.
fn typed(
    name: &str,
    properties: &BTreeMap<String, PropertyKind>,
    default: &BTreeMap<String, String>,
) -> Result<BlockTypeDef, Vec<ContentError>> {
    super::block_type(&BlockEntry {
        name: name.to_owned(),
        file: String::new(),
        tags: Vec::new(),
        components: Vec::new(),
        permutations: Vec::new(),
        solid: true,
        opaque: true,
        breakable: true,
        placeable: true,
        item: crate::blocks::BlockItem::Made,
        mining: None,
        drops: None,
        render: crate::blocks::Render::Opaque,
        color: [0; 3],
        properties: properties.clone(),
        default: default.clone(),
        aliases: Vec::new(),
        property_aliases: BTreeMap::new(),
        value_aliases: BTreeMap::new(),
    })
}

fn enumeration(values: &[&str]) -> PropertyKind {
    PropertyKind::Enum(values.iter().map(|value| (*value).to_owned()).collect())
}

#[test]
fn properties_expand_in_canonical_order_with_their_default() {
    let def = typed(
        "mossholm:furnace",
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
        "mossholm:furnace[age=1,facing=north,lit=false]"
    );
    // No property: one state, the bare name.
    let stone = typed("mossholm:stone", &BTreeMap::new(), &BTreeMap::new()).unwrap();
    assert_eq!(stone.state_keys(), ["mossholm:stone"]);
}

/// Every problem of a block is reported at once.
#[test]
fn every_property_error_is_reported() {
    let errors = typed(
        "mossholm:thing",
        &kinds(&[
            ("Bad", PropertyKind::Bool),
            ("empty", enumeration(&[])),
            ("twice", enumeration(&["a", "a"])),
            ("upper", enumeration(&["A"])),
            ("range", PropertyKind::Int(3, 1)),
            ("single", enumeration(&["only"])),
            ("one", PropertyKind::Int(2, 2)),
        ]),
        &defaults(&[("missing", "x"), ("twice", "b")]),
    )
    .unwrap_err();
    let reasons: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for expected in [
        "property `Bad`: its name",
        "property `empty`: it has fewer than two values",
        "property `single`: it has fewer than two values",
        "property `one`: its range has fewer than two values",
        "property `twice`: a value is listed twice",
        "property `upper`: a value is not",
        "property `range`: its range has fewer than two values",
        "default of `missing`: the block has no such property",
        "default of `twice`: not one of the property's values",
    ] {
        assert!(
            reasons.iter().any(|reason| reason.contains(expected)),
            "{expected} not in {reasons:?}"
        );
    }
}

/// 5 × 5 × 11 = 275 states: refused from the counts, before anything is expanded; and
/// so is a range of 256 values with one bool beside it.
#[test]
fn too_many_states_are_refused_before_expanding() {
    let five = || PropertyKind::Int(0, 4);
    let eleven = PropertyKind::Int(0, 10);
    let errors = typed(
        "mossholm:thing",
        &kinds(&[("a", five()), ("b", five()), ("c", eleven)]),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(errors[..], [ContentError::TooManyStates { .. }]));
    assert_eq!(
        errors[0].to_string(),
        "block `mossholm:thing` has 275 states (a 5 × b 5 × c 11), past the 256 a block may have"
    );
    let wide = typed(
        "mossholm:thing",
        &kinds(&[("a", PropertyKind::Int(0, 255)), ("b", PropertyKind::Bool)]),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(wide[..], [ContentError::TooManyStates { .. }]));
}

/// A key past the name bound is refused (a long block name with long values).
#[test]
fn a_state_key_past_the_name_bound_is_refused() {
    let long = "x".repeat(40);
    let errors = typed(
        &format!("mossholm:{long}"),
        &kinds(&[("property_name", enumeration(&[&long, "y"]))]),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(matches!(
        errors[..],
        [ContentError::StateNameTooLong { .. }]
    ));
    let told = errors[0].to_string();
    assert!(told.contains("the name of its state"), "{told}");
}

/// A value alias maps a removed value to a current one, a property alias a former name to a current one;
/// one whose property, target or source is wrong is refused, every one reported.
#[test]
fn aliases_go_into_the_type_and_bad_ones_are_refused() {
    let mut block = BlockEntry {
        name: "mossholm:furnace".to_owned(),
        file: String::new(),
        tags: Vec::new(),
        components: Vec::new(),
        permutations: Vec::new(),
        solid: true,
        opaque: true,
        breakable: true,
        placeable: true,
        item: crate::blocks::BlockItem::Made,
        mining: None,
        drops: None,
        render: crate::blocks::Render::Opaque,
        color: [0; 3],
        properties: kinds(&[("facing", enumeration(&["north", "east"]))]),
        default: BTreeMap::new(),
        aliases: vec!["mossholm:old_furnace".to_owned()],
        property_aliases: BTreeMap::from([("side".to_owned(), "facing".to_owned())]),
        value_aliases: BTreeMap::from([(
            "facing".to_owned(),
            BTreeMap::from([("north_east".to_owned(), "north".to_owned())]),
        )]),
    };
    let def = super::block_type(&block).unwrap();
    assert_eq!(def.aliases, ["mossholm:old_furnace"]);
    assert_eq!(
        def.value_aliases,
        [game_voxel::registry::ValueAlias {
            property: "facing".to_owned(),
            from: "north_east".to_owned(),
            to: "north".to_owned(),
        }]
    );
    assert_eq!(
        def.property_aliases,
        [game_voxel::registry::PropertyAlias {
            from: "side".to_owned(),
            to: "facing".to_owned(),
        }]
    );
    let mut renamed = block.clone();
    renamed.property_aliases = [("facing", "facing"), ("gone", "age"), ("Side", "facing")]
        .map(|(from, to)| (from.to_owned(), to.to_owned()))
        .into();
    let errors = super::block_type(&renamed).unwrap_err();
    assert_eq!(errors.len(), 3, "{errors:?}");
    block.value_aliases = BTreeMap::from([
        (
            "age".to_owned(),
            BTreeMap::from([("a".to_owned(), "b".to_owned())]),
        ),
        (
            "facing".to_owned(),
            BTreeMap::from([
                ("east".to_owned(), "north".to_owned()),
                ("west".to_owned(), "up".to_owned()),
            ]),
        ),
    ]);
    let errors = super::block_type(&block).unwrap_err();
    assert_eq!(errors.len(), 3, "{errors:?}");
}
