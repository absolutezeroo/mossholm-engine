//! The glows and the tiles: which image each layer number shows, with which glow, and what is
//! given up when the array is too small.

use game_content::texture_meta::{TextureAnimation, Tiling};
use game_voxel::tiles::JoinedSides;

use super::{strip_of, tiled_pack};
use crate::block_textures::animation::FrameTable;
use crate::block_textures::*;

/// Each tile's number shows its image, after the layers'; where the array cannot hold them,
/// every number shows the first.
#[test]
fn a_tile_number_shows_its_image() {
    let mut textures = BlockTextures::new(
        tiled_pack(Tiling::Horizontal),
        vec![strip_of(&[10, 20, 30, 40])],
        Vec::new(),
    )
    .unwrap();
    assert_eq!((textures.layer_count(), textures.image_count()), (2, 5));
    let shown = |table: &FrameTable| [1, 2, 3, 4, 5].map(|number: usize| table.rows()[number][0]);
    assert_eq!(shown(&textures.frame_table()), [1, 1, 2, 3, 4]);
    let image = textures.to_image();
    let size = image.data.as_ref().unwrap().len() / 5;
    let shade = |layer: usize| image.data.as_ref().unwrap()[layer * size];
    assert_eq!([1, 2, 3, 4].map(shade), [10, 20, 30, 40]);
    assert!(textures.fit(2).is_some());
    assert_eq!(shown(&textures.frame_table()), [1, 1, 1, 1, 1]);
}

/// A card with too few array layers loses the movements first, then the glows, and the tiles
/// last. Failed before: all went at once, and the log named the animations only.
#[test]
fn a_small_array_keeps_the_tiles_longest() {
    let mut belt = strip_of(&[10, 11]);
    belt.name = "ns:belt".into();
    let mut glow = strip_of(&[200]);
    glow.name = "ns:glow".into();
    let mut pack = glowing_pack(100, None);
    for one in pack.glows.values_mut() {
        one.texture = "ns:glow".into();
    }
    pack.animations
        .insert("ns:belt".into(), TextureAnimation::default());
    pack.tiled = tiled_pack(Tiling::Horizontal).tiled;
    pack.tiled[0].layer = 2;
    pack.tiled[0].first = Some(4);
    let mut textures = BlockTextures::new(
        pack,
        vec![belt, strip_of(&[20, 21, 22, 23]), lamp(&[30])],
        Vec::new(),
    )
    .unwrap()
    .with_glows(vec![glow])
    .unwrap();
    // Four layers, a frame, three tiles and a glow.
    assert_eq!((textures.layer_count(), textures.image_count()), (4, 9));
    assert_eq!(textures.fit(9), None);
    let seen = |textures: &BlockTextures| {
        let table = textures.frame_table();
        let plays = table.rows()[1][2] != 0;
        let glows = table.rows()[3][0] >> 16 != 0;
        let last_tile = table.rows()[7][0];
        let layers = textures.to_image().texture_descriptor.size;
        (plays, glows, last_tile, layers.depth_or_array_layers)
    };
    assert_eq!(seen(&textures), (true, true, 7, 9));

    assert_eq!(textures.fit(8), Some("animated textures stay still"));
    assert_eq!(seen(&textures), (false, true, 6, 8));

    let said = textures.fit(7).unwrap();
    assert!(said.contains("nothing glows"), "{said}");
    assert_eq!(seen(&textures), (false, false, 6, 7));

    let said = textures.fit(6).unwrap();
    assert!(said.contains("one tile"), "{said}");
    assert_eq!(seen(&textures), (false, false, 2, 4));
}

/// A pack of one texture, `ns:lamp`, whose glow is `ns:tiles`.
fn glowing_pack(strength: u8, animation: Option<TextureAnimation>) -> PackAppearances {
    let mut pack = PackAppearances::default();
    pack.textures = vec!["ns:lamp".into()];
    pack.glows.insert(
        "ns:lamp".into(),
        GlowTexture {
            texture: "ns:tiles".into(),
            glow: game_content::texture_meta::Glow {
                strength,
                tinted: true,
            },
            animation,
        },
    );
    pack
}

/// `strip_of(shades)` as the image of `ns:lamp`.
fn lamp(shades: &[u8]) -> DecodedTexture {
    DecodedTexture {
        name: "ns:lamp".into(),
        ..strip_of(shades)
    }
}

/// The images and glows, tinted ones only, in rows of the table.
fn words(rows: &[[u32; 4]]) -> Vec<(u32, u32)> {
    let word = |row: &[u32; 4]| {
        assert_eq!(row[0] >> 31, u32::from(row[0] >> 16 != 0), "tinted");
        (row[0] & 0xffff, row[0] >> 16 & 0x7fff)
    };
    rows.iter().map(word).collect()
}

/// A glow is an image after every other, its strength in its alpha, shown beside its
/// texture's; a number without it shows the texture alone.
#[test]
fn a_glow_is_drawn_with_its_texture() {
    let mut pack = glowing_pack(50, None);
    pack.replays = vec![Replay {
        layer: 1,
        speed: 1000,
        glows: false,
    }];
    let mut textures = BlockTextures::new(pack, vec![lamp(&[10])], Vec::new())
        .unwrap()
        .with_glows(vec![strip_of(&[200])])
        .unwrap();
    assert_eq!((textures.layer_count(), textures.image_count()), (2, 3));
    let table = textures.frame_table();
    assert_eq!(words(&table.rows()[..3]), [(0, 0), (1, 2), (1, 0)]);
    let data = textures.to_image().data.unwrap();
    assert_eq!(data[2 * data.len() / 3..][..4], [200, 200, 200, 127]);
    assert!(textures.fit(2).is_some());
    let still = textures.frame_table();
    assert_eq!(words(&still.rows()[..3]), [(0, 0), (1, 0), (1, 0)]);
}

