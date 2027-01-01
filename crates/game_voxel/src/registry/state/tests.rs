mod bodies;
mod changes;
mod light;
mod tags;

use proptest::prelude::*;

use super::super::BlockId;
use super::super::{
    AIR_NAME, BlockDef, BlockFlags, BlockRegistry, MAX_BLOCK_NAME_LEN, RegistryError,
};
use super::*;

fn property(name: &str, values: &[&str]) -> PropertyDef {
    PropertyDef {
        name: name.to_owned(),
        values: values.iter().map(|value| (*value).to_owned()).collect(),
    }
}

fn block(name: &str) -> BlockDef {
    BlockDef {
        name: name.to_owned(),
        flags: BlockFlags::SOLID,
        color: [0; 3],
    }
}

fn air() -> BlockDef {
    BlockDef {
        name: AIR_NAME.to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    }
}

fn air_type() -> BlockTypeDef {
    BlockTypeDef {
        name: AIR_NAME.to_owned(),
        properties: Vec::new(),
        default: Vec::new(),
        aliases: Vec::new(),
        property_aliases: Vec::new(),
        value_aliases: Vec::new(),
        connects: None,
        support_on: Vec::new(),
        shapes: Vec::new(),
        corners: Vec::new(),
        connections: Vec::new(),
        connects_full_faces: false,
        connects_vertically: false,
        swing: None,
        joins: Vec::new(),
        light: Vec::new(),
        sky_cap: None,
        multi_cell: None,
        mining: None,
        signal: None,
        dampens: Vec::new(),
        branching: None,
        fluid: None,
        holds_fluid: false,
        surface: Vec::new(),
        climb: Vec::new(),
        motion: Vec::new(),
        interact: None,
        remains: None,
    }
}

fn furnace_type() -> BlockTypeDef {
    BlockTypeDef {
        name: "mossholm:furnace".to_owned(),
        properties: vec![
            property("facing", &["north", "east", "south", "west"]),
            property("lit", &["false", "true"]),
        ],
        default: vec![0, 0],
        aliases: Vec::new(),
        property_aliases: Vec::new(),
        value_aliases: Vec::new(),
        connects: None,
        support_on: Vec::new(),
        shapes: Vec::new(),
        corners: Vec::new(),
        connections: Vec::new(),
        connects_full_faces: false,
        connects_vertically: false,
        swing: None,
        joins: Vec::new(),
        light: Vec::new(),
        sky_cap: None,
        multi_cell: None,
        mining: None,
        signal: None,
        dampens: Vec::new(),
        branching: None,
        fluid: None,
        holds_fluid: false,
        surface: Vec::new(),
        climb: Vec::new(),
        motion: Vec::new(),
        interact: None,
        remains: None,
    }
}

/// Every key of `def`, in state index order.
fn keys(def: &BlockTypeDef) -> Vec<String> {
    def.state_keys()
}

/// Air, stone, then the furnace's states in reverse order with stone's neighbour between:
/// a type's ids are neither contiguous nor in index order (an append-only world).
fn furnace_registry() -> BlockRegistry {
    let mut defs = vec![air(), block("mossholm:stone")];
    let mut furnace = keys(&furnace_type());
    furnace.reverse();
    let (first, rest) = furnace.split_at(3);
    defs.extend(first.iter().map(|key| block(key)));
    defs.push(block("mossholm:dirt"));
    defs.extend(rest.iter().map(|key| block(key)));
    let stone = BlockTypeDef {
        name: "mossholm:stone".to_owned(),
        ..air_type()
    };
    let dirt = BlockTypeDef {
        name: "mossholm:dirt".to_owned(),
        ..air_type()
    };
    BlockRegistry::with_types(defs, vec![air_type(), stone, furnace_type(), dirt]).unwrap()
}

