use super::*;

const LOOK: fn() -> ShadingLook = ShadingLook::default;

/// A box from `min` to `max` about the middle of a cell, each side of one colour: red towards +X and -X,
/// green up and down, blue towards +Z and -Z.
fn boxed(min: Vec3, max: Vec3, alpha: AlphaMode, opacity: u8) -> Built {
    let mut faces = Faces::default();
    add(&mut faces, min, max);
    let texel = |at: usize| {
        let mut rgba = [0, 0, 0, opacity];
        rgba[at] = 255;
        rgba
    };
    Built {
        faces,
        width: 3,
        height: 1,
        rgba: [0, 1, 2].map(texel).concat(),
        alpha,
    }
}

fn add(faces: &mut Faces, min: Vec3, max: Vec3) {
    let (middle, half) = ((min + max) / 2.0, (max - min) / 2.0);
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let along = |axis: usize| {
                Vec3::from_array(std::array::from_fn(|i| f32::from(u8::from(i == axis))))
            };
            let (normal, u, v) = (
                along(axis) * side,
                along((axis + 1) % 3),
                along((axis + 2) % 3),
            );
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(a, b)| middle + (normal + u * a + v * b) * half);
            let read = Vec2::new((axis as f32 + 0.5) / 3.0, 0.5);
            faces.push(corners, [read; 4], normal);
        }
    }
}

fn cube(alpha: AlphaMode, opacity: u8) -> Built {
    boxed(Vec3::splat(-0.5), Vec3::splat(0.5), alpha, opacity)
}

fn drawn(block: &Built, place: IconPlace) -> Vec<[u8; 4]> {
    let image = draw(block, place, &LOOK()).unwrap();
    let data = image.data.unwrap();
    assert_eq!(data.len(), SIDE * SIDE * 4);
    data.as_chunks::<4>().0.to_vec()
}

/// The pixel at these shares of the image, from its upper left.
fn at(image: &[[u8; 4]], x: f32, y: f32) -> [u8; 4] {
    image[(y * SIDE as f32) as usize * SIDE + (x * SIDE as f32) as usize]
}

/// The bar showed a flat side: a block shows its top and two of its sides, each as bright as in the
/// world, and nothing in the corners of the slot.
#[test]
fn a_whole_block_shows_three_sides() {
    let image = drawn(&cube(AlphaMode::Opaque, 255), IconPlace::default());
    let shade = |share: f32| Srgba::from(LinearRgba::rgb(share, 0.0, 0.0)).to_u8_array()[0];
    let look = LOOK();
    let near = |pixel: [u8; 4], wanted: [u8; 3]| {
        let same = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
        assert!(pixel.iter().zip(&wanted).all(same), "{pixel:?} {wanted:?}");
        assert_eq!(pixel[3], 255);
    };
    near(at(&image, 0.5, 0.2), [0, shade(look.top), 0]);
    near(at(&image, 0.3, 0.6), [0, 0, shade(look.north_south)]);
    near(at(&image, 0.7, 0.6), [shade(look.east_west), 0, 0]);
    for (x, y) in [(0.01, 0.01), (0.99, 0.01), (0.01, 0.99), (0.99, 0.99)] {
        assert_eq!(at(&image, x, y)[3], 0);
    }
    // It fills its slot from top to bottom, and never leaves it.
    let row = |y: usize| image[y * SIDE..][..SIDE].iter().any(|pixel| pixel[3] > 0);
    assert!(row(1) && row(SIDE - 2));
}

/// The rim of what is drawn has no dark line: a pixel with nothing in it has the colour beside it.
#[test]
fn an_empty_pixel_has_the_colour_beside_it() {
    let image = drawn(&cube(AlphaMode::Opaque, 255), IconPlace::default());
    for pixel in 0..image.len() {
        let beside = pixel % SIDE > 0 && image[pixel - 1][3] == 255;
        if beside && image[pixel][3] == 0 {
            assert!(image[pixel][..3].iter().any(|&channel| channel > 100));
        }
    }
}

/// What is nearer hides what is behind, whichever is listed first.
#[test]
fn the_nearest_side_is_seen() {
    let front = (Vec3::new(-0.5, -0.5, 0.0), Vec3::splat(0.5));
    let back = (Vec3::splat(-0.5), Vec3::new(0.5, 0.0, 0.0));
    let both = |first: (Vec3, Vec3), second: (Vec3, Vec3)| {
        let mut block = boxed(first.0, first.1, AlphaMode::Opaque, 255);
        add(&mut block.faces, second.0, second.1);
        drawn(&block, IconPlace::default())
    };
    let differing = both(front, back)
        .iter()
        .zip(&both(back, front))
        .filter(|(a, b)| a != b)
        .count();
    // Where two boxes touch, a point of an edge may go to either.
    assert!(differing < SIDE, "{differing}");
}

/// A block seen through lets the slot be seen, and shows no side behind another.
#[test]
fn what_is_seen_through_stays_so() {
    let image = drawn(&cube(AlphaMode::Blend, 128), IconPlace::default());
    assert_eq!(at(&image, 0.5, 0.2)[3], 128);
    // A cut-out one is there or is not.
    let holes = drawn(&cube(AlphaMode::Mask(0.5), 100), IconPlace::default());
    assert!(holes.iter().all(|pixel| pixel[3] == 0));
}

/// A small block is drawn larger than it is, never as large as a whole one; one larger than its cell
/// stays in its slot.
#[test]
fn a_block_of_any_size_fits_its_slot() {
    let filled = |half: f32| {
        let block = boxed(
            Vec3::splat(-half),
            Vec3::splat(half),
            AlphaMode::Opaque,
            255,
        );
        let image = drawn(&block, IconPlace::default());
        image.iter().filter(|pixel| pixel[3] > 0).count()
    };
    let (small, whole, large) = (filled(0.1), filled(0.5), filled(1.0));
    let share = small as f32 / whole as f32;
    assert!((share - 0.09).abs() < 0.02, "{share}");
    assert!(whole.abs_diff(large) < SIDE / 2, "{whole} {large}");
}

/// Its file turns it, sizes it, or has it drawn flat; crossed sheets always are.
#[test]
fn a_file_says_how_it_is_drawn() {
    let block = cube(AlphaMode::Opaque, 255);
    let front = IconPlace {
        turn: Some([0.0; 3]),
        size: Some(0.5),
        ..IconPlace::default()
    };
    let image = drawn(&block, front);
    assert!(at(&image, 0.5, 0.5)[2] > 0 && at(&image, 0.5, 0.5)[0] == 0);
    assert_eq!([at(&image, 0.2, 0.5)[3], at(&image, 0.3, 0.5)[3]], [0, 255]);
    let flat = IconPlace {
        flat: true,
        ..IconPlace::default()
    };
    assert!(draw(&block, flat, &LOOK()).is_none());

    let mut sheets = cube(AlphaMode::Opaque, 255);
    sheets.faces = Faces::default();
    let slant = Vec3::new(1.0, 0.0, 1.0).normalize();
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(a, b)| Vec3::new(a, b, -a) / 2.0);
    sheets.faces.push(corners, [Vec2::splat(0.5); 4], slant);
    assert!(draw(&sheets, IconPlace::default(), &LOOK()).is_none());
}
