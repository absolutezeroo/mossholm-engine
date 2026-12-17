//! Shapes (step B3-1a): boxes on the grid, shapes canonical, footprints, the flags' default.

use super::*;

fn bx(min: [u8; 3], max: [u8; 3]) -> Box16 {
    Box16 { min, max }
}

#[test]
fn boxes_must_be_non_empty_and_inside_their_cell() {
    assert!(Box16::FULL.fits_cell());
    assert!(bx([0, 0, 0], [16, 8, 16]).fits_cell(), "a bottom slab");
    for bad in [
        bx([0, 0, 0], [0, 8, 16]),   // empty on x
        bx([4, 4, 4], [3, 8, 8]),    // min past max
        bx([0, 0, 0], [17, 8, 16]),  // leaves the cell on x
        bx([0, 0, 0], [16, 17, 16]), // leaves the cell on y
    ] {
        assert!(!bad.fits_cell(), "{bad:?}");
    }
    // A collision box may rise to 1.5 blocks, never past; a selection box may not.
    let fence = bx([6, 0, 6], [10, 24, 10]);
    assert!(fence.fits_collision() && !fence.fits_cell());
    assert!(!bx([6, 0, 6], [10, 25, 10]).fits_collision());
}

#[test]
fn shapes_are_canonical_and_capped() {
    let a = bx([0, 0, 0], [16, 8, 16]);
    let b = bx([0, 8, 8], [16, 16, 16]);
    // Order and duplicates do not matter: one shape, one table entry.
    assert_eq!(
        Shape::selection(vec![b, a, b]).unwrap(),
        Shape::selection(vec![a, b]).unwrap()
    );
    assert_eq!(
        Shape::selection(vec![Box16::FULL; MAX_BOXES_PER_SHAPE + 1]),
        Err(ShapeError::TooManyBoxes)
    );
    let tall = bx([0, 0, 0], [16, 24, 16]);
    assert!(Shape::collision(vec![tall]).is_ok());
    assert_eq!(Shape::selection(vec![tall]), Err(ShapeError::BadBox(tall)));
    assert!(Shape::full().is_full() && !Shape::EMPTY.is_full() && Shape::EMPTY.is_empty());
}

#[test]
fn a_footprint_covers_what_it_contains() {
    let bottom_half = Footprint([[u16::MAX; 8], [0; 8]].concat().try_into().unwrap());
    let centre = {
        let mut rows = [0; 16];
        rows[7] = 0b0000_0001_1000_0000;
        rows[8] = 0b0000_0001_1000_0000;
        Footprint(rows)
    };
    assert!(Footprint::FULL.covers(&bottom_half) && Footprint::FULL.covers(&centre));
    assert!(!bottom_half.covers(&Footprint::FULL));
    // Same area, different place: half a face does not cover the centre it misses.
    assert!(!bottom_half.covers(&centre));
    assert!(Footprint([0; 16]).is_empty());
}

#[test]
fn the_flags_default_is_todays_meaning() {
    let stone = StateShapes::of_flags(true, true, false);
    assert!(stone.collision.is_full() && stone.selection.is_full());
    assert_eq!(stone.support, [FaceSupport::Full; 6]);
    assert_eq!(stone.occludes, ALL_FACES);
    let flower = StateShapes::of_flags(false, false, false);
    assert!(flower.collision.is_empty() && flower.selection.is_full());
    assert_eq!(flower.support, [FaceSupport::None; 6]);
    assert_eq!(flower.occludes, 0);
    let air = StateShapes::of_flags(false, false, true);
    assert!(air.collision.is_empty() && air.selection.is_empty());
}
