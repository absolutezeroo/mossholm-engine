use proptest::prelude::*;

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

/// An untyped registry (`new`) has no types: every query answers nothing, as before B1.
#[test]
fn an_untyped_registry_has_no_states() {
    let registry = BlockRegistry::new(vec![air(), block("mossholm:stone")]).unwrap();
    let stone = registry.id_of("mossholm:stone").unwrap();
    assert_eq!(registry.block_type(stone), None);
    assert_eq!(registry.type_count(), 0);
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
    // 5 × 5 × 5 = 125 states: refused before any table is sized.
    let many = with(
        vec![
            property("a", &["0", "1", "2", "3", "4"]),
            property("b", &["0", "1", "2", "3", "4"]),
            property("c", &["0", "1", "2", "3", "4"]),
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

/// Every text of a type is bounded first, and the error never carries it (step B1-5: a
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

/// Step B1-10: a connection group is a `namespace:name` id within the name bound, refused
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

/// Step B3-5a: a type may name the blocks it stands on (a flower on dirt); the list is sorted,
/// each name once and each a type of the registry, and a placeholder below still holds it.
#[test]
fn the_blocks_a_type_stands_on_are_checked_and_resolved() {
    use crate::{Face, FaceSupport, Need, StateShapes};
    let solid = |name: &str| BlockTypeDef {
        name: name.to_owned(),
        ..BlockTypeDef::default()
    };
    let flower = |on: &[&str]| BlockTypeDef {
        name: "mossholm:flower".to_owned(),
        support_on: on.iter().map(|name| (*name).to_owned()).collect(),
        shapes: vec![StateShapes {
            needs: Some(Need {
                face: Face::NegY,
                area: FaceSupport::Full,
            }),
            ..StateShapes::of_flags(false, false, false)
        }],
        ..BlockTypeDef::default()
    };
    let removed = BlockDef {
        name: "oldmod:soil".to_owned(),
        flags: BlockFlags::UNKNOWN_BLOCK,
        color: [0; 3],
    };
    let defs = || {
        vec![
            air(),
            block("mossholm:dirt"),
            BlockDef {
                name: "mossholm:flower".to_owned(),
                flags: BlockFlags::default(),
                color: [0; 3],
            },
            block("mossholm:stone"),
            removed.clone(),
        ]
    };
    let types = |on: &[&str]| {
        vec![
            air_type(),
            solid("mossholm:dirt"),
            flower(on),
            solid("mossholm:stone"),
        ]
    };
    let registry = BlockRegistry::with_types(defs(), types(&["mossholm:dirt"])).unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    let flower_id = id("mossholm:flower");
    assert_eq!(registry.support_on(flower_id), ["mossholm:dirt".to_owned()]);
    assert!(registry.stands_on(flower_id, id("mossholm:dirt")));
    assert!(!registry.stands_on(flower_id, id("mossholm:stone")));
    assert!(!registry.stands_on(flower_id, BlockId::AIR));
    // A block of a removed pack offers a full face and counts as one of them (the audit's
    // D05: removing a pack never breaks what stood on its blocks); so does an unknown id.
    assert!(registry.stands_on(flower_id, id("oldmod:soil")));
    assert!(registry.stands_on(flower_id, BlockId(u16::MAX)));
    // Without a list, any block offering the face.
    let any = BlockRegistry::with_types(defs(), types(&[])).unwrap();
    assert!(any.stands_on(flower_id, any.id_of("mossholm:stone").unwrap()));
    let refused = |on: &[&str]| BlockRegistry::with_types(defs(), types(on)).unwrap_err();
    for on in [
        &["mossholm:stone", "mossholm:dirt"][..],
        &["mossholm:dirt", "mossholm:dirt"][..],
        &["no namespace"][..],
    ] {
        assert!(
            matches!(
                refused(on),
                RegistryError::Type(TypeError::InvalidSupportBlocks(_))
            ),
            "{on:?}"
        );
    }
    assert_eq!(
        refused(&["mossholm:gravel"]),
        RegistryError::Type(TypeError::UnknownSupportBlock {
            block: "mossholm:flower".to_owned(),
            name: "mossholm:gravel".to_owned(),
        })
    );
    // A placeholder is no type: a list may not name it.
    assert!(matches!(
        refused(&["oldmod:soil"]),
        RegistryError::Type(TypeError::UnknownSupportBlock { .. })
    ));
}

/// Step B3-6a: a type's corner variants are none or one per state.
#[test]
fn corner_variants_are_one_per_state() {
    use crate::CornerShapes;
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

/// A registry of air and `count` single-state types `t:b<i>`, each standing on the tag `t:all`
/// whose members are every one of them.
fn tagged(count: usize, extra_tag: bool) -> Result<BlockRegistry, RegistryError> {
    // Type numbers in the reverse order of the names: a member list sorted by name is not
    // sorted by number (the binary search must use the latter).
    let names: Vec<String> = (0..count).rev().map(|i| format!("t:b{i:05}")).collect();
    let mut defs = vec![air()];
    defs.extend(names.iter().map(|name| block(name)));
    let mut types = vec![air_type()];
    types.extend(names.iter().map(|name| BlockTypeDef {
        name: name.clone(),
        support_on: vec!["#t:all".to_owned()],
        ..air_type()
    }));
    let mut members = names.clone();
    members.sort();
    let mut tags = vec![BlockTagDef {
        name: "t:all".to_owned(),
        members,
    }];
    if extra_tag {
        tags.push(BlockTagDef {
            name: "t:dead".to_owned(),
            members: Vec::new(),
        });
    }
    BlockRegistry::with_types_and_tags(defs, types, tags)
}

/// ADR 0040, security review of step T3: a tag named by every type is kept once and read by
/// index, never copied into each type (a hostile snapshot of 65,536 types naming a tag of
/// 65,536 members would otherwise cost gigabytes); membership still answers through it.
#[test]
fn a_tag_is_never_expanded_into_each_type() {
    let registry = tagged(4096, false).unwrap();
    for entry in &registry.types {
        assert!(entry.support_types.is_empty(), "{}", entry.name);
    }
    let first = registry.id_of("t:b00000").unwrap();
    let last = registry.id_of("t:b04095").unwrap();
    assert!(registry.may_stand_on(first, last));
    assert!(registry.may_stand_on(last, first));
    assert!(!registry.may_stand_on(first, BlockId::AIR));
}

/// Only the tags some `on` names are kept: a tag no type names is refused (one form per table).
#[test]
fn a_tag_no_type_names_is_refused() {
    assert!(matches!(
        tagged(2, true),
        Err(RegistryError::Type(TypeError::InvalidTag(name))) if name == "t:dead"
    ));
}

/// A tag table in one form only: members unsorted or repeated, tags unsorted or repeated, and
/// an `on` naming a tag the table lacks are refused.
#[test]
fn a_malformed_tag_table_is_refused() {
    let build = |members: &[&str], tags: &[&str], on: &str| {
        let mut types = vec![air_type()];
        for name in ["t:a", "t:b"] {
            types.push(BlockTypeDef {
                name: name.to_owned(),
                support_on: vec![on.to_owned()],
                ..air_type()
            });
        }
        let tags = tags
            .iter()
            .map(|name| BlockTagDef {
                name: (*name).to_owned(),
                members: members.iter().map(|m| (*m).to_owned()).collect(),
            })
            .collect();
        BlockRegistry::with_types_and_tags(vec![air(), block("t:a"), block("t:b")], types, tags)
    };
    assert!(build(&["t:a", "t:b"], &["t:x"], "#t:x").is_ok());
    for (members, tags, on) in [
        (&["t:b", "t:a"][..], &["t:x"][..], "#t:x"),
        (&["t:a", "t:a"][..], &["t:x"][..], "#t:x"),
        (&["t:a", "t:zz"][..], &["t:x"][..], "#t:x"),
        (&["t:a"][..], &["t:y", "t:x"][..], "#t:x"),
        (&["t:a"][..], &["t:x", "t:x"][..], "#t:x"),
    ] {
        assert!(
            matches!(
                build(members, tags, on),
                Err(RegistryError::Type(TypeError::InvalidTag(_)))
            ),
            "{members:?} {tags:?}"
        );
    }
    assert!(matches!(
        build(&["t:a"], &["t:x"], "#t:y"),
        Err(RegistryError::Type(TypeError::UnknownSupportTag { .. }))
    ));
}

/// ADR 0042: each state emits its own light (a lit furnace glows, an unlit one does not);
/// air, a placeholder and an unknown id emit nothing; a type all of whose states are dark
/// keeps no list (equal meanings, equal values); a list of another length is refused.
#[test]
fn each_state_emits_its_own_light() {
    let lit = Emission::of_level(13, [255, 170, 90]).unwrap();
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .chain([BlockDef {
            name: "oldmod:lamp".to_owned(),
            flags: BlockFlags::UNKNOWN_BLOCK,
            color: [0; 3],
        }])
        .collect();
    // States in index order: facing (4) then lit (2), lit fastest.
    let furnace = BlockTypeDef {
        light: (0..8)
            .map(|index| if index % 2 == 1 { lit } else { Emission::NONE })
            .collect(),
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace]).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.emission(id("mossholm:furnace[facing=east,lit=true]")),
        lit
    );
    assert_eq!(
        registry.emission(id("mossholm:furnace[facing=east,lit=false]")),
        Emission::NONE
    );
    assert_eq!(registry.emission(BlockId::AIR), Emission::NONE);
    assert_eq!(registry.emission(id("oldmod:lamp")), Emission::NONE);
    assert_eq!(registry.emission(BlockId(u16::MAX)), Emission::NONE);

    let dark = BlockTypeDef {
        light: vec![Emission::NONE; 8],
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), dark]).unwrap();
    let furnace = registry
        .block_type(id("mossholm:furnace[facing=east,lit=true]"))
        .unwrap();
    assert!(registry.type_light(furnace).is_empty());
    assert_eq!(
        registry,
        BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace_type()]).unwrap()
    );

    let short = BlockTypeDef {
        light: vec![lit; 7],
        ..furnace_type()
    };
    assert!(matches!(
        BlockRegistry::with_types(defs, vec![air_type(), short]),
        Err(RegistryError::Type(TypeError::LightCount(_)))
    ));
}

