use std::collections::BTreeMap;

use game_content::skins::{LayerPixels, Look, SkinLayer, composite_texel, recode};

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

/// What packs add: a layer in a category and a channel of its own, and another palette for a channel of the
/// character's. The data composites them as the reference does.
#[test]
fn the_colours_packs_add_composite_like_the_reference() {
    let mut skins = shipped();
    let def = &mut skins.def;
    let grey = |level: u8| vec![format!("#{level:02x}{level:02x}{level:02x}"); RAMP_LEN];
    def.categories.push("mod:gloves".to_owned());
    def.channels.push("mod:glow".to_owned());
    def.palettes
        .insert("mod:glow".to_owned(), vec![grey(10), grey(20)]);
    def.palettes.insert("mod:hair".to_owned(), vec![grey(30)]);
    let layer = SkinLayer {
        category: "mod:gloves".to_owned(),
        shape: "slim".to_owned(),
        image: "gloves.png".to_owned(),
        codes: vec!["mod:glow".to_owned(), "hair".to_owned()],
    };
    let codes = def.layer_codes(&layer).unwrap();
    def.layers.insert("mod:gloves".to_owned(), layer);
    // The images of the character's own were decoded without the pack: their codes move too.
    for (id, image) in &mut skins.images {
        let own = def.layer_codes(&def.layers[id]).unwrap();
        recode(&own, &mut image.rgba);
    }
    let (w, h) = def.shapes["slim"].layout;
    let mut rgba = vec![0; usize::from(w) * usize::from(h) * 4];
    rgba[..8].copy_from_slice(&[255, 0, 0, 255, 255, 1, 0, 255]);
    recode(&codes, &mut rgba);
    let gloves = DecodedLayer {
        width: w,
        height: h,
        rgba,
    };
    skins.images.insert("mod:gloves".to_owned(), gloves);

    let def = &skins.def;
    let data = SkinData::build(def, "slim", &skins.images).unwrap();
    let mut look = def.defaults.clone();
    look.layers
        .insert("mod:gloves".to_owned(), "mod:gloves".to_owned());
    look.colors.insert("mod:glow".to_owned(), 1);
    look.colors.insert("mod:hair".to_owned(), 0);
    let row = data.look_row(def, &look).unwrap();
    assert_eq!(data.texel(&row, 0, 0), Some([20; 3]));
    assert_eq!(data.texel(&row, 1, 0), Some([30; 3]));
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
    for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
        let expected = composite_texel(&layers, &ramps, x, y);
        assert_eq!(data.texel(&row, x, y), expected, "texel ({x}, {y})");
    }
}