#[test]
fn a_typed_registry_knows_each_states_type_value_and_neighbours() {
    let registry = furnace_registry();
    let furnace = registry.type_of("mossholm:furnace").unwrap();
    assert_eq!(registry.type_name(furnace), Some("mossholm:furnace"));
    assert_eq!(registry.type_count(), 4);
    let facing = registry.property_id(furnace, "facing").unwrap();
    let lit = registry.property_id(furnace, "lit").unwrap();
    assert_eq!(registry.property_id(furnace, "age"), None);

    let default = registry.default_state(furnace).unwrap();
    assert_eq!(
        registry.name(default),
        Some("mossholm:furnace[facing=north,lit=false]")
    );
    let lit_west = registry
        .id_of("mossholm:furnace[facing=west,lit=true]")
        .unwrap();
    assert_eq!(registry.block_type(lit_west), Some(furnace));
    assert_eq!(registry.value_name(lit_west, facing), Some("west"));
    assert_eq!(registry.value(lit_west, lit), Some(1));
    let east = registry.with_property(lit_west, facing, 1).unwrap();
    assert_eq!(
        registry.name(east),
        Some("mossholm:furnace[facing=east,lit=true]")
    );
    let unlit = registry.with_property(east, lit, 0).unwrap();
    assert_eq!(
        registry.name(unlit),
        Some("mossholm:furnace[facing=east,lit=false]")
    );
    assert_eq!(registry.with_property(east, lit, 2), None, "no third value");
    assert_eq!(registry.canonical(east), east);

    // Stone has no property; a stone id is no furnace.
    let stone = registry.id_of("mossholm:stone").unwrap();
    assert_eq!(registry.with_property(stone, facing, 0), None);
    assert_eq!(
        registry.default_state(registry.block_type(stone).unwrap()),
        Some(stone)
    );
}

/// Each state of a type is found by its number, whatever the order of the ids. In a world made with an older content,
/// where two ids name one state, it is the smallest: the one that is written.
#[test]
fn a_state_is_found_by_its_number() {
    let registry = furnace_registry();
    let furnace = registry.type_of("mossholm:furnace").unwrap();
    for (index, key) in keys(&furnace_type()).iter().enumerate() {
        assert_eq!(registry.state_at(furnace, index), registry.id_of(key));
    }
    assert_eq!(registry.state_at(furnace, 8), None);

    let lamp = BlockTypeDef {
        name: "mossholm:lamp".to_owned(),
        properties: vec![property("lit", &["false", "true"])],
        default: vec![0],
        ..air_type()
    };
    let row = |block, index| {
        Some(RowState {
            block: BlockType(block),
            index,
        })
    };
    let registry = BlockRegistry::with_states(
        vec![
            air(),
            block("mossholm:old_lamp"),
            block("mossholm:lamp[lit=false]"),
            block("mossholm:lamp[lit=true]"),
        ],
        vec![air_type(), lamp],
        vec![row(0, 0), row(1, 1), row(1, 0), row(1, 1)],
    )
    .unwrap();
    assert_eq!(registry.state_at(BlockType(1), 0), Some(BlockId(2)));
    assert_eq!(registry.state_at(BlockType(1), 1), Some(BlockId(1)));
    assert_eq!(registry.canonical(BlockId(3)), BlockId(1));
}

/// An untyped registry (`new`) has no types: every query answers nothing, as before B1.
#[test]
fn an_untyped_registry_has_no_states() {
    let registry = BlockRegistry::new(vec![air(), block("mossholm:stone")]).unwrap();
    let stone = registry.id_of("mossholm:stone").unwrap();
    assert_eq!(registry.block_type(stone), None);
    assert_eq!(registry.type_count(), 0);
    assert_eq!(registry.state_at(BlockType(0), 0), None);
    assert_eq!(registry.canonical(stone), stone);
}