/// ADR 0042 amendment of 2026-12-23: what a state takes from light is its own, none elsewhere;
/// states that all take nothing are a type without any; one entry per state or none.
#[test]
fn each_state_dampens_light_on_its_own() {
    use crate::light::Dampening;
    let shut = Dampening::new(3, 15, 0).unwrap();
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let with = |dampens: Vec<Dampening>| {
        let furnace = BlockTypeDef {
            dampens,
            ..furnace_type()
        };
        BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace])
    };
    // Facing (4) then lit (2), lit fastest.
    let unlit = |index: usize| {
        if index.is_multiple_of(2) {
            shut
        } else {
            Dampening::NONE
        }
    };
    let registry = with((0..8).map(unlit).collect()).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (off, on) = (
        id("mossholm:furnace[facing=west,lit=false]"),
        id("mossholm:furnace[facing=west,lit=true]"),
    );
    assert_eq!(registry.dampening(off).channels(), [3, 15, 0]);
    assert!(registry.dampening(on).is_none());
    assert!(registry.dampening(BlockId::AIR).is_none());
    assert!(registry.dampening(BlockId(u16::MAX)).is_none());
    assert_eq!(with(vec![Dampening::NONE; 8]), with(Vec::new()));
    assert!(matches!(
        with(vec![shut; 7]),
        Err(RegistryError::Type(TypeError::DampeningCount(_)))
    ));
    assert_eq!(Dampening::new(16, 0, 0), None);
}

