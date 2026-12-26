//! Animated textures in the appearance files (ADR 0022 stage C): the `.mossmeta` files beside
//! the images, and a block's `animation` (its speed, by state).

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use crate::texture_meta::AnimationError;
use game_voxel::Face;
use game_voxel::appearance::MISSING_TEXTURE_LAYER;

const TEXTURES: &[&str] = &["belt.png", "moss.png", "plain.png"];
const BELT: (&str, &str) = ("belt.mossmeta", "(animation: (frame_ms: 50))");

/// Air and `mossholm:belt`, which has a state `active`.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "belt.ron",
            r#"(color: (1, 2, 3), properties: {"active": bool}, default: {"active": "true"})"#,
        ),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

fn load(look: &str, meta: &[(&str, &str)]) -> Result<ResolvedAppearances, Vec<String>> {
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[("belt.ron", look)],
        texture_files: TEXTURES,
        texture_meta_files: meta,
        tags: &BTreeMap::new(),
    };
    load_appearances(&[looks], &registry()).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected content errors, got {other:?}"),
    })
}

/// The layer on top of `mossholm:belt` in each state of `active`: `[false, true]`.
fn tops(resolved: &ResolvedAppearances) -> [u16; 2] {
    let registry = registry();
    ["false", "true"].map(|active| {
        let id = registry
            .id_of(&format!("mossholm:belt[active={active}]"))
            .unwrap();
        resolved.blocks.get(id).face(Face::PosY).layer
    })
}

#[test]
fn a_block_without_a_speed_plays_the_textures_own_layer() {
    let resolved = load(r#"(textures: all("belt"))"#, &[BELT]).unwrap();
    assert_eq!(resolved.textures, ["mossholm:belt"]);
    assert_eq!(resolved.replays, []);
    assert_eq!(tops(&resolved), [1, 1]);
}

/// A state's speed gives it a layer of its own, after the textures; the texture's own speed
/// needs none.
#[test]
fn each_state_plays_at_its_speed() {
    let look = r#"(
        textures: top_bottom_side(top: "belt", bottom: "plain", side: "plain"),
        animation: (speed: 1, states: [(when: {"active": false}, speed: 0)]),
    )"#;
    let resolved = load(look, &[BELT]).unwrap();
    assert_eq!(
        resolved.replays,
        [Replay {
            layer: 1,
            speed: 0,
            glows: true
        }]
    );
    assert_eq!(tops(&resolved), [3, 1]);
    let id = registry().id_of("mossholm:belt[active=false]").unwrap();
    assert_eq!(resolved.blocks.get(id).face(Face::NegY).layer, 2);

    // The tolerant resolution of a client gives the same looks.
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[("belt.ron", look)],
        texture_files: TEXTURES,
        texture_meta_files: &[BELT],
        tags: &BTreeMap::new(),
    };
    let parsed = parse_appearances(&[looks]).unwrap();
    assert_eq!(parsed.resolve(&registry()).blocks, resolved.blocks);
    assert_eq!(parsed.replays, resolved.replays);
    let animated: Vec<&String> = parsed.animations.keys().collect();
    assert_eq!(animated, ["mossholm:belt"]);
}

/// The first condition that holds gives the speed; backwards is a speed too, and the block's
/// own speed serves the rest.
#[test]
fn the_first_condition_that_holds_wins() {
    let look = r#"(
        textures: all("belt"),
        animation: (speed: 0.5, states: [
            (when: {"active": [true]}, speed: -2),
            (when: {"active": [true, false]}, speed: 1),
        ]),
    )"#;
    let resolved = load(look, &[BELT]).unwrap();
    assert_eq!(
        resolved.replays,
        [
            Replay {
                layer: 1,
                speed: -2000,
                glows: true,
            },
            Replay {
                layer: 1,
                speed: 500,
                glows: true,
            },
        ]
    );
    assert_eq!(tops(&resolved), [1, 2]);
}

#[test]
fn what_is_wrong_is_named() {
    let at = "content/mossholm/assets/blocks/belt.ron:1:";
    let cases: [(&str, &[(&str, &str)], &str); 8] = [
        (
            r#"(textures: all("plain"), animation: (speed: 2))"#,
            &[BELT],
            "a texture of the block with a `.mossmeta` animation",
        ),
        (
            r#"(textures: all("belt"), animation: (speed: 9))"#,
            &[BELT],
            "speeds between -8 and 8",
        ),
        (
            r#"(textures: all("belt"), animation: (speed: NaN))"#,
            &[BELT],
            "speeds between -8 and 8",
        ),
        (
            r#"(textures: all("belt"), animation: (states: [(when: {}, speed: 0)]))"#,
            &[BELT],
            "a condition in each entry",
        ),
        (
            r#"(textures: all("belt"), animation: (states: [(when: {"lit": true}, speed: 0)]))"#,
            &[BELT],
            "a property of the block and values it has",
        ),
        (
            r#"(textures: all("belt"), animation: (states: [(when: {"active": 3}, speed: 0)]))"#,
            &[BELT],
            "a property of the block and values it has",
        ),
        (
            r#"(textures: all("belt"), overlay: (texture: "moss", faces: [north]))"#,
            &[BELT],
            "no animated texture under or in an overlay",
        ),
        (
            r#"(textures: all("plain"), overlay: (texture: "belt", faces: [north]))"#,
            &[BELT],
            "no animated texture under or in an overlay",
        ),
    ];
    for (look, meta, expected) in cases {
        let errors = load(look, meta).unwrap_err();
        assert_eq!(errors.len(), 1, "{look}: {errors:?}");
        assert!(
            errors[0].starts_with(at) && errors[0].contains(expected),
            "{look}: {errors:?}"
        );
    }
}

#[test]
fn a_bad_metadata_file_names_itself() {
    let folder = "content/mossholm/assets/textures/blocks";
    let look = r#"(textures: all("plain"))"#;
    assert_eq!(
        load(look, &[("belt.mossmeta", "(animation: (frame_ms: 5))")]).unwrap_err(),
        [format!(
            "{folder}/belt.mossmeta: {}",
            AnimationError::FrameTime(5)
        )]
    );
    assert_eq!(
        load(look, &[("ghost.mossmeta", "()")]).unwrap_err(),
        [format!(
            "{folder}/ghost.mossmeta: expected the PNG of the same name beside it"
        )]
    );
    let errors = load(look, &[("belt.mossmeta", "(animation: (fps: 5))")]).unwrap_err();
    assert!(
        errors[0].starts_with(&format!("{folder}/belt.mossmeta:1:")),
        "{errors:?}"
    );
    // Metadata without an animation is a still texture.
    let resolved = load(r#"(textures: all("belt"))"#, &[("belt.mossmeta", "()")]).unwrap();
    assert_ne!(tops(&resolved)[0], MISSING_TEXTURE_LAYER);
    assert_eq!(resolved.replays, []);
}
