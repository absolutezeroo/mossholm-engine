//! A block whose holes are closed from afar (`filled_afar`, ADR 0022 amendment of 2026-12-26):
//! what a file may say, and which blocks and layers it holds for.

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};

/// `more`, lines of the file of `mossholm:holes` (a cutout cube), or of `mossholm:whole`, opaque.
fn load(block: &str, more: &str) -> Result<ResolvedAppearances, Vec<String>> {
    let blocks = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "holes.ron",
            "(color: (1, 2, 3), opaque: false, render: cutout)",
        ),
        ("whole.ron", "(color: (1, 2, 3))"),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
    let of = |name: &str| {
        let more = if name == block { more } else { "" };
        format!("(\n    textures: all(\"plain\"),\n    {more}\n)")
    };
    let [holes, whole] = ["holes", "whole"].map(of);
    let files = [("holes.ron", holes.as_str()), ("whole.ron", whole.as_str())];
    load_engine_appearances(ENGINE_DIR, &registry, &files, &["plain.png"]).map_err(|error| {
        match error {
            LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
            other => panic!("expected content errors, got {other:?}"),
        }
    })
}

#[test]
fn only_a_block_with_holes_may_have_them_closed() {
    let looks = load("holes", "filled_afar: true,").unwrap().blocks;
    let filled =
        |looks: &BlockAppearances| [1, 2].map(|id| looks.is_filled_afar(game_voxel::BlockId(id)));
    assert_eq!(filled(&looks), [true, false]);
    assert_eq!(filled(&load("holes", "").unwrap().blocks), [false; 2]);
    let errors = load("whole", "filled_afar: true,").unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    let place = format!("{ENGINE_DIR}/assets/blocks/whole.ron:3: filled_afar: ");
    assert!(errors[0].starts_with(&place), "{errors:?}");
}

/// The game pack's leaves, all of them, and nothing one looks through.
#[test]
fn the_shipped_leaves_close_from_afar_and_the_glass_does_not() {
    let registry = shipped_registry();
    let pack = parse_appearances(&[game_looks()]).unwrap();
    let looks = pack.resolve(&registry).blocks;
    let mut seen = 0;
    for id in registry.ids() {
        let name = registry.name(id).unwrap_or_default();
        assert_eq!(looks.is_filled_afar(id), name.contains("_leaves"), "{name}");
        seen += usize::from(looks.is_filled_afar(id));
    }
    assert!(seen >= 8, "{seen}");
    let textures: BTreeSet<&str> = pack
        .filled
        .iter()
        .map(|&layer| pack.textures[usize::from(layer) - 1].as_str())
        .collect();
    assert!(textures.contains("mossholm_survival:oak_leaves"));
    assert!(
        textures.iter().all(|name| name.contains("_leaves")),
        "{textures:?}"
    );
}