/// ADR 0042 amendment of 2026-12-20 (leaves): a type's sky cap is read for each of its
/// states, absent elsewhere (15: no cap), and only levels 1 to 14 are a cap.
#[test]
fn a_types_sky_cap_is_read_for_its_states_and_bounded() {
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let capped = BlockTypeDef {
        sky_cap: Some(11),
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), capped]).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.sky_cap(id("mossholm:furnace[facing=east,lit=true]")),
        11
    );
    assert_eq!(
        registry.sky_cap(id("mossholm:furnace[facing=west,lit=false]")),
        11
    );
    assert_eq!(
        registry.sky_cap(BlockId::AIR),
        crate::light::MAX_LIGHT_LEVEL
    );
    assert_eq!(
        registry.sky_cap(BlockId(u16::MAX)),
        crate::light::MAX_LIGHT_LEVEL
    );
    for cap in [0, 15, 200] {
        let refused = BlockTypeDef {
            sky_cap: Some(cap),
            ..furnace_type()
        };
        assert!(
            matches!(
                BlockRegistry::with_types(defs.clone(), vec![air_type(), refused]),
                Err(RegistryError::Type(TypeError::BadSkyCap(_)))
            ),
            "{cap}"
        );
    }
}

/// ADR 0051: a type's surfaces are none or one per state, each in range; a type all of whose
/// states are ordinary ground keeps none (equal meanings are equal values); a state reads its
/// own, ordinary ground elsewhere.
#[test]
fn surfaces_are_one_per_state_and_in_range() {
    use crate::surface::{MAX_BOUNCE, MAX_SLIP, MAX_SURFACE_FACTOR, MIN_SLIP};
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let sliding = Surface {
        slip: 980,
        bounce: 40,
        ..Surface::DEFAULT
    };
    // States in index order: facing (4) then lit (2), lit fastest.
    let furnace = BlockTypeDef {
        surface: (0..8)
            .map(|index| {
                if index % 2 == 1 {
                    sliding
                } else {
                    Surface::DEFAULT
                }
            })
            .collect(),
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace]).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.surface(id("mossholm:furnace[facing=east,lit=true]")),
        sliding
    );
    assert_eq!(
        registry.surface(id("mossholm:furnace[facing=east,lit=false]")),
        Surface::DEFAULT
    );
    assert_eq!(registry.surface(BlockId::AIR), Surface::DEFAULT);
    assert_eq!(registry.surface(BlockId(u16::MAX)), Surface::DEFAULT);

    // Every state ordinary ground: no list, the same registry as without one.
    let ordinary = BlockTypeDef {
        surface: vec![Surface::DEFAULT; 8],
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), ordinary]).unwrap();
    let furnace = registry
        .block_type(id("mossholm:furnace[facing=east,lit=true]"))
        .unwrap();
    assert!(registry.type_surface(furnace).is_empty());
    assert_eq!(
        registry,
        BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace_type()]).unwrap()
    );

    // Neither none nor one per state, or one value past its range: refused.
    let refused = |surface: Vec<Surface>| {
        let def = BlockTypeDef {
            surface,
            ..furnace_type()
        };
        matches!(
            BlockRegistry::with_types(defs.clone(), vec![air_type(), def]),
            Err(RegistryError::Type(TypeError::BadSurface(_)))
        )
    };
    assert!(refused(vec![sliding; 7]));
    assert!(refused(vec![sliding; 9]));
    for bad in [
        Surface {
            slip: MIN_SLIP - 1,
            ..Surface::DEFAULT
        },
        Surface {
            slip: MAX_SLIP + 1,
            ..Surface::DEFAULT
        },
        Surface {
            speed: MAX_SURFACE_FACTOR + 1,
            ..Surface::DEFAULT
        },
        Surface {
            jump: MAX_SURFACE_FACTOR + 1,
            ..Surface::DEFAULT
        },
        Surface {
            bounce: MAX_BOUNCE + 1,
            ..Surface::DEFAULT
        },
        Surface {
            sneak_bounce: MAX_BOUNCE + 1,
            ..Surface::DEFAULT
        },
        Surface {
            bounce_max: crate::surface::MAX_BOUNCE_HEIGHT + 1,
            ..Surface::DEFAULT
        },
    ] {
        let mut surfaces = vec![sliding; 8];
        surfaces[3] = bad;
        assert!(refused(surfaces), "{bad:?}");
    }
}

