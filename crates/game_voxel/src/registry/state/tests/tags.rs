//! Block tags, and the blocks a type names: checked and resolved, never expanded into each type.

use super::*;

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
