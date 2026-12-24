//! The registry: ids in definition order, names, states found by their key, and what it refuses.

use super::*;
use proptest::prelude::*;

fn def(name: &str, flags: BlockFlags) -> BlockDef {
    BlockDef {
        name: name.to_owned(),
        flags,
        color: [0, 0, 0],
    }
}

fn solid() -> BlockFlags {
    BlockFlags::SOLID
        .union(BlockFlags::OPAQUE)
        .union(BlockFlags::BREAKABLE)
        .union(BlockFlags::PLACEABLE)
}

#[test]
fn air_is_id_zero_and_ids_follow_definition_order() {
    let r = BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        def("mossholm:stone", solid()),
    ])
    .unwrap();
    assert_eq!(r.id_of(AIR_NAME), Some(BlockId::AIR));
    assert_eq!(r.id_of("mossholm:stone"), Some(BlockId(1)));
    assert_eq!(r.name(BlockId(1)), Some("mossholm:stone"));
    assert!(!r.is(BlockId::AIR, BlockFlags::SOLID));
    assert!(r.is(BlockId(1), BlockFlags::SOLID));
}

#[test]
fn ids_and_iter_list_every_block_in_order() {
    let red = BlockDef {
        color: [200, 10, 20],
        ..def("mossholm:stone", solid())
    };
    let r = BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        red,
        def("mossholm:glass", BlockFlags::SOLID),
    ])
    .unwrap();
    let ids: Vec<BlockId> = r.ids().collect();
    assert_eq!(ids, [BlockId(0), BlockId(1), BlockId(2)]);
    let all: Vec<_> = r.iter().collect();
    assert_eq!(
        all,
        [
            (BlockId::AIR, AIR_NAME, BlockFlags::default(), [0, 0, 0]),
            (BlockId(1), "mossholm:stone", solid(), [200, 10, 20]),
            (BlockId(2), "mossholm:glass", BlockFlags::SOLID, [0, 0, 0]),
        ]
    );
    for (id, name, flags, color) in r.iter() {
        assert!(r.contains(id));
        assert_eq!(r.name(id), Some(name));
        assert_eq!(r.flags(id), flags);
        assert_eq!(r.color(id), Some(color));
    }
    assert!(!r.contains(BlockId(3)));
    assert!(!r.contains(BlockId(u16::MAX)));
}

#[test]
fn unknown_id_is_solid_opaque_and_untouchable() {
    let r = BlockRegistry::new(vec![def(AIR_NAME, BlockFlags::default())]).unwrap();
    let flags = r.flags(BlockId(42));
    assert_eq!(flags, BlockFlags::UNKNOWN_BLOCK);
    assert!(flags.contains(BlockFlags::SOLID) && flags.contains(BlockFlags::OPAQUE));
    assert!(!flags.contains(BlockFlags::BREAKABLE) && !flags.contains(BlockFlags::PLACEABLE));
    assert_eq!(r.name(BlockId(42)), None);
}

#[test]
fn state_keys_are_registered_canonical_and_found_by_key() {
    let registry = BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        def("mossholm:oak_log[axis=x]", solid()),
        def("mossholm:oak_log[axis=y]", solid()),
        def("mossholm:furnace[facing=north,lit=false]", solid()),
    ])
    .unwrap();
    assert_eq!(registry.id_of("mossholm:oak_log[axis=y]"), Some(BlockId(2)));
    assert_eq!(
        registry.id_of("mossholm:furnace[facing=north,lit=false]"),
        Some(BlockId(3))
    );
    assert_eq!(registry.id_of("mossholm:oak_log"), None, "exact keys only");
    assert_eq!(registry.id_of(AIR_NAME), Some(BlockId::AIR));
    // One state, one key: unsorted properties are refused, and so is a malformed list.
    assert_eq!(
        BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:furnace[lit=false,facing=north]", solid()),
        ]),
        Err(RegistryError::NotCanonical(
            "mossholm:furnace[lit=false,facing=north]".into()
        ))
    );
    for bad in [
        "mossholm:log[]",
        "mossholm:log[axis]",
        "mossholm:log[axis=y",
        "mossholm:log[a=b,a=c]",
    ] {
        assert_eq!(
            BlockRegistry::new(vec![
                def(AIR_NAME, BlockFlags::default()),
                def(bad, solid())
            ]),
            Err(RegistryError::InvalidName(bad.into())),
            "{bad}"
        );
    }
}