/// ADR 0051: a type's climbs are none or one entry per state, each speed in range; a state
/// reads its own; no state climbed is no list.
#[test]
fn climbs_are_one_per_state_and_in_range() {
    use crate::surface::MAX_CLIMB_SPEED;
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let with = |climb: Vec<Option<Climb>>| {
        let def = BlockTypeDef {
            climb,
            ..furnace_type()
        };
        BlockRegistry::with_types(defs.clone(), vec![air_type(), def])
    };
    let quick = Climb {
        up: MAX_CLIMB_SPEED,
        ..Climb::DEFAULT
    };
    // States in index order: facing (4) then lit (2), lit fastest: east lit is 3.
    let mut climbs = vec![None; 8];
    climbs[3] = Some(quick);
    let registry = with(climbs.clone()).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.climb(id("mossholm:furnace[facing=east,lit=true]")),
        Some(quick)
    );
    assert_eq!(
        registry.climb(id("mossholm:furnace[facing=east,lit=false]")),
        None
    );
    assert_eq!(registry.climb(BlockId::AIR), None);
    assert_eq!(registry.climb(BlockId(u16::MAX)), None);
    assert_eq!(with(vec![None; 8]).unwrap(), with(Vec::new()).unwrap());

    let refused = |climb| {
        matches!(
            with(climb),
            Err(RegistryError::Type(TypeError::BadClimb(_)))
        )
    };
    assert!(refused(vec![Some(quick); 7]));
    let past = MAX_CLIMB_SPEED + 1;
    for bad in [
        Climb {
            up: past,
            ..Climb::DEFAULT
        },
        Climb {
            down: past,
            ..Climb::DEFAULT
        },
        Climb {
            sideways: past,
            ..Climb::DEFAULT
        },
        Climb {
            sneak_down: past,
            ..Climb::DEFAULT
        },
    ] {
        climbs[5] = Some(bad);
        assert!(refused(climbs.clone()), "{bad:?}");
    }
}