/// A placeholder (a block no pack defines any more) belongs to no type and is accepted.
#[test]
fn a_placeholder_needs_no_type() {
    let removed = BlockDef {
        name: "oldmod:gizmo".to_owned(),
        flags: BlockFlags::UNKNOWN_BLOCK,
        color: [0; 3],
    };
    let registry = BlockRegistry::with_types(vec![air(), removed], vec![air_type()]).unwrap();
    let gizmo = registry.id_of("oldmod:gizmo").unwrap();
    assert_eq!(registry.block_type(gizmo), None);
    // Without the placeholder flag it is an error.
    assert_eq!(
        BlockRegistry::with_types(vec![air(), block("oldmod:gizmo")], vec![air_type()]),
        Err(RegistryError::NoSuchState("oldmod:gizmo".to_owned()))
    );
}

#[test]
fn bad_types_and_keys_are_refused() {
    let with = |properties: Vec<PropertyDef>, default: Vec<u16>| BlockTypeDef {
        name: "mossholm:thing".to_owned(),
        properties,
        default,
        aliases: Vec::new(),
        property_aliases: Vec::new(),
        value_aliases: Vec::new(),
        connects: None,
        support_on: Vec::new(),
        shapes: Vec::new(),
        corners: Vec::new(),
        connections: Vec::new(),
        connects_full_faces: false,
        connects_vertically: false,
        swing: None,
        joins: Vec::new(),
        light: Vec::new(),
        sky_cap: None,
        multi_cell: None,
        mining: None,
        signal: None,
        dampens: Vec::new(),
        branching: None,
        fluid: None,
        holds_fluid: false,
        surface: Vec::new(),
        climb: Vec::new(),
        motion: Vec::new(),
        interact: None,
        remains: None,
    };
    let refused = |def: BlockTypeDef| BlockRegistry::with_types(vec![air()], vec![air_type(), def]);
    // 7 × 7 × 7 = 343 states: refused before any table is sized.
    let many = with(
        vec![
            property("a", &["0", "1", "2", "3", "4", "5", "6"]),
            property("b", &["0", "1", "2", "3", "4", "5", "6"]),
            property("c", &["0", "1", "2", "3", "4", "5", "6"]),
        ],
        vec![0, 0, 0],
    );
    assert!(matches!(
        refused(many),
        Err(RegistryError::Type(TypeError::TooManyStates(_)))
    ));
    let unsorted = with(
        vec![property("b", &["x", "y"]), property("a", &["x", "y"])],
        vec![0, 0],
    );
    assert!(matches!(
        refused(unsorted),
        Err(RegistryError::Type(TypeError::InvalidProperty { .. }))
    ));
    for values in [&[][..], &["x"][..], &["x", "x"][..], &["X", "y"][..]] {
        assert!(
            matches!(
                refused(with(vec![property("a", values)], vec![0])),
                Err(RegistryError::Type(TypeError::InvalidValues { .. }))
            ),
            "{values:?}"
        );
    }
    for default in [vec![], vec![2], vec![0, 0]] {
        assert!(
            matches!(
                refused(with(vec![property("a", &["x", "y"])], default.clone())),
                Err(RegistryError::Type(TypeError::InvalidDefault(_)))
            ),
            "{default:?}"
        );
    }
    assert!(matches!(
        BlockRegistry::with_types(vec![air()], vec![air_type(), air_type()]),
        Err(RegistryError::Type(TypeError::Duplicate(_)))
    ));

    // A key naming a property the type lacks, a value it lacks, or missing one.
    for key in [
        "mossholm:furnace[facing=north]",
        "mossholm:furnace[facing=up,lit=false]",
        "mossholm:furnace[age=1,facing=north,lit=false]",
    ] {
        assert_eq!(
            BlockRegistry::with_types(vec![air(), block(key)], vec![air_type(), furnace_type()]),
            Err(RegistryError::NoSuchState(key.to_owned())),
            "{key}"
        );
    }
    // Every state needs an id.
    let mut partial: Vec<BlockDef> = vec![air()];
    partial.extend(keys(&furnace_type()).iter().skip(1).map(|key| block(key)));
    assert_eq!(
        BlockRegistry::with_types(partial, vec![air_type(), furnace_type()]),
        Err(RegistryError::MissingState {
            block: "mossholm:furnace".to_owned(),
            index: 0
        })
    );
}

