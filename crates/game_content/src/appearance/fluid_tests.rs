//! The `fluid` look of an appearance file (ADR 0047).

use game_voxel::{BlockId, appearance::FluidLook};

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
    // A layer's number is its texture's place, after the missing texture's.
    let layer = |name: &str| {
        let place = strict.textures.iter().position(|texture| texture == name)?;
        u16::try_from(place + 1).ok()
    };
    let water = FluidLook {
        translucent: true,
        fog_color: [0x0f, 0x2f, 0x6b],
        fog_distance: 48,
        flow: layer("mossholm_survival:water_flow"),
        sky_light: 12,
    };
    assert!(water.flow.is_some());
    let mut fluids = 0;
    for id in registry.ids() {
        let look = strict.blocks.fluid(id);
        match file_name_of(&registry, id) {
            "mossholm_survival:water" => assert_eq!(look, water),
            "mossholm_survival:lava" => {
                assert_eq!((look.translucent, look.fog_distance), (false, 2));
                assert_eq!(look.flow, layer("mossholm_survival:lava_flow"));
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

/// The layers whose alpha is an opacity: a translucent fluid's still and flowing textures and a
/// translucent block's, not an opaque one's nor any other block's.
#[test]
fn translucent_layers_are_blended() {
    let pack = parse_appearances(&[game_looks()]).expect("shipped looks parse");
    let blended: Vec<&str> = pack
        .blended
        .iter()
        .map(|&layer| pack.textures[usize::from(layer) - 1].as_str())
        .collect();
    assert_eq!(
        blended,
        [
            "mossholm_survival:ice",
            "mossholm_survival:slime_block",
            "mossholm_survival:water_flow",
            "mossholm_survival:water_still"
        ]
    );
}

/// A look out of range, or on a block that is no fluid, names its file, line and field.
#[test]
fn bad_fluid_looks_are_reported_with_their_line() {
    let blocks = [
        ("a.ron", "(color: (1, 2, 3))"),
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
    let look = "(\n    textures: all(\"stone\"),\n    fluid: (fog_color: \"blue\", fog_distance: 0,\n    flow: \"runs\"),\n)";
    let Err(LoadError::Invalid(errors)) =
        load_engine_appearances(ENGINE_DIR, &registry, &[("a.ron", look)], &["stone.png"])
    else {
        panic!("refused");
    };
    let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(shown.len(), 4, "{shown:#?}");
    let at = "content/mossholm/assets/blocks/a.ron:3: fluid";
    assert!(
        shown[0].starts_with(&format!("{at}.fog_color: invalid colour `blue`")),
        "{shown:#?}"
    );
    assert!(
        shown[1].starts_with(&format!("{at}.fog_distance: ")),
        "{shown:#?}"
    );
    let flow = "content/mossholm/assets/blocks/a.ron:4: fluid.flow: ";
    assert!(shown[2].starts_with(flow), "{shown:#?}");
    assert!(shown[3].starts_with(&format!("{at}: ")), "{shown:#?}");
}