/// ADR 0051: a type's motions are none or one entry per state, each value in range; the
/// registry knows the farthest reach, and that a content moves no body.
#[test]
fn motions_are_one_per_state_and_in_range() {
    use crate::Face;
    use crate::motion::{
        Carry, Drag, Lift, MAX_DRAG_SPEED, MAX_LIFT_REACH, MAX_LIFT_TIME_MS, MAX_MOTION_SPEED,
    };
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let with = |motion: Vec<Motion>| {
        let def = BlockTypeDef {
            motion,
            ..furnace_type()
        };
        BlockRegistry::with_types(defs.clone(), vec![air_type(), def])
    };
    let lift = Lift {
        toward: Face::PosY,
        speed: MAX_MOTION_SPEED,
        time_ms: MAX_LIFT_TIME_MS,
        reach: MAX_LIFT_REACH,
        fades: true,
        floats: false,
        sneaking: true,
    };
    let carry = Carry {
        toward: Face::NegX,
        speed: MAX_MOTION_SPEED,
        walking: true,
        sneaking: true,
    };
    let lifts = |lift: Lift| Motion {
        lift: Some(lift),
        ..Motion::NONE
    };
    let mut motions = vec![Motion::NONE; 8];
    motions[3] = lifts(lift);
    let registry = with(motions.clone()).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.motion(id("mossholm:furnace[facing=east,lit=true]")),
        lifts(lift)
    );
    let unlit = registry.motion(id("mossholm:furnace[facing=east,lit=false]"));
    assert_eq!(unlit, Motion::NONE);
    assert_eq!(registry.motion(BlockId(u16::MAX)), Motion::NONE);
    // Upwards only: `Face::ALL`'s fourth.
    let up = [0, 0, 0, MAX_LIFT_REACH, 0, 0];
    assert_eq!(registry.motion_reach(), Some(up));
    let still = with(vec![Motion::NONE; 8]).unwrap();
    assert_eq!(still, with(Vec::new()).unwrap());
    assert_eq!(still.motion_reach(), None);

    let refused = |motion| {
        matches!(
            with(motion),
            Err(RegistryError::Type(TypeError::BadMotion(_)))
        )
    };
    assert!(refused(vec![lifts(lift); 7]));
    let carries = |carry| Motion {
        carry: Some(carry),
        ..Motion::NONE
    };
    let drags = |drag| Motion {
        drag: Some(drag),
        ..Motion::NONE
    };
    for bad in [
        lifts(Lift {
            speed: MAX_MOTION_SPEED + 1,
            ..lift
        }),
        lifts(Lift {
            time_ms: MAX_LIFT_TIME_MS + 1,
            ..lift
        }),
        lifts(Lift {
            reach: MAX_LIFT_REACH + 1,
            ..lift
        }),
        carries(Carry {
            speed: MAX_MOTION_SPEED + 1,
            ..carry
        }),
        carries(Carry {
            toward: Face::PosY,
            ..carry
        }),
        drags(Drag {
            speed: 1001,
            ..Drag::NONE
        }),
        drags(Drag {
            jump: 1001,
            ..Drag::NONE
        }),
        drags(Drag {
            fall: MAX_DRAG_SPEED + 1,
            ..Drag::NONE
        }),
        drags(Drag {
            rise: MAX_DRAG_SPEED + 1,
            ..Drag::NONE
        }),
    ] {
        motions[5] = bad;
        assert!(refused(motions.clone()), "{bad:?}");
    }
}

