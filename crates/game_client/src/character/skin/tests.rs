use std::collections::BTreeMap;

use game_content::skins::{LayerPixels, Look, composite_texel};

use super::*;
use crate::content::{PlayerCharacter, default_content_dir, load_player_skins};

fn shipped() -> PlayerCharacter {
    load_player_skins(&default_content_dir(), "mossholm_survival", "player").unwrap()
}

/// The shipped default look and a few others: other layers in two categories, other colours on
/// every channel.
fn looks(skins: &PlayerCharacter) -> Vec<Look> {
    let def = &skins.def;
    let mut looks = vec![def.defaults.clone()];
    let mut other = def.defaults.clone();
    other.layers.insert("hair".into(), "hair/long".into());
    other.layers.insert("torso".into(), "torso/tunic".into());
    for (i, channel) in def.channels.iter().enumerate() {
        let entries = def.palettes[channel].len();
        other
            .colors
            .insert(channel.clone(), u8::try_from((i + 1) % entries).unwrap());
    }
    looks.push(other);
    let mut bare = def.defaults.clone();
    bare.layers.retain(|category, _| category == "base");
    looks.push(bare);
    looks
}

/// The data handed to the shader composites every texel of every look exactly as the
/// reference does: layer order, cut-out, channel rows, fixed rows, shade rounding.
#[test]
fn the_shader_data_composites_like_the_reference() {
    let skins = shipped();
    let def = &skins.def;
    let data = SkinData::build(def, "slim", &skins.images).unwrap();
    assert_eq!(data.layout, def.shapes["slim"].layout);
    assert_eq!(data.layer_ids.len(), def.layers.len());
    let (w, h) = data.layout;
    for look in looks(&skins) {
        let row = data.look_row(def, &look).unwrap();
        let ramps = def.look_ramps(&look).unwrap();
        let layers: Vec<LayerPixels<'_>> = def
            .look_layers(&look)
            .map(|id| {
                let image = &skins.images[id];
                LayerPixels {
                    width: image.width,
                    height: image.height,
                    rgba: &image.rgba,
                }
            })
            .collect();
        let mut covered = 0;
        for y in 0..h {
            for x in 0..w {
                let expected = composite_texel(&layers, &ramps, x, y);
                assert_eq!(
                    data.texel(&row, x, y),
                    expected,
                    "texel ({x}, {y}) of {look:?}"
                );
                covered += usize::from(expected.is_some());
            }
        }
        assert!(covered > 0);
    }
}

#[test]
fn a_look_row_lists_its_layers_in_draw_order_and_a_ramp_row_per_channel() {
    let skins = shipped();
    let def = &skins.def;
    let data = SkinData::build(def, "slim", &skins.images).unwrap();
    let row = data.look_row(def, &def.defaults).unwrap();
    let count = row[0] as usize;
    let ids: Vec<&str> = row[LAYERS_AT..LAYERS_AT + count]
        .iter()
        .map(|&i| data.layer_ids[i as usize].as_str())
        .collect();
    let expected: Vec<&str> = def.look_layers(&def.defaults).collect();
    assert_eq!(ids, expected);
    // Channel rows follow the palettes in channel order; fixed rows come after all of them.
    let mut base = 0;
    for (i, channel) in def.channels.iter().enumerate() {
        assert_eq!(
            row[ROWS_AT + i],
            base + u32::from(def.defaults.colors[channel])
        );
        base += def.palettes[channel].len() as u32;
    }
    assert_eq!(data.fixed_base, base);
    assert_eq!(data.ramps.len(), base as usize + def.fixed.len());
}

#[test]
fn an_invalid_look_or_shape_is_refused() {
    let skins = shipped();
    let def = &skins.def;
    let data = SkinData::build(def, "slim", &skins.images).unwrap();
    let mut look = def.defaults.clone();
    look.colors.insert("hair".into(), 200);
    assert_eq!(
        data.look_row(def, &look),
        Err(LookError::ColorOutOfRange {
            channel: "hair".into(),
            index: 200
        })
    );
    assert!(matches!(
        SkinData::build(def, "broad", &skins.images),
        Err(SkinError::UnknownShape(_))
    ));
    let mut missing = skins.images.clone();
    missing.remove("hair/long");
    assert!(matches!(
        SkinData::build(def, "slim", &missing),
        Err(SkinError::MissingImage(id)) if id == "hair/long"
    ));
    let mut small: BTreeMap<_, _> = skins.images.clone();
    small.get_mut("hair/long").unwrap().width = 1;
    assert!(matches!(
        SkinData::build(def, "slim", &small),
        Err(SkinError::WrongSize(_))
    ));
}

#[test]
fn a_texel_outside_the_layout_or_uncovered_is_cut_out() {
    let skins = shipped();
    let def = &skins.def;
    let data = SkinData::build(def, "slim", &skins.images).unwrap();
    let row = data.look_row(def, &def.defaults).unwrap();
    assert_eq!(data.texel(&row, data.layout.0, 0), None);
    let empty = [0; LOOK_WORDS];
    assert_eq!(
        data.texel(&empty, 0, 0),
        None,
        "a look of no layer covers nothing"
    );
}