/// A random type of up to three properties of two to four values.
fn arbitrary_type() -> impl Strategy<Value = BlockTypeDef> {
    proptest::collection::vec(2usize..=4, 0..=3).prop_flat_map(|counts| {
        let properties: Vec<PropertyDef> = counts
            .iter()
            .enumerate()
            .map(|(index, count)| PropertyDef {
                name: format!("p{index}"),
                values: (0..*count).map(|value| format!("v{value}")).collect(),
            })
            .collect();
        let default: Vec<BoxedStrategy<u16>> = counts
            .iter()
            .map(|count| (0..u16::try_from(*count).unwrap()).boxed())
            .collect();
        (Just(properties), default).prop_map(|(properties, default)| BlockTypeDef {
            name: "test:thing".to_owned(),
            properties,
            default,
            aliases: Vec::new(),
            property_aliases: Vec::new(),
            value_aliases: Vec::new(),
            connects: None,
            support_on: Vec::new(),
            shapes: Vec::new(),
            corners: Vec::new(),
            connections: Vec::new(),
            connects_full_faces: false,
            connects_vertically: false,
            swing: None,
            joins: Vec::new(),
            light: Vec::new(),
            sky_cap: None,
            multi_cell: None,
            mining: None,
            signal: None,
            dampens: Vec::new(),
            branching: None,
            fluid: None,
            holds_fluid: false,
            surface: Vec::new(),
            climb: Vec::new(),
            motion: Vec::new(),
            interact: None,
            remains: None,
        })
    })
}

proptest! {
    /// Whatever the type and the order of its ids: setting a property gives that value and
    /// leaves every other property as it was; the default state has the declared values.
    #[test]
    fn with_property_sets_one_property_and_keeps_the_others(
        def in arbitrary_type(),
        seed in any::<u64>(),
    ) {
        let mut ids = keys(&def);
        // A deterministic shuffle: the ids of a type in any order.
        let len = ids.len();
        for index in (1..len).rev() {
            let other = usize::try_from(seed.rotate_left(u32::try_from(index).unwrap()) % (index as u64 + 1)).unwrap();
            ids.swap(index, other);
        }
        let mut defs = vec![air()];
        defs.extend(ids.iter().map(|key| block(key)));
        let registry = BlockRegistry::with_types(defs, vec![air_type(), def.clone()]).unwrap();
        let thing = registry.type_of("test:thing").unwrap();
        let default = registry.default_state(thing).unwrap();
        for (number, value) in def.default.iter().enumerate() {
            let property = PropertyId(u8::try_from(number).unwrap());
            prop_assert_eq!(registry.value(default, property), Some(*value));
        }
        for id in registry.ids().skip(1) {
            for (number, property_def) in def.properties.iter().enumerate() {
                let property = PropertyId(u8::try_from(number).unwrap());
                for value in 0..u16::try_from(property_def.values.len()).unwrap() {
                    let changed = registry.with_property(id, property, value).unwrap();
                    prop_assert_eq!(registry.value(changed, property), Some(value));
                    for other in 0..def.properties.len() {
                        let other = PropertyId(u8::try_from(other).unwrap());
                        if other != property {
                            prop_assert_eq!(registry.value(changed, other), registry.value(id, other));
                        }
                    }
                }
            }
        }
    }
}