/// The frames of a glow play over a still texture; those of an animated texture follow its
/// own, and a single one serves them all.
#[test]
fn a_glow_plays_with_its_texture_or_over_it() {
    let slots = |textures: &BlockTextures| {
        let table = textures.frame_table();
        let [_, first, count, _] = table.rows()[1];
        words(&table.rows()[first as usize..][..count as usize])
    };
    let own = glowing_pack(100, Some(TextureAnimation::default()));
    let over = BlockTextures::new(own, vec![lamp(&[10])], Vec::new())
        .unwrap()
        .with_glows(vec![strip_of(&[1, 2, 3])])
        .unwrap();
    assert_eq!(slots(&over), [(1, 2), (1, 3), (1, 4)]);

    let played = |glow: &[u8]| {
        let mut pack = glowing_pack(100, None);
        pack.animations
            .insert("ns:lamp".into(), TextureAnimation::default());
        BlockTextures::new(pack, vec![lamp(&[10, 20])], Vec::new())
            .unwrap()
            .with_glows(vec![strip_of(glow)])
    };
    assert_eq!(slots(&played(&[1, 2]).unwrap()), [(1, 3), (2, 4)]);
    assert_eq!(slots(&played(&[1]).unwrap()), [(1, 3), (2, 3)]);
    let errors = played(&[1, 2, 3]).err().unwrap();
    assert!(errors[0].to_string().contains("tiles.png"), "{errors:?}");
}

/// Each tile has the glow of its own number.
#[test]
fn a_glow_has_the_tiles_of_its_texture() {
    let mut pack = glowing_pack(100, None);
    pack.tiled = tiled_pack(Tiling::Top).tiled;
    let textures = BlockTextures::new(pack, vec![lamp(&[10, 20])], Vec::new())
        .unwrap()
        .with_glows(vec![strip_of(&[1, 2])])
        .unwrap();
    let table = textures.frame_table();
    assert_eq!(words(&table.rows()[2..4]), [(1, 3), (2, 4)]);
}

/// A tile drawn at random has as many slots as its weight.
#[test]
fn weights_repeat_their_tile() {
    let tiling = Tiling::Random {
        weights: vec![2, 0, 1],
    };
    let textures =
        BlockTextures::new(tiled_pack(tiling), vec![strip_of(&[1, 2, 3])], Vec::new()).unwrap();
    let table = textures.frame_table();
    let first = table.rows()[1][1] as usize;
    let slots: Vec<u32> = table.rows()[first..].iter().map(|row| row[0]).collect();
    assert_eq!(slots, [1, 1, 3]);
}

/// Every quarter of a composed tile comes from the image whose quarter joins alike.
#[test]
fn a_compact_texture_makes_the_47_tiles() {
    let shades = [10, 20, 30, 40, 50];
    let (_, first, others) = tiles_of(strip_of(&shades), &Tiling::Compact).unwrap();
    assert_eq!(others.len(), 46);
    // Upper left, upper right, lower left, lower right.
    let quarters =
        |tile: &[u8]| [(8, 8), (24, 8), (8, 24), (24, 24)].map(|(x, y)| tile[(y * 32 + x) * 4]);
    assert_eq!(quarters(&first), [10; 4], "alone");
    let tile = |sides: u8| {
        let number = game_voxel::tiles::TileMethod::Full.tile(JoinedSides(sides));
        quarters(&others[usize::from(number) - 1])
    };
    let (up, right) = (JoinedSides::UP, JoinedSides::RIGHT);
    assert_eq!(tile(u8::MAX), [20; 4], "joined everywhere");
    assert_eq!(tile(up), [30, 30, 10, 10]);
    assert_eq!(tile(right), [10, 40, 10, 40]);
    assert_eq!(tile(up | right), [30, 50, 10, 40], "a corner's mark");
    assert_eq!(tile(up | right | JoinedSides::UP_RIGHT), [30, 20, 10, 40]);
}

#[test]
fn a_strip_holds_as_many_images_as_tiles() {
    let error = tiles_of(strip_of(&[1, 2, 3]), &Tiling::Vertical).unwrap_err();
    assert_eq!(
        error.to_string(),
        "tiles.png: a block texture with 4 tiles is a column of as many images of 32×32 \
         pixels, found 32×96"
    );
}

/// Every number that shows a texture whose holes close from afar says so, whatever it shows: the
/// texture's own, a replay's and its tiles'; the other textures' do not.
#[test]
fn every_number_of_a_filled_texture_says_so() {
    use crate::block_textures::animation::HOLES;
    let mut pack = glowing_pack(100, None);
    pack.tiled = tiled_pack(Tiling::Horizontal).tiled;
    pack.tiled[0].layer = 2;
    pack.tiled[0].first = Some(4);
    pack.replays = vec![Replay {
        layer: 1,
        speed: 1000,
        glows: false,
    }];
    let images = || vec![lamp(&[30]), strip_of(&[20, 21, 22, 23])];
    let told = |filled: u16| {
        let mut pack = pack.clone();
        pack.filled.insert(filled);
        let table = BlockTextures::new(pack, images(), Vec::new())
            .unwrap()
            .frame_table();
        (0..9)
            .filter(|&number: &usize| table.rows()[number][2] & HOLES != 0)
            .collect::<Vec<_>>()
    };
    assert_eq!(told(1), [1, 3], "itself and its replay");
    assert_eq!(told(2), [2, 4, 5, 6, 7], "itself and its tiles");
}
