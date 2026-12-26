//! The texture array on small textures of one shade, or a few: the images it holds, what each
//! number shows, the errors, and the mips.

mod glows;
mod mips;

use bevy::render::render_resource::{TextureFormat, TextureViewDimension};
use game_content::{
    appearance::MAX_LAYER_NUMBERS,
    texture_meta::{TextureAnimation, Tiling},
};

use super::*;

fn texture(file: &str, size: u32) -> DecodedTexture {
    let stem = file.rsplit('/').next().unwrap_or(file);
    DecodedTexture {
        name: stem.trim_end_matches(".png").into(),
        file: file.into(),
        width: size,
        height: size,
        rgba: vec![200; (size * size * 4) as usize],
    }
}

/// A tile of one shade, a strip of them.
fn strip_of(shades: &[u8]) -> DecodedTexture {
    DecodedTexture {
        name: "ns:tiles".into(),
        file: "tiles.png".into(),
        width: 32,
        height: 32 * shades.len() as u32,
        rgba: shades
            .iter()
            .flat_map(|&shade| [shade, shade, shade, 255].repeat(32 * 32))
            .collect(),
    }
}

/// A pack whose one texture has tiles, as the content gives it.
fn tiled_pack(tiling: Tiling) -> PackAppearances {
    let mut pack = PackAppearances::default();
    pack.textures = vec!["ns:tiles".into()];
    pack.tiled = vec![TiledTexture {
        layer: 1,
        first: tiling.method().map(|_| 2),
        tiling,
    }];
    pack
}

#[test]
fn wrong_sizes_are_all_reported_with_their_file() {
    let mut tall = texture("content/mossholm/assets/textures/blocks/tall.png", 32);
    tall.height = 64;
    let errors = BlockTextures::new(
        PackAppearances::default(),
        vec![
            texture("content/mossholm/assets/textures/blocks/stone.png", 32),
            texture("content/mossholm/assets/textures/blocks/big.png", 64),
            tall,
        ],
        Vec::new(),
    )
    .err()
    .unwrap();
    let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(
        shown,
        [
            "content/mossholm/assets/textures/blocks/big.png: a block texture must be 32×32 \
             pixels, found 64×64",
            "content/mossholm/assets/textures/blocks/tall.png: a block texture must be 32×32 \
             pixels, found 32×64",
        ]
    );
}

#[test]
fn the_image_is_an_array_with_the_missing_texture_first() {
    let textures = BlockTextures::new(
        PackAppearances::default(),
        vec![texture("stone.png", 32)],
        Vec::new(),
    )
    .unwrap();
    assert_eq!(textures.layer_count(), 2);
    let image = textures.to_image();
    let descriptor = &image.texture_descriptor;
    assert_eq!(descriptor.size.depth_or_array_layers, 2);
    assert_eq!(descriptor.mip_level_count, 6);
    assert_eq!(descriptor.format, TextureFormat::Rgba8UnormSrgb);
    let data = image.data.as_ref().unwrap();
    assert_eq!(data.len(), 2 * 4 * 1365);
    assert_eq!(
        data[..4],
        [255, 0, 255, 255],
        "layer 0 is the magenta check"
    );
    assert_eq!(
        data[4 * 1365..4 * 1365 + 4],
        [200; 4],
        "layer 1 is the texture"
    );
    // Even a lone layer is viewed as an array.
    let alone = BlockTextures::new(PackAppearances::default(), Vec::new(), Vec::new()).unwrap();
    let view = alone.to_image().texture_view_descriptor.unwrap();
    assert_eq!(view.dimension, Some(TextureViewDimension::D2Array));
}

/// Layers are found by texture name, from layer 1 (layer 0 is the missing texture).
#[test]
fn layers_are_found_by_name() {
    let textures = BlockTextures::new(
        PackAppearances::default(),
        vec![texture("stone.png", 32), texture("dirt.png", 32)],
        Vec::new(),
    )
    .unwrap();
    assert_eq!(textures.layer_of("stone"), Some(1));
    assert_eq!(textures.layer_of("dirt"), Some(2));
    assert_eq!(textures.layer_of("short_grass"), None);
    assert_eq!(textures.layer_count(), 3);
    assert_eq!(textures.layer_rgba(3), None);
}