/// ADR 0041's amendment: a press writes one property and keeps the others; a hostile snapshot's
/// is refused when it names no such property or value, changes nothing, or does not fit the
/// states.
#[test]
fn a_press_fits_its_type() {
    use crate::{Face, Interact, SneakPress};
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let with = |def: BlockTypeDef| BlockRegistry::with_types(defs.clone(), vec![air_type(), def]);
    // `lit`, after `facing`.
    let toggles = Interact {
        property: 1,
        next: vec![Some(1), Some(0)],
        faces: Vec::new(),
        sneaking: SneakPress::Refused,
    };
    let of = |interact: &Interact| BlockTypeDef {
        interact: Some(interact.clone()),
        ..furnace_type()
    };
    let registry = with(of(&toggles)).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (unlit, lit) = (
        id("mossholm:furnace[facing=east,lit=false]"),
        id("mossholm:furnace[facing=east,lit=true]"),
    );
    assert_eq!(registry.pressed(unlit, Face::PosY), Some(lit));
    assert_eq!(registry.pressed(lit, Face::NegX), Some(unlit));
    assert_eq!(registry.pressed(BlockId::AIR, Face::PosY), None);
    assert_eq!(registry.pressed(BlockId(u16::MAX), Face::PosY), None);

    let refused = |def| {
        matches!(
            with(def),
            Err(RegistryError::Type(TypeError::BadInteract(_)))
        )
    };
    let next = |next: &[Option<u8>]| Interact {
        next: next.to_vec(),
        ..toggles.clone()
    };
    let faces = |faces: Vec<u8>| Interact {
        faces,
        ..toggles.clone()
    };
    assert!(with(of(&faces(vec![1; 8]))).is_ok());
    for bad in [
        next(&[Some(1)]),
        next(&[Some(1), Some(0), None]),
        next(&[Some(0), Some(0)]),
        next(&[Some(2), Some(0)]),
        next(&[None, None]),
        faces(vec![1; 7]),
        faces(vec![1 << 6; 8]),
        Interact {
            property: 2,
            ..toggles.clone()
        },
        // `facing` is the placement's.
        Interact {
            property: 0,
            next: vec![Some(1), Some(2), Some(3), Some(0)],
            ..toggles.clone()
        },
    ] {
        assert!(refused(of(&bad)), "{bad:?}");
    }
}

