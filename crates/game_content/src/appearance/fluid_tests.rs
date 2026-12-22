//! The `fluid` look of an appearance file (ADR 0047, water step W3).

use game_voxel::{BlockId, FluidLook};

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};

/// The pack's fluids carry their looks, on every state and by both ways of loading, and no
/// other block has one.
#[test]
fn the_shipped_fluids_have_their_looks() {
    let registry = shipped_registry();
    let strict = load_appearances(&[game_looks()], &registry).expect("shipped looks load");
    let tolerant = parse_appearances(&[game_looks()])
        .expect("shipped looks parse")
        .resolve(&registry);
    assert_eq!(strict.blocks, tolerant.blocks);
    let water = FluidLook {
        translucent: true,
        fog_color: [0x0f, 0x2f, 0x6b],
        fog_distance: 48,
    };
    let mut fluids = 0;
    for id in registry.ids() {
        let look = strict.blocks.fluid(id);
        match file_name_of(&registry, id) {
            "mossholm_survival:water" => assert_eq!(look, water),
            "mossholm_survival:lava" => {
                assert_eq!((look.translucent, look.fog_distance), (false, 2));
            }
            _ => {
                assert_eq!(look, FluidLook::default());
                continue;
            }
        }
        fluids += 1;
    }
    assert_eq!(fluids, 32, "16 states each");
    assert_eq!(strict.blocks.fluid(BlockId(u16::MAX)), FluidLook::default());
}

/// A look out of range, or on a block that is no fluid, names its file, line and field.
#[test]
fn bad_fluid_looks_are_reported_with_their_line() {
    let blocks = [
        ("a.ron", "(color: (1, 2, 3))"),
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
    ];
    let registry = crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
    let look =
        "(\n    textures: all(\"stone\"),\n    fluid: (fog_color: \"blue\", fog_distance: 0),\n)";
    let Err(LoadError::Invalid(errors)) =
        load_engine_appearances(ENGINE_DIR, &registry, &[("a.ron", look)], &["stone.png"])
    else {
        panic!("refused");
    };
    let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(shown.len(), 3, "{shown:#?}");
    let at = "content/mossholm/assets/blocks/a.ron:3: fluid";
    assert!(
        shown[0].starts_with(&format!("{at}.fog_color: invalid colour `blue`")),
        "{shown:#?}"
    );
    assert!(
        shown[1].starts_with(&format!("{at}.fog_distance: ")),
        "{shown:#?}"
    );
    assert!(shown[2].starts_with(&format!("{at}: ")), "{shown:#?}");
}
