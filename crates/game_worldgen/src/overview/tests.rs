use super::*;
use crate::tests::{generator, settings};

/// The picture is the land's: a pixel is under the sea exactly where the estimate is.
#[test]
fn a_pixel_shows_the_column_at_its_middle() {
    let generator = generator();
    let sea_level = settings().sea_level;
    let view = Overview {
        center: (300, -700),
        side: 32,
        scale: 40,
    };
    let pixels = view.draw(&generator);
    assert_eq!(pixels.len(), 32 * 32);
    let (mut land, mut sea) = (0, 0);
    for (i, [r, _, b]) in pixels.iter().enumerate() {
        let (px, pz) = (i as u32 % 32, i as u32 / 32);
        let surface = generator
            .estimate(view.world(300, px), view.world(-700, pz))
            .surface;
        if surface <= sea_level {
            sea += 1;
            assert!(b > r, "sea at ({px}, {pz})");
        } else if [*r, *b] != [COAST[0], COAST[2]] {
            land += 1;
            assert!(b <= r, "land at ({px}, {pz})");
        }
    }
    assert!(land > 50 && sea > 50, "{land} land, {sea} sea");
}

#[test]
fn a_picture_is_the_same_twice_and_changes_with_the_seed() {
    let (a, b) = (generator(), generator());
    let view = Overview::whole_world(16);
    assert_eq!(view.draw(&a), view.draw(&b));
    let other = {
        let registry = crate::tests::registry();
        WorldGenerator::new(43, &settings(), &registry).unwrap()
    };
    assert_ne!(view.draw(&a), view.draw(&other));
}

/// The whole world fits, whatever the side, and nothing overflows at the extremes.
#[test]
fn the_whole_world_is_covered() {
    for side in [1, 2, 7, 256, 384, 2048] {
        let view = Overview::whole_world(side);
        assert!(
            u64::from(view.side) * u64::from(view.scale) >= 65_536,
            "{side}"
        );
    }
    let far = Overview {
        center: (i32::MAX, i32::MIN),
        side: 4,
        scale: u32::MAX,
    };
    assert_eq!(far.world(i32::MAX, 3), i32::MAX);
    assert_eq!(far.world(i32::MIN, 0), i32::MIN);
}

#[test]
fn a_side_over_the_cap_draws_nothing() {
    let generator = generator();
    for side in [0, Overview::MAX_SIDE + 1, u32::MAX] {
        let view = Overview {
            center: (0, 0),
            side,
            scale: 1,
        };
        assert!(view.draw(&generator).is_empty());
    }
}

/// Only the first land beside the sea is the coast; flat ground is evenly lit.
#[test]
fn the_coast_is_the_land_that_touches_the_sea() {
    let pixels = shade(&[-5, 3, 3, -5, 3, 3, -5, 3, 3], 3, 8);
    assert_eq!([pixels[1], pixels[4], pixels[7]], [COAST; 3]);
    assert!(pixels[0] != COAST && pixels[2] != COAST);
    assert_eq!(pixels[2], pixels[5]);
}
