//! The light a type's states give, take and cap.

use super::*;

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
    use crate::emission::Dampening;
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
        crate::emission::MAX_LIGHT_LEVEL
    );
    assert_eq!(
        registry.sky_cap(BlockId(u16::MAX)),
        crate::emission::MAX_LIGHT_LEVEL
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
