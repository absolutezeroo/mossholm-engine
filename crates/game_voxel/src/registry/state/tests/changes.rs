//! What a type becomes: a press fits it, and what it leaves is the nearest state.

use super::*;

/// ADR 0041's amendment: a press writes one property and keeps the others; a hostile snapshot's
/// is refused when it names no such property or value, changes nothing, or does not fit the
/// states.
#[test]
fn a_press_fits_its_type() {
    use crate::{
        Face,
        interact::{Interact, SneakPress},
    };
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
            property(crate::fluid::FLUID_FALLING, &["false", "true"]),
            property(
                crate::fluid::FLUID_LEVEL,
                &["0", "1", "2", "3", "4", "5", "6", "7"],
            ),
        ],
        default: vec![0, 0],
        fluid: Some(crate::fluid::FluidMotion {
            half_life_ms: 100,
            sprint_half_life_ms: 100,
            ..crate::fluid::FluidMotion::default()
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