/// A strip of three frames: the first is the texture's own layer, the others come after
/// every layer, and a replay number (after the layers too) shows the same images. A GPU
/// without room for them keeps the first frames.
#[test]
fn an_animated_textures_frames_follow_the_layers() {
    let mut belt = texture("belt.png", 32);
    belt.height = 96;
    belt.rgba = [10_u8, 20, 30]
        .iter()
        .flat_map(|&grey| [grey, grey, grey, 255].repeat(32 * 32))
        .collect();
    let mut pack = PackAppearances::default();
    pack.animations
        .insert("belt".to_owned(), TextureAnimation::default());
    pack.replays = [0, -1000]
        .map(|speed| Replay {
            layer: 1,
            speed,
            glows: true,
        })
        .into();
    let mut textures =
        BlockTextures::new(pack, vec![belt, texture("dirt.png", 32)], Vec::new()).unwrap();
    // As `assemble` does before the materials are made.
    let _ = std::mem::take(&mut textures.pack);
    assert_eq!(textures.layer_of("belt"), Some(1));
    assert_eq!(textures.layer_count(), 3);
    assert_eq!(textures.image_count(), 5);
    assert_eq!(textures.layer_rgba(1).unwrap()[..4], [10, 10, 10, 255]);

    let image = textures.to_image();
    assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 5);
    let data = image.data.unwrap();
    let texel = |layer: usize| data[layer * 4 * 1365];
    assert_eq!([1, 3, 4].map(texel), [10, 20, 30]);
    assert_eq!(data.len(), 5 * 4 * 1365);

    let table = textures.frame_table();
    let slots = u32::try_from(MAX_LAYER_NUMBERS).unwrap();
    assert_eq!(table.rows()[1], [1, slots, 3, 0]);
    assert_eq!(table.rows()[2], [2, 0, 0, 0]);
    assert_eq!(table.rows()[3], [1, 0, 0, 0], "a stopped replay");
    assert_eq!(table.rows()[4], [1, slots, 3, 0], "a backwards replay");
    let images: Vec<u32> = table.rows()[MAX_LAYER_NUMBERS..]
        .iter()
        .map(|slot| slot[0])
        .collect();
    assert_eq!(images, [1, 3, 4]);

    assert_eq!(textures.fit(4), Some("animated textures stay still"));
    let still = textures.to_image();
    assert_eq!(still.texture_descriptor.size.depth_or_array_layers, 3);
    assert_eq!(still.data.unwrap().len(), 3 * 4 * 1365);
    let table = textures.frame_table();
    assert_eq!(table.rows().len(), MAX_LAYER_NUMBERS);
    assert_eq!(table.rows()[1], [1, 0, 0, 0]);
    assert_eq!(table.rows()[4], [1, 0, 0, 0]);
}

#[test]
fn a_bad_strip_names_its_file() {
    let load = |width: u32, height: u32, animation: TextureAnimation| {
        let belt = DecodedTexture {
            name: "belt".into(),
            file: "belt.png".into(),
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        };
        let mut pack = PackAppearances::default();
        pack.animations.insert("belt".to_owned(), animation);
        BlockTextures::new(pack, vec![belt], Vec::new())
            .err()
            .unwrap()
    };
    for (width, height) in [(32, 48), (64, 64), (32, 0), (32, 32 * 257)] {
        assert_eq!(
            load(width, height, TextureAnimation::default()),
            [TextureError::NotAStrip {
                file: "belt.png".into(),
                width,
                height
            }]
        );
    }
    let order = game_content::texture_meta::FrameOrder::List(vec![2]);
    let errors = load(
        32,
        64,
        TextureAnimation {
            order,
            ..TextureAnimation::default()
        },
    );
    assert_eq!(
        errors[0].to_string(),
        "belt.png: its animation: the order names frame 2, and the image has 2 (numbered \
         from 0)"
    );
}

/// An overlaid layer takes the overlay's texels where it is opaque (alpha at least one
/// half), marked 255, and the base's elsewhere, marked 0.
#[test]
fn an_overlaid_layer_keeps_the_mask_in_alpha() {
    let base = [[100, 70, 40, 255]; 4].concat();
    let overlay = [
        [200, 200, 200, 255],
        [9, 9, 9, 0],
        [180, 180, 180, 128],
        [7, 7, 7, 127],
    ]
    .concat();
    assert_eq!(
        overlaid_layer(&base, &overlay),
        [
            [200, 200, 200, 255],
            [100, 70, 40, 0],
            [180, 180, 180, 255],
            [100, 70, 40, 0],
        ]
        .concat()
    );
}

/// Overlaid layers come after the textures, named `base+overlay`; a wrong size in either
/// of their textures is reported.
#[test]
fn overlaid_layers_follow_the_textures() {
    let overlaid = |base: &str, overlay: &str, size: u32| OverlaidTexture {
        base: texture(base, 32),
        overlay: texture(overlay, size),
    };
    let textures = BlockTextures::new(
        PackAppearances::default(),
        vec![texture("dirt.png", 32), texture("stone.png", 32)],
        vec![overlaid("dirt.png", "grass_side_overlay.png", 32)],
    )
    .unwrap();
    assert_eq!(textures.layer_of("dirt+grass_side_overlay"), Some(3));
    assert_eq!(textures.layer_count(), 4);
    let errors = BlockTextures::new(
        PackAppearances::default(),
        Vec::new(),
        vec![overlaid("dirt.png", "moss_overlay.png", 16)],
    )
    .err()
    .unwrap();
    assert_eq!(
        errors,
        [TextureError::WrongSize {
            file: "moss_overlay.png".into(),
            width: 16,
            height: 16,
        }]
    );
}