/// ADR 0033's amendment of 2026-12-23: what a block leaves in its place keeps the properties both
/// have where the new one has that value too, or none when it is told so; a hostile snapshot's is
/// refused when it names no other block, nothing at all, or a fluid.
#[test]
fn a_block_leaves_the_nearest_state() {
    // Its `facing` has neither west nor the furnace's order, and it has no `lit`.
    let shell = BlockTypeDef {
        name: "mossholm:shell".to_owned(),
        properties: vec![
            property("facing", &["south", "east", "north"]),
            property("worn", &["false", "true"]),
        ],
        default: vec![2, 1],
        ..BlockTypeDef::default()
    };
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .chain(keys(&shell).iter().map(|key| block(key)))
        .collect();
    let with = |left: [Option<&str>; 3], keeps: bool| {
        let furnace = BlockTypeDef {
            remains: Some(Remains {
                left: left.map(|name| name.map(str::to_owned)),
                keeps,
            }),
            ..furnace_type()
        };
        BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace, shell.clone()])
    };
    let left = |registry: &BlockRegistry, key: &str, loss: Loss| {
        let left = registry.left_by(registry.id_of(key).unwrap(), loss);
        registry.state_key(left).unwrap()
    };
    let shell_name = Some("mossholm:shell");
    let registry = with([shell_name, None, shell_name], true).unwrap();
    for (from, to) in [
        ("facing=east,lit=true", "facing=east,worn=true"),
        ("facing=south,lit=false", "facing=south,worn=true"),
        ("facing=west,lit=true", "facing=north,worn=true"),
    ] {
        let from = format!("mossholm:furnace[{from}]");
        let to = format!("mossholm:shell[{to}]");
        assert_eq!(left(&registry, &from, Loss::Broken), to);
        assert_eq!(left(&registry, &from, Loss::Unsupported), to);
        assert_eq!(left(&registry, &from, Loss::Washed), AIR_NAME);
    }
    // The block left leaves nothing, nor does air, nor an id nobody knows.
    let shell_id = registry.id_of("mossholm:shell[facing=east,worn=true]");
    for id in [shell_id.unwrap(), BlockId::AIR, BlockId(u16::MAX)] {
        assert_eq!(registry.left_by(id, Loss::Broken), BlockId::AIR);
    }
    // Declared back as given.
    let again = BlockRegistry::with_types(defs.clone(), registry.type_defs()).unwrap();
    assert_eq!(again, registry);

    let plain = with([shell_name, None, None], false).unwrap();
    assert_eq!(
        left(
            &plain,
            "mossholm:furnace[facing=east,lit=true]",
            Loss::Broken
        ),
        "mossholm:shell[facing=north,worn=true]"
    );
    // A fluid, named by a block or leaving one itself.
    let fluid = BlockTypeDef {
        name: "mossholm:flow".to_owned(),
        properties: vec![
            property(crate::FLUID_FALLING, &["false", "true"]),
            property(
                crate::FLUID_LEVEL,
                &["0", "1", "2", "3", "4", "5", "6", "7"],
            ),
        ],
        default: vec![0, 0],
        fluid: Some(crate::FluidMotion {
            half_life_ms: 100,
            sprint_half_life_ms: 100,
            ..crate::FluidMotion::default()
        }),
        ..BlockTypeDef::default()
    };
    let mut wet = defs.clone();
    wet.extend(keys(&fluid).iter().map(|key| BlockDef {
        flags: BlockFlags::LIQUID,
        ..block(key)
    }));
    let leaving = |of: BlockTypeDef, name: &str| BlockTypeDef {
        remains: Some(Remains {
            left: [Some(name.to_owned()), None, None],
            keeps: true,
        }),
        ..of
    };
    let types = |furnace: BlockTypeDef, fluid: BlockTypeDef| {
        BlockRegistry::with_types(wet.clone(), vec![air_type(), furnace, shell.clone(), fluid])
    };
    assert!(types(furnace_type(), fluid.clone()).is_ok());
    for bad in [
        types(leaving(furnace_type(), "mossholm:flow"), fluid.clone()),
        types(furnace_type(), leaving(fluid.clone(), "mossholm:shell")),
    ] {
        assert!(
            matches!(bad, Err(RegistryError::Type(TypeError::BadRemains(_)))),
            "{bad:?}"
        );
    }
    for bad in [
        [None, None, None],
        [Some("mossholm:furnace"), None, None],
        [shell_name, Some("mossholm:nowhere"), None],
        [None, None, Some("")],
    ] {
        assert!(
            matches!(
                with(bad, true),
                Err(RegistryError::Type(TypeError::BadRemains(_)))
            ),
            "{bad:?}"
        );
    }
}