#[test]
fn rejects_invalid_registries() {
    assert_eq!(BlockRegistry::new(vec![]), Err(RegistryError::Empty));
    assert_eq!(
        BlockRegistry::new(vec![def("mossholm:stone", solid())]),
        Err(RegistryError::FirstNotAir("mossholm:stone".into()))
    );
    assert_eq!(
        BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:stone", solid()),
            def("mossholm:stone", solid()),
        ]),
        Err(RegistryError::Duplicate("mossholm:stone".into()))
    );
    for bad in [
        "stone",
        "Core:stone",
        "core:",
        ":stone",
        "mossholm:st-one",
        "a:b:c",
    ] {
        assert_eq!(
            BlockRegistry::new(vec![
                def(AIR_NAME, BlockFlags::default()),
                def(bad, solid())
            ]),
            Err(RegistryError::InvalidName(bad.into())),
            "{bad}"
        );
    }
}

#[test]
fn rejects_long_names_and_unknown_flags() {
    let air = || def(AIR_NAME, BlockFlags::default());
    let longest = format!(
        "mossholm:{}",
        "a".repeat(MAX_BLOCK_NAME_LEN - "mossholm:".len())
    );
    assert!(BlockRegistry::new(vec![air(), def(&longest, solid())]).is_ok());
    let long = format!("{longest}a");
    assert_eq!(
        BlockRegistry::new(vec![air(), def(&long, solid())]),
        Err(RegistryError::NameTooLong {
            start: long.chars().take(32).collect(),
            len: MAX_BLOCK_NAME_LEN + 1,
        })
    );
    // Checked before anything else: a long first name is not echoed by `FirstNotAir`.
    assert!(matches!(
        BlockRegistry::new(vec![def(&long, solid())]),
        Err(RegistryError::NameTooLong { .. })
    ));
    // Every bit of the byte is a flag since `LIQUID` (ADR 0047): a fluid is never solid nor
    // opaque.
    let known_but_fluid = BlockFlags(BlockFlags::KNOWN.0 & !BlockFlags::LIQUID.0);
    assert!(BlockRegistry::new(vec![air(), def("mossholm:x", known_but_fluid)]).is_ok());
    assert_eq!(
        BlockRegistry::new(vec![air(), def("mossholm:x", BlockFlags::KNOWN)]),
        Err(RegistryError::FluidFlags("mossholm:x".into()))
    );
    assert!(
        BlockRegistry::new(vec![air(), def("mossholm:x", BlockFlags::LIQUID)]).is_ok(),
        "an untyped registry knows no types to check a fluid against"
    );
}

#[test]
fn a_name_is_two_valid_parts() {
    for ok in ["core", "my_mod2", "_"] {
        assert!(is_valid_name_part(ok), "{ok}");
        assert!(is_valid_name(&format!("{ok}:stone")), "{ok}");
    }
    for bad in ["", "Core", "my-mod", "a:b", "my mod", "é"] {
        assert!(!is_valid_name_part(bad), "{bad}");
        assert!(!is_valid_name(&format!("{bad}:stone")), "{bad}");
    }
}

#[test]
fn caps_at_65536_blocks() {
    let mut defs = vec![def(AIR_NAME, BlockFlags::default())];
    defs.extend((1..=65_536).map(|i| def(&format!("test:b{i}"), solid())));
    assert_eq!(
        BlockRegistry::new(defs),
        Err(RegistryError::TooMany(65_537))
    );
}

proptest! {
    #[test]
    fn name_and_id_round_trip(count in 1usize..200, pick in any::<prop::sample::Index>()) {
        let mut defs = vec![def(AIR_NAME, BlockFlags::default())];
        defs.extend((1..count).map(|i| def(&format!("test:b{i}"), solid())));
        let r = BlockRegistry::new(defs).unwrap();
        let id = BlockId(u16::try_from(pick.index(r.len())).unwrap());
        prop_assert_eq!(r.id_of(r.name(id).unwrap()), Some(id));
    }
}
