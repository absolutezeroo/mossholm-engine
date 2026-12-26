//! A layer's pixels: they fit the layout and the encoding, and are composited texel by texel on
//! the look's ramps.

use super::{fixture, ramp};
use crate::ContentError;
use crate::skins::composite::shade_index;
use crate::skins::*;

/// RGBA8 texels of a 4 x 2 layer from (shade, channel, covered) triples.
fn image(texels: [(u8, u8, bool); 8]) -> Vec<u8> {
    texels
        .iter()
        .flat_map(|&(shade, channel, covered)| [shade, channel, 0, if covered { 255 } else { 0 }])
        .collect()
}

#[test]
fn layer_pixels_must_fit_the_layout_and_the_encoding() {
    let def = fixture();
    let good = image([
        (0, 0, true),
        (255, 2, true),
        (0, 0, false),
        (0, 9, false),
        (9, 1, true),
        (0, 0, false),
        (0, 0, false),
        (0, 0, false),
    ]);
    let px = |rgba: &[u8], w: u16, h: u16| {
        validate_layer_pixels(
            &def,
            "face/default",
            &LayerPixels {
                width: w,
                height: h,
                rgba,
            },
        )
    };
    assert!(
        px(&good, 4, 2).is_empty(),
        "an uncovered texel's channel is not checked"
    );

    assert_eq!(
        px(&good, 2, 4),
        [ContentError::OutOfRange {
            at: "layers.face/default.image".into(),
            expected: "the size of its shape's layout",
        }]
    );
    assert_eq!(
        px(&good[..28], 4, 2),
        [ContentError::OutOfRange {
            at: "layers.face/default.image".into(),
            expected: "4 bytes (RGBA8) per texel of the image",
        }]
    );

    let mut bad = good.clone();
    bad[4 * 5 + 3] = 128; // texel (1, 1): half covered
    bad[4 * 6 + 2] = 7; // texel (2, 1): blue used
    bad[4 * 7 + 3] = 128; // a second texel of the same rule is not reported again
    bad[4 + 1] = 3; // texel (1, 0): channel code past the 3 ramps
    assert_eq!(
        px(&bad, 4, 2),
        [
            ContentError::OutOfRange {
                at: "layers.face/default.image (1, 0)".into(),
                expected: "a channel code below the count of channels and fixed ramps, or of the layer's `codes`"
            },
            ContentError::OutOfRange {
                at: "layers.face/default.image (1, 1)".into(),
                expected: "alpha 0 or 255"
            },
            ContentError::OutOfRange {
                at: "layers.face/default.image (2, 1)".into(),
                expected: "blue 0 (reserved)"
            },
        ]
    );

    assert_eq!(
        validate_layer_pixels(
            &def,
            "face/sad",
            &LayerPixels {
                width: 4,
                height: 2,
                rgba: &good
            }
        ),
        [ContentError::UnknownName {
            at: "layers".into(),
            kind: "layer",
            name: "face/sad".into()
        },]
    );
}

#[test]
fn a_shade_byte_rounds_to_the_nearest_ramp_entry() {
    let picks: Vec<usize> = [0, 18, 19, 127, 128, 236, 237, 255].map(shade_index).into();
    assert_eq!(picks, [0, 0, 1, 3, 4, 6, 7, 7]);
}

#[test]
fn compositing_takes_the_top_covered_texel_on_its_ramp() {
    let def = fixture();
    let ramps = def.look_ramps(&def.defaults).unwrap();
    // skin palette entry 1, hair entry 0, then the fixed eye white: all the grey ramp here,
    // so give the skin a ramp of its own to see which one is read.
    let mut def2 = def.clone();
    def2.palettes.get_mut("skin").unwrap()[1] = ramp(&[
        "#ff0000", "#ff1010", "#ff2020", "#ff3030", "#ff4040", "#ff5050", "#ff6060", "#ff7070",
    ]);
    let ramps2 = def2.look_ramps(&def2.defaults).unwrap();
    assert_eq!(ramps.len(), 3);
    assert_eq!(
        ramps2[0][7],
        [0xff, 0x70, 0x70],
        "the look's palette entry 1 of skin"
    );

    let base = image([
        (255, 0, true),
        (0, 0, true),
        (128, 0, true),
        (0, 0, true),
        (0, 0, true),
        (0, 0, true),
        (0, 0, true),
        (0, 0, false),
    ]);
    let hair = image([
        (0, 1, false),
        (255, 1, true),
        (0, 1, false),
        (128, 2, true),
        (0, 0, false),
        (0, 0, false),
        (0, 0, false),
        (0, 0, false),
    ]);
    let layers = [
        LayerPixels {
            width: 4,
            height: 2,
            rgba: &base,
        },
        LayerPixels {
            width: 4,
            height: 2,
            rgba: &hair,
        },
    ];
    let at = |x, y| composite_texel(&layers, &ramps2, x, y);
    assert_eq!(
        at(0, 0),
        Some([0xff, 0x70, 0x70]),
        "hair uncovered: the base's skin, lightest"
    );
    assert_eq!(
        at(1, 0),
        Some([0x80, 0x80, 0x80]),
        "hair covers: its lightest grey"
    );
    assert_eq!(at(2, 0), Some([0xff, 0x40, 0x40]), "shade 128 is entry 4");
    assert_eq!(
        at(3, 0),
        Some([0x50, 0x50, 0x50]),
        "a fixed ramp drawn on top"
    );
    assert_eq!(at(3, 1), None, "no layer covers it: cut out");
    assert_eq!(at(4, 0), None, "outside the layout");
    assert_eq!(
        composite_texel(&layers, &ramps2[..1], 3, 0),
        Some([0xff, 0x00, 0x00]),
        "a channel without a ramp is skipped"
    );
}

#[test]
fn look_ramps_need_every_colour() {
    let def = fixture();
    let mut look = def.defaults.clone();
    look.colors.remove("hair");
    assert_eq!(def.look_ramps(&look), None);
    look.colors.insert("hair".into(), 5);
    assert_eq!(def.look_ramps(&look), None, "an entry past the palette");
}
