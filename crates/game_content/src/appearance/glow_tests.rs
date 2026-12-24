//! Glows in the appearance files (step K5e, ADR 0022): the `<name>_glow.png` beside a texture,
//! its metadata, and a block's `glow` (in which states it is drawn).

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::Face;

const TEXTURES: &[&str] = &["lamp.png", "lamp_glow.png", "plain.png"];

/// Air and `mossholm:lamp`, which has a state `lit`.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "lamp.ron",
            r#"(color: (1, 2, 3), properties: {"lit": bool}, default: {"lit": "true"})"#,
        ),
    ];
    crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

fn load_with(
    look: &str,
    textures: &[&str],
    meta: &[(&str, &str)],
) -> Result<ResolvedAppearances, Vec<String>> {
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[("lamp.ron", look)],
        texture_files: textures,
        texture_meta_files: meta,
        tags: &BTreeMap::new(),
    };
    load_appearances(&[looks], &registry()).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected content errors, got {other:?}"),
    })
}

/// The number on top of `mossholm:lamp` in each state of `lit`: `[false, true]`.
fn tops(resolved: &ResolvedAppearances) -> [u16; 2] {
    let registry = registry();
    ["false", "true"].map(|lit| {
        let id = registry
            .id_of(&format!("mossholm:lamp[lit={lit}]"))
            .unwrap();
        resolved.blocks.get(id).face(Face::PosY).layer
    })
}

/// A glow is no texture of its own: it takes no layer, and no block may draw it alone.
#[test]
fn a_glow_belongs_to_its_texture() {
    let resolved = load_with(r#"(textures: all("lamp"))"#, TEXTURES, &[]).unwrap();
    assert_eq!(resolved.textures, ["mossholm:lamp"]);
    assert_eq!(resolved.replays, []);
    assert_eq!(tops(&resolved), [1, 1]);
    let errors = load_with(r#"(textures: all("lamp_glow"))"#, TEXTURES, &[]).unwrap_err();
    assert!(errors[0].contains("lamp_glow"), "{errors:?}");

    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[("lamp.ron", r#"(textures: all("lamp"))"#)],
        texture_files: TEXTURES,
        texture_meta_files: &[("lamp_glow.mossmeta", "(glow: (strength: 40, tinted: true))")],
        tags: &BTreeMap::new(),
    };
    let parsed = parse_appearances(&[looks]).unwrap();
    let glow = &parsed.glows["mossholm:lamp"];
    assert_eq!(glow.texture, "mossholm:lamp_glow");
    assert_eq!((glow.glow.strength, glow.glow.tinted), (40, true));
}

/// A state that does not glow has a number of its own, at the speed it plays.
#[test]
fn a_state_may_not_glow() {
    let off = r#"glow: (states: [(when: {"lit": false}, on: false)])"#;
    let look = format!(r#"(textures: all("lamp"), {off})"#);
    let resolved = load_with(&look, TEXTURES, &[]).unwrap();
    let replay = |speed, glows| Replay {
        layer: 1,
        speed,
        glows,
    };
    assert_eq!(resolved.replays, [replay(1000, false)]);
    assert_eq!(tops(&resolved), [2, 1]);

    // With an animated texture, both at once; every way a state may need has its number.
    let look = format!(
        r#"(textures: all("lamp"), {off}, animation: (states: [(when: {{"lit": false}}, speed: 0)]))"#
    );
    let animated = [("lamp.mossmeta", "(animation: ())")];
    let resolved = load_with(&look, TEXTURES, &animated).unwrap();
    assert_eq!(
        resolved.replays,
        [replay(0, false), replay(0, true), replay(1000, false)]
    );
    assert_eq!(tops(&resolved), [2, 1]);

    // A glow that plays over a still texture has nothing to play once it is off.
    let playing = [("lamp_glow.mossmeta", "(animation: ())")];
    let resolved = load_with(&look, TEXTURES, &playing).unwrap();
    assert_eq!(resolved.replays, [replay(0, true), replay(1000, false)]);
    assert_eq!(tops(&resolved), [3, 1]);
}

#[test]
fn what_cannot_glow_is_refused() {
    let lamp = r#"(textures: all("lamp"))"#;
    let off = r#"(textures: all("lamp"), glow: (on: false))"#;
    let cases: [(&str, &[&str], &[(&str, &str)], &str); 11] = [
        (
            lamp,
            &["lamp.png", "plain_glow.png"],
            &[],
            "the texture it is the glow of",
        ),
        (
            lamp,
            TEXTURES,
            &[("lamp.mossmeta", "(glow: ())")],
            "`glow` only beside",
        ),
        (
            lamp,
            TEXTURES,
            &[("lamp_glow.mossmeta", "(tiles: top)")],
            "no `tiles`",
        ),
        (
            lamp,
            TEXTURES,
            &[
                ("lamp.mossmeta", "(tiles: top)"),
                ("lamp_glow.mossmeta", "(animation: ())"),
            ],
            "follows them",
        ),
        (
            lamp,
            TEXTURES,
            &[("lamp_glow.mossmeta", "(glow: (strength: 101))")],
            "0 to 100",
        ),
        (
            off,
            &["lamp.png"],
            &[],
            "a `<name>_glow.png` beside its PNG",
        ),
        (
            off,
            TEXTURES,
            &[("lamp.mossmeta", "(tiles: top)")],
            "on a texture with tiles",
        ),
        (
            r#"(textures: all("lamp"), glow: (states: [(when: {}, on: false)]))"#,
            TEXTURES,
            &[],
            "a condition in each entry",
        ),
        (
            r#"(textures: all("lamp"), glow: (states: [(when: {"lot": true}, on: false)]))"#,
            TEXTURES,
            &[],
            "glow.states[0].when",
        ),
        (
            r#"(textures: all("lamp"), overlay: (texture: "plain", faces: [up]))"#,
            TEXTURES,
            &[],
            "no texture with a glow under or in an overlay",
        ),
        (
            r#"(textures: all("plain"), animation: (speed: 2))"#,
            TEXTURES,
            &[("lamp_glow.mossmeta", "(animation: ())")],
            "a texture of the block with a `.mossmeta` animation",
        ),
    ];
    for (look, textures, meta, part) in cases {
        let errors = load_with(look, textures, meta).unwrap_err();
        assert!(
            errors.iter().any(|error| error.contains(part)),
            "{part}: {errors:?}"
        );
    }
}
