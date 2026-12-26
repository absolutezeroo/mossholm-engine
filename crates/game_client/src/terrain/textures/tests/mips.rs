//! The mips: averaged in linear light, a cutout texture keeping its coverage, a blended one its
//! opacity, an overlaid one its colours whatever its mask.

use bevy::color::Srgba;
use game_content::texture_meta::{TextureAnimation, Tiling};

use super::tiled_pack;
use crate::terrain::textures::mips::{coverage_of, downsample};
use crate::terrain::textures::*;

#[test]
fn mips_average_in_linear_light() {
    // Black and white: the linear midpoint is sRGB 188, not the naive 128.
    let checker = [
        0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255,
    ];
    let chain = mip_chain(&checker, 2);
    assert_eq!(chain.len(), 4 * 4 + 4);
    assert_eq!(chain[16..], [188, 188, 188, 255]);
    // A uniform colour stays the same at every level.
    let grey = [90, 120, 150, 255].repeat(4);
    assert_eq!(mip_chain(&grey, 2)[16..], [90, 120, 150, 255]);
}

#[test]
fn transparent_texels_do_not_bleed_their_colour() {
    // Two invisible red texels and two opaque blue ones: blue at half coverage.
    let rgba = [255, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 255, 255];
    // The colour only: the alpha is the coverage rule's (stage D) to choose.
    assert_eq!(mip_chain(&rgba, 2)[16..19], [0, 0, 255]);
    // Fully transparent stays transparent black.
    assert_eq!(mip_chain(&[9, 9, 9, 0].repeat(4), 2)[16..], [0, 0, 0, 0]);
}

/// ADR 0022 stage D: a texture with holes keeps, in each mip, about the share of kept
/// texels its mip 0 has; a plain average would close them (here 70 % kept, which the
/// plain average turns into far more).
#[test]
fn a_cutout_textures_mips_keep_their_coverage() {
    // Holes in clumps, from a position hash: 30 % of the texels.
    let level0: Vec<u8> = (0..32_u32 * 32)
        .flat_map(|i| {
            let (x, y) = (i % 32 / 3, i / 32 / 3);
            let h = (x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77)) >> 7;
            let alpha = if h % 10 < 3 { 0 } else { 255 };
            [40, 140, 40, alpha]
        })
        .collect();
    let target = coverage_of(&level0);
    assert!((0.6..0.8).contains(&target), "{target}");
    let chain = mip_chain(&level0, 32);
    let mut at = 32 * 32 * 4;
    let mut plain = level0.clone();
    for size in [16_usize, 8, 4] {
        let level = &chain[at..at + size * size * 4];
        assert!(
            (coverage_of(level) - target).abs() < 0.12,
            "mip {size}: {} for {target}",
            coverage_of(level)
        );
        plain = downsample(&plain, (size * 2) as u32, true);
        at += size * size * 4;
    }
    // The plain average of the last level kept: holes closed.
    assert!(
        coverage_of(&plain) > target + 0.15,
        "{}",
        coverage_of(&plain)
    );
    // A texture without holes is unchanged by the rule.
    let opaque = [7, 7, 7, 255].repeat(32 * 32);
    assert_eq!(mip_chain(&opaque, 32)[32 * 32 * 4..][..4], [7, 7, 7, 255]);
}

/// A translucent texture is as opaque at every distance, on both sides of the cutoff (a
/// cutout's coverage rule brought 180 down to 128, and 100 to 0), its other frames and tiles
/// too; the same image drawn cutout keeps the coverage rule.
#[test]
fn a_blended_textures_mips_keep_its_opacity() {
    let strip = |opacity: u8, images: u32| DecodedTexture {
        name: "ns:tiles".into(),
        file: "tiles.png".into(),
        width: 32,
        height: 32 * images,
        rgba: [90, 120, 150, opacity].repeat((32 * 32 * images) as usize),
    };
    let mut animated = PackAppearances::default();
    animated
        .animations
        .insert("ns:tiles".to_owned(), TextureAnimation::default());
    for opacity in [100, 180] {
        for mut pack in [animated.clone(), tiled_pack(Tiling::Horizontal)] {
            let images = if pack.tiled.is_empty() { 3 } else { 4 };
            pack.blended.insert(1);
            let textures =
                BlockTextures::new(pack, vec![strip(opacity, images)], Vec::new()).unwrap();
            let data = textures.to_image().data.unwrap();
            // After the missing texture's six levels.
            let texels = data[4 * 1365..].as_chunks::<4>().0;
            assert_eq!(texels.len(), images as usize * 1365);
            assert!(
                texels.iter().all(|texel| *texel == [90, 120, 150, opacity]),
                "opacity {opacity}, {images} images"
            );
        }
    }
    let cutout =
        BlockTextures::new(PackAppearances::default(), vec![strip(180, 1)], Vec::new()).unwrap();
    assert_eq!(cutout.layers[1].alpha, Alpha::Coverage);
}

#[test]
fn a_32_pixel_texture_has_six_levels() {
    let chain = mip_chain(&[7; 32 * 32 * 4], 32);
    assert_eq!(chain.len(), 4 * (1024 + 256 + 64 + 16 + 4 + 1));
    assert_eq!(MIP_LEVELS, 6);
}

/// The base colour does not vanish from the mips where the mask is 0 (the coverage rule
/// would drop it), and the mask is averaged like a value.
#[test]
fn overlaid_mips_average_colours_and_mask_unweighted() {
    // Two grey overlay texels over two dirt texels (mask 0): grey 200 and dirt 100, 70, 40.
    let rgba = [
        [200, 200, 200, 255],
        [100, 70, 40, 0],
        [200, 200, 200, 255],
        [100, 70, 40, 0],
    ]
    .concat();
    let mips = mask_mip_chain(&rgba, 2);
    let linear = |byte: u8| Srgba::gamma_function(f32::from(byte) / 255.0);
    let expected = |a: u8, b: u8| {
        let mean = f32::midpoint(linear(a), linear(b));
        (Srgba::gamma_function_inverse(mean) * 255.0).round() as u8
    };
    assert_eq!(
        mips[16..],
        [
            expected(200, 100),
            expected(200, 70),
            expected(200, 40),
            128
        ]
    );
    // The coverage chain of the same texels would have lost the dirt entirely.
    assert_eq!(mip_chain(&rgba, 2)[16..19], [200, 200, 200]);
}
