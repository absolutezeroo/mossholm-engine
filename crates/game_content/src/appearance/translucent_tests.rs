//! A block drawn blended (`translucent`, ADR 0022 amendment of 2026-12-23): what a file may say,
//! and which states it holds for.

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};
use game_voxel::BlockId;

const TEXTURES: &[&str] = &["plain.png", "tint.png"];

/// Air, then `mossholm:clear`, of two states and see-through, `mossholm:holes`, a cutout, and
/// `mossholm:whole`, opaque.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "clear.ron",
            "(color: (1, 2, 3), opaque: false, properties: { \"lit\": bool })",
        ),
        (
            "holes.ron",
            "(color: (1, 2, 3), opaque: false, render: cutout)",
        ),
        ("whole.ron", "(color: (1, 2, 3))"),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

/// `more`, lines of the file of `block`, the others plain.
fn load(block: &str, more: &str) -> Result<ResolvedAppearances, Vec<String>> {
    let of = |name: &str| {
        let more = if name == block { more } else { "" };
        format!("(\n    textures: all(\"plain\"),\n    {more}\n)")
    };
    let [clear, holes, whole] = ["clear", "holes", "whole"].map(of);
    let files = [
        ("clear.ron", clear.as_str()),
        ("holes.ron", holes.as_str()),
        ("whole.ron", whole.as_str()),
    ];
    load_engine_appearances(ENGINE_DIR, &registry(), &files, TEXTURES).map_err(
        |error| match error {
            LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
            other => panic!("expected content errors, got {other:?}"),
        },
    )
}

/// The two states of `mossholm:clear`, off then on.
fn states() -> [BlockId; 2] {
    let registry = registry();
    ["false", "true"].map(|lit| {
        registry
            .id_of(&format!("mossholm:clear[lit={lit}]"))
            .unwrap()
    })
}

/// Every state is drawn blended and none shows a face against another, unless its file asks for
/// them.
#[test]
fn a_translucent_block_closes_on_its_own_kind() {
    let [off, on] = states();
    let looks = load("clear", "translucent: true,").unwrap().blocks;
    for id in registry().ids() {
        assert_eq!(looks.is_translucent(id), [off, on].contains(&id), "{id:?}");
    }
    let joins = looks.joins(off).unwrap();
    assert!(joins.joins(off) && joins.joins(on) && !joins.inner_faces);
    let kept = "translucent: true, connect: (with: same_state),";
    let looks = load("clear", kept).unwrap().blocks;
    let joins = looks.joins(off).unwrap();
    assert!(looks.is_translucent(off));
    assert!(joins.joins(off) && !joins.joins(on) && joins.inner_faces);
    // Without it nothing is, nor joins.
    let looks = load("clear", "").unwrap().blocks;
    assert!(!looks.is_translucent(off) && looks.joins(off).is_none());
    assert!(!looks.is_translucent(BlockId(999)));
}

/// By state: a state seen whole keeps its face beside one seen through.
#[test]
fn a_state_may_be_translucent_alone() {
    let [off, on] = states();
    for (look, through) in [
        (
            "states: [(when: {\"lit\": true}, translucent: true)],",
            [false, true],
        ),
        (
            "translucent: true, states: [(when: {\"lit\": true}, translucent: false)],",
            [true, false],
        ),
    ] {
        let looks = load("clear", look).unwrap().blocks;
        assert_eq!([off, on].map(|id| looks.is_translucent(id)), through);
        for (id, other) in [(off, on), (on, off)] {
            let joins = looks.joins(id).unwrap();
            assert!(joins.joins(id) && !joins.joins(other) && !joins.inner_faces);
        }
    }
}

#[test]
fn a_block_that_cannot_be_seen_through_is_refused_with_its_line() {
    let file = |block: &str| format!("content/mossholm/assets/blocks/{block}.ron");
    for block in ["holes", "whole"] {
        let errors = load(block, "translucent: true,").unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].starts_with(&format!("{}:3: translucent: ", file(block)))
                && errors[0].contains("opaque: false"),
            "{errors:?}"
        );
    }
    let overlaid = "translucent: true, overlay: (texture: \"tint\", faces: [up]),";
    let errors = load("clear", overlaid).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with(&format!("{}:3: overlay: ", file("clear"))),
        "{errors:?}"
    );
}

/// A client reads the files before it knows the blocks: one that is opaque on the server it joins
/// is drawn so, or the world would show through it.
#[test]
fn a_block_opaque_on_the_server_stays_so() {
    let look = "(textures: all(\"plain\"), translucent: true)";
    let files = [
        ("clear.ron", look),
        ("holes.ron", look),
        ("whole.ron", look),
    ];
    let packs = parse_engine_appearances(ENGINE_DIR, &files, TEXTURES).unwrap();
    let registry = registry();
    let looks = packs.resolve(&registry).blocks;
    for id in registry.ids() {
        assert_eq!(looks.is_translucent(id), states().contains(&id), "{id:?}");
    }
}

/// The shipped pack's, whichever way it is loaded.
#[test]
fn the_shipped_translucent_blocks() {
    let registry = shipped_registry();
    let strict = load_appearances(&[game_looks()], &registry).expect("shipped looks load");
    let tolerant = parse_appearances(&[game_looks()])
        .expect("shipped looks parse")
        .resolve(&registry);
    assert_eq!(strict.blocks, tolerant.blocks);
    let translucent: Vec<&str> = registry
        .ids()
        .filter(|&id| strict.blocks.is_translucent(id))
        .map(|id| file_name_of(&registry, id))
        .collect();
    assert_eq!(
        translucent,
        ["mossholm_survival:ice", "mossholm_survival:slime_block"]
    );
}