/// The keys come in state index order, and a typed registry gives its type definitions back.
#[test]
fn state_keys_follow_the_index_and_types_come_back() {
    assert_eq!(
        furnace_type().state_keys()[..3],
        [
            "mossholm:furnace[facing=north,lit=false]",
            "mossholm:furnace[facing=north,lit=true]",
            "mossholm:furnace[facing=east,lit=false]",
        ]
    );
    assert_eq!(air_type().state_keys(), [AIR_NAME]);
    let registry = furnace_registry();
    let furnace = registry
        .type_defs()
        .into_iter()
        .find(|def| def.name == "mossholm:furnace");
    assert_eq!(furnace, Some(furnace_type()));
}

/// A placeholder whose block has a type now (an older key of it) is still a placeholder.
#[test]
fn a_placeholder_of_a_typed_block_stays_a_placeholder() {
    let old = BlockDef {
        name: "mossholm:furnace".to_owned(),
        flags: BlockFlags::UNKNOWN_BLOCK,
        color: [0; 3],
    };
    let mut defs = vec![air(), old];
    defs.extend(keys(&furnace_type()).iter().map(|key| block(key)));
    let registry = BlockRegistry::with_types(defs, vec![air_type(), furnace_type()]).unwrap();
    assert_eq!(
        registry.block_type(registry.id_of("mossholm:furnace").unwrap()),
        None
    );
}

/// Every text of a type is bounded first, and the error never carries it (a
/// hostile snapshot's types reach this check).
#[test]
fn a_types_long_text_is_refused_without_being_echoed() {
    let long = "a".repeat(MAX_BLOCK_NAME_LEN + 1);
    let named = |name: String, property_name: &str, value: &str| BlockTypeDef {
        name,
        properties: vec![property(property_name, &[value, "zz"])],
        default: vec![0],
        ..BlockTypeDef::default()
    };
    for def in [
        named(format!("a:{long}"), "p", "v"),
        named("mossholm:thing".to_owned(), &long, "v"),
        named("mossholm:thing".to_owned(), "p", &long),
    ] {
        let error = BlockRegistry::with_types(vec![air()], vec![air_type(), def]).unwrap_err();
        assert!(
            matches!(error, RegistryError::Type(TypeError::TextTooLong { .. })),
            "{error:?}"
        );
        assert!(error.to_string().len() < 200);
    }
}

/// A connection group is a `namespace:name` id within the name bound, refused
/// without being echoed otherwise.
#[test]
fn a_bad_connection_group_is_refused() {
    let with_group = |group: String| BlockTypeDef {
        name: "mossholm:fence".to_owned(),
        connects: Some(group),
        ..BlockTypeDef::default()
    };
    let refused = |def| BlockRegistry::with_types(vec![air()], vec![air_type(), def]).unwrap_err();
    for group in ["", "nogroup", "Bad:Group"] {
        assert!(
            matches!(
                refused(with_group(group.to_owned())),
                RegistryError::Type(TypeError::InvalidGroup(_))
            ),
            "{group:?}"
        );
    }
    let long = refused(with_group(format!("a:{}", "a".repeat(MAX_BLOCK_NAME_LEN))));
    assert!(matches!(
        long,
        RegistryError::Type(TypeError::TextTooLong { .. })
    ));
    assert!(long.to_string().len() < 200);
}

/// A type's corner variants are none or one per state.
#[test]
fn corner_variants_are_one_per_state() {
    use crate::shape::CornerShapes;
    let with = |count: usize| BlockTypeDef {
        name: "mossholm:stairs".to_owned(),
        properties: vec![property("facing", &["north", "east", "south", "west"])],
        default: vec![0],
        corners: vec![<[CornerShapes; 4]>::default(); count],
        connections: Vec::new(),
        connects_full_faces: false,
        connects_vertically: false,
        swing: None,
        joins: Vec::new(),
        light: Vec::new(),
        ..BlockTypeDef::default()
    };
    assert_eq!(
        TypeEntry::new(with(3)).unwrap_err(),
        TypeError::CornerCount("mossholm:stairs".to_owned())
    );
    assert!(TypeEntry::new(with(4)).is_ok());
    assert!(TypeEntry::new(with(0)).is_ok());
}
