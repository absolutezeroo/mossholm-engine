mod definition;
mod dressed;
mod layers;
mod looks;
mod wardrobe;

use super::*;
use crate::ContentError;

/// Eight colours of one grey ramp, dark to light: enough for every ramp of the fixture.
const RAMP: &str =
    r##"["#101010", "#202020", "#303030", "#404040", "#505050", "#606060", "#707070", "#808080"]"##;

fn fixture_src() -> String {
    format!(
        r#"(
    bones: ["root", "body", "head"],
    secondary_bones: ["hair_tail"],
    attach_points: ["head_slot", "item_r"],
    shapes: {{"slim": (model: "assets/models/player/slim.glb", layout: (4, 2), overlays: ["hair_overlay"], body: {{"base": "base/default"}})}},
    channels: ["skin", "hair"],
    fixed: {{"eye_white": {RAMP}}},
    palettes: {{"skin": [{RAMP}, {RAMP}], "hair": [{RAMP}]}},
    categories: ["base", "face", "hair"],
    layers: {{
        "base/default": (category: "base", shape: "slim", image: "assets/skins/slim/base/default.png"),
        "face/default": (category: "face", shape: "slim", image: "assets/skins/slim/face/default.png"),
        "hair/short": (category: "hair", shape: "slim", image: "assets/skins/slim/hair/short.png"),
    }},
    parts: {{"hat/straw": (slot: "head", model: "assets/models/player/hat/straw.glb", attach: "head_slot", hides: ["hair_overlay", "hair"])}},
    defaults: (shape: "slim", layers: {{"base": "base/default", "hair": "hair/short"}}, colors: {{"skin": 1, "hair": 0}}),
)"#
    )
}

fn fixture() -> SkinsDef {
    load_skins("player.ron", &fixture_src()).unwrap()
}

/// The errors of the fixture after `edit`.
fn errors_after(edit: impl FnOnce(&mut SkinsDef)) -> Vec<ContentError> {
    let mut def = fixture();
    edit(&mut def);
    validate_skins(&def)
}

fn ramp(colors: &[&str]) -> Vec<String> {
    colors.iter().map(|c| (*c).to_owned()).collect()
}

fn grey_ramp() -> Vec<String> {
    fixture().fixed["eye_white"].clone()
}

#[test]
fn the_fixture_loads_and_names_its_parts() {
    let def = fixture();
    assert_eq!(def.shapes["slim"].layout, (4, 2));
    assert_eq!(def.ramp_count(), 3);
    assert_eq!(def.channel_code("skin"), Some(0));
    assert_eq!(def.channel_code("hair"), Some(1));
    assert_eq!(
        def.channel_code("eye_white"),
        Some(2),
        "fixed ramps follow the channels"
    );
    assert_eq!(def.channel_code("cloth_a"), None);
    let layers: Vec<_> = def.look_layers(&def.defaults).collect();
    assert_eq!(
        layers,
        ["base/default", "hair/short"],
        "draw order is category order"
    );
}

const PLAYER: &str =
    include_str!("../../../../content/mossholm_survival/player/characters/player.ron");

/// The shipped character (written by `tools/character_models/blocky.py`) loads, and every layer
/// image it names decodes to its shape's layout and passes `validate_layer_pixels`.
#[test]
fn the_shipped_player_and_its_layers_validate() {
    let def = load_skins("player.ron", PLAYER).unwrap();
    assert!(def.look_ramps(&def.defaults).is_some());
    let pack =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/mossholm_survival");
    for (id, layer) in &def.layers {
        let img = image::open(pack.join(&layer.image))
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .into_rgba8();
        let (w, h) = img.dimensions();
        let pixels = LayerPixels {
            width: u16::try_from(w).unwrap(),
            height: u16::try_from(h).unwrap(),
            rgba: img.as_raw(),
        };
        assert_eq!(validate_layer_pixels(&def, id, &pixels), [], "{id}");
        assert!(img.pixels().any(|p| p[3] == 255), "{id} covers nothing");
    }
}
