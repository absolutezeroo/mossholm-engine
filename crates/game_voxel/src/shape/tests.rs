//! Shapes (step B3-1a): boxes on the grid, shapes canonical, footprints, the flags' default.

use proptest::prelude::*;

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
    // Never wholly above the cell: that would be the cell above's collision (review of B3-1b).
    assert!(!bx([0, 16, 0], [16, 24, 16]).fits_collision());
    assert!(bx([0, 15, 0], [16, 24, 16]).fits_collision());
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

/// Every turn a state may take (B3-1b): the four quarter turns about the vertical, the two
/// laid axes, the two six-way faces up and down, each with and without the top-half flip.
fn every_turn() -> Vec<CellTurn> {
    let orientations = [
        CellTurn::IDENTITY,
        CellTurn::about_y(1),
        CellTurn::about_y(2),
        CellTurn::about_y(3),
        CellTurn::UP_TO_X,
        CellTurn::UP_TO_Z,
        CellTurn::FRONT_UP,
        CellTurn::FRONT_DOWN,
    ];
    orientations
        .iter()
        .flat_map(|&turn| [turn, CellTurn::FLIP_Y.then(turn)])
        .collect()
}

#[test]
fn each_orientation_sends_the_front_and_the_top_where_its_name_says() {
    use Face::*;
    // (turn, where the front goes, where the top goes).
    for (turn, front, top) in [
        (CellTurn::IDENTITY, NegZ, PosY),
        (CellTurn::about_y(1), NegX, PosY), // west
        (CellTurn::about_y(2), PosZ, PosY), // south
        (CellTurn::about_y(3), PosX, PosY), // east
        (CellTurn::UP_TO_X, NegZ, PosX),
        (CellTurn::UP_TO_Z, PosY, PosZ),
        (CellTurn::FRONT_UP, PosY, PosZ),
        (CellTurn::FRONT_DOWN, NegY, NegZ),
        (CellTurn::FLIP_Y, NegZ, NegY),
    ] {
        assert_eq!((turn.face(NegZ), turn.face(PosY)), (front, top), "{turn:?}");
    }
    assert_eq!(CellTurn::about_y(4), CellTurn::IDENTITY);
    // A west front: its right side (+X) faces north.
    assert_eq!(CellTurn::about_y(1).face(PosX), NegZ);
}

#[test]
fn turns_move_boxes_with_their_faces() {
    // A bottom slab laid on the x axis (local up along +X) covers the low x half; turned to
    // the east, a box at the front (low z) sits at high x.
    let slab = bx([0, 0, 0], [16, 8, 16]);
    assert_eq!(
        CellTurn::UP_TO_X.apply(slab),
        Some(bx([0, 0, 0], [8, 16, 16]))
    );
    let front = bx([0, 0, 0], [16, 16, 4]);
    assert_eq!(
        CellTurn::about_y(3).apply(front),
        Some(bx([12, 0, 0], [16, 16, 16]))
    );
    assert_eq!(
        CellTurn::FLIP_Y.apply(slab),
        Some(bx([0, 8, 0], [16, 16, 16]))
    );
    // A collision box rising past the cell keeps the vertical or does not turn.
    let post = bx([6, 0, 6], [10, 24, 10]);
    assert_eq!(CellTurn::about_y(1).apply(post), Some(post));
    for turn in [
        CellTurn::FLIP_Y,
        CellTurn::UP_TO_X,
        CellTurn::UP_TO_Z,
        CellTurn::FRONT_DOWN,
    ] {
        assert_eq!(turn.apply(post), None, "{turn:?}");
    }
}

#[test]
fn a_face_offers_what_its_boxes_cover() {
    let slab = Shape::collision(vec![bx([0, 0, 0], [16, 8, 16])]).unwrap();
    assert_eq!(slab.face_support(Face::NegY), FaceSupport::Full);
    assert_eq!(slab.face_support(Face::PosY), FaceSupport::None);
    // A side: rows 0 to 7 (y), every column (z).
    let mut half = [0; 16];
    half[..8].fill(0xFFFF);
    assert_eq!(
        slab.face_support(Face::NegX),
        FaceSupport::Footprint(Footprint(half))
    );
    // A post rising past its cell still covers its 4 x 4 centre on top; two halves that meet
    // make a full face.
    let post = Shape::collision(vec![bx([6, 0, 6], [10, 24, 10])]).unwrap();
    let mut centre = [0; 16];
    centre[6..10].fill(0b0000_0011_1100_0000);
    assert_eq!(
        post.face_support(Face::PosY),
        FaceSupport::Footprint(Footprint(centre))
    );
    let halves = Shape::collision(vec![
        bx([0, 0, 0], [8, 16, 16]),
        bx([8, 0, 0], [16, 16, 16]),
    ])
    .unwrap();
    assert_eq!(halves.face_support(Face::PosY), FaceSupport::Full);
    assert_eq!(Shape::EMPTY.face_support(Face::PosY), FaceSupport::None);
    assert_eq!(Shape::full().face_support(Face::NegZ), FaceSupport::Full);
}

fn any_box() -> impl Strategy<Value = Box16> {
    (
        0_u8..16,
        0_u8..16,
        0_u8..16,
        1_u8..=16,
        1_u8..=16,
        1_u8..=16,
    )
        .prop_map(|(x, y, z, w, h, d)| {
            bx(
                [x, y, z],
                [(x + w).min(16), (y + h).min(16), (z + d).min(16)],
            )
        })
}

proptest! {
    /// A composed turn equals its two turns one after the other, and turning keeps a box in
    /// its cell with its volume.
    #[test]
    fn composed_turns_apply_in_order(one in any_box(), a in 0..16_usize, b in 0..16_usize) {
        let turns = every_turn();
        let (a, b) = (turns[a], turns[b]);
        let step = a.apply(one).and_then(|turned| b.apply(turned));
        prop_assert_eq!(a.then(b).apply(one), step);
        let turned = step.unwrap();
        prop_assert!(turned.fits_cell());
        let volume = |cell: Box16| (0..3).map(|i| u32::from(cell.max[i] - cell.min[i])).product::<u32>();
        prop_assert_eq!(volume(turned), volume(one));
    }

    /// A box in finer units turns as the same box on the grid, and one out of its cell goes round
    /// the same middle.
    #[test]
    fn a_box_spreads_as_it_turns(one in any_box(), away in -40_i16..40, t in 0..16_usize) {
        let turn = every_turn()[t];
        let fine = |cell: Box16| [cell.min, cell.max].map(|c| c.map(|c| i16::from(c) * 16));
        let turned = turn.spread(fine(one), 256);
        prop_assert_eq!(turned, fine(turn.apply(one).unwrap()));
        let moved = fine(one).map(|[x, y, z]| [x + away, y, z]);
        let shift = |axis: usize| match turn.axes()[axis] {
            (0, false) => away,
            (0, true) => -away,
            _ => 0,
        };
        let expected = turned.map(|c| std::array::from_fn(|axis| c[axis] + shift(axis)));
        prop_assert_eq!(turn.spread(moved, 256), expected);
    }

    /// What a local face offers, the face it turns into offers in area: turning never gains
    /// nor loses support.
    #[test]
    fn a_turned_face_offers_the_same_area(one in any_box(), t in 0..16_usize) {
        let turn = every_turn()[t];
        let shape = Shape::selection(vec![one]).unwrap();
        let turned = shape.turned(turn).unwrap();
        let area = |support: FaceSupport| match support {
            FaceSupport::None => 0,
            FaceSupport::Full => 256,
            FaceSupport::Footprint(Footprint(rows)) => {
                rows.iter().map(|row| row.count_ones()).sum::<u32>()
            }
        };
        for face in Face::ALL {
            prop_assert_eq!(
                area(turned.face_support(turn.face(face))),
                area(shape.face_support(face)),
                "{:?}", face
            );
        }
    }
}

/// Step B3-2b: two halves make the full cube (its fast path); a gap or a box rising past the
/// cell does not.
#[test]
fn a_union_filling_the_cell_is_the_full_cube() {
    let low = Shape::collision(vec![bx([0, 0, 0], [16, 8, 16])]).unwrap();
    let high = Shape::collision(vec![bx([0, 8, 0], [16, 16, 16])]).unwrap();
    assert!(low.union(&high).unwrap().is_full());
    assert!(!low.covers_cell());
    let thin = Shape::collision(vec![bx([0, 9, 0], [16, 16, 16])]).unwrap();
    let gap = low.union(&thin).unwrap();
    assert!(!gap.is_full() && !gap.covers_cell());
    assert_eq!(gap.boxes().len(), 2);
    let post = Shape::collision(vec![bx([0, 8, 0], [16, 24, 16])]).unwrap();
    let tall = low.union(&post).unwrap();
    assert!(tall.covers_cell() && !tall.is_full(), "keeps its rise");
    let many: Vec<_> = (0..5).map(|x| bx([x, 0, 0], [x + 1, 1, 1])).collect();
    let more: Vec<_> = (5..9).map(|x| bx([x, 0, 0], [x + 1, 1, 1])).collect();
    assert_eq!(
        Shape::collision(many)
            .unwrap()
            .union(&Shape::collision(more).unwrap()),
        Err(ShapeError::TooManyBoxes)
    );
}

/// A box in a cell, in simulation units: a sixteenth is 256 of them, the cell's corner is
/// its block times 4096 (negative blocks included).
#[test]
fn a_box_is_placed_in_its_cell_exactly() {
    use crate::{Aabb, BlockPos, SubBlockPos};
    let slab_top = bx([0, 8, 0], [16, 16, 16]);
    assert_eq!(
        slab_top.aabb_in(BlockPos::new(-1, 2, 3)),
        Aabb {
            min: SubBlockPos::new(-4096, 2 * 4096 + 2048, 3 * 4096),
            max: SubBlockPos::new(0, 3 * 4096, 4 * 4096),
        }
    );
    assert_eq!(
        Box16::FULL.aabb_in(BlockPos::new(5, -7, 0)),
        Aabb::block(BlockPos::new(5, -7, 0))
    );
}

/// Step B3-5a: an offered support covers a need when it holds every square of it.
#[test]
fn a_support_covers_the_needs_inside_it() {
    let rows = |pattern: u16, from: usize, to: usize| {
        let mut rows = [0; 16];
        rows[from..to].fill(pattern);
        FaceSupport::Footprint(Footprint(rows))
    };
    let centre = rows(0x0180, 7, 9);
    let post = rows(0x03C0, 6, 10);
    for (offered, needed, covers) in [
        (FaceSupport::Full, FaceSupport::Full, true),
        (FaceSupport::Full, centre, true),
        (post, centre, true),
        (centre, post, false),
        (post, FaceSupport::Full, false),
        (FaceSupport::None, centre, false),
        (FaceSupport::None, FaceSupport::None, true),
        (rows(0xFF00, 0, 16), rows(0x00FF, 0, 16), false),
        // Overlapping without holding all of it: not covered.
        (rows(0x00F0, 0, 16), rows(0x0180, 0, 16), false),
    ] {
        assert_eq!(offered.covers(needed), covers, "{offered:?} {needed:?}");
    }
}

/// Volume of a box in cubic sixteenths.
fn volume(one: Box16) -> u32 {
    (0..3)
        .map(|axis| u32::from(one.max[axis] - one.min[axis]))
        .product()
}

proptest! {
    /// Step B3-6a: a box minus another is the parts of it outside the other, disjoint, and
    /// together with the common part they make the whole box.
    #[test]
    fn a_box_minus_another_keeps_exactly_what_lies_outside(one in any_box(), other in any_box()) {
        let parts = one.minus(other);
        let common = one.intersection(other);
        let kept: u32 = parts.iter().map(|&part| volume(part)).sum();
        prop_assert_eq!(kept + common.map_or(0, volume), volume(one));
        for (index, &part) in parts.iter().enumerate() {
            prop_assert!(part.intersection(other).is_none());
            prop_assert_eq!(part.intersection(one), Some(part));
            for &later in parts.get(index + 1..).unwrap_or_default() {
                prop_assert!(part.intersection(later).is_none());
            }
        }
    }

    /// Step B3-6a: a union's boxes never overlap, and it covers both shapes exactly.
    #[test]
    fn a_union_is_drawn_from_disjoint_boxes(a in any_box(), b in any_box()) {
        let (one, two) = (
            Shape::selection(vec![a]).unwrap(),
            Shape::selection(vec![b]).unwrap(),
        );
        let union = one.union(&two).unwrap();
        let boxes = union.boxes();
        let total: u32 = boxes.iter().map(|&one| volume(one)).sum();
        let expected = volume(a) + volume(b) - a.intersection(b).map_or(0, volume);
        if !union.is_full() {
            prop_assert_eq!(total, expected);
            for (index, &one) in boxes.iter().enumerate() {
                for &later in boxes.get(index + 1..).unwrap_or_default() {
                    prop_assert!(one.intersection(later).is_none());
                }
            }
        }
        let common = one.intersection(&two).unwrap();
        prop_assert_eq!(
            common.boxes().iter().map(|&one| volume(one)).sum::<u32>(),
            a.intersection(b).map_or(0, volume)
        );
    }
}

/// A collision box: its bottom inside the cell, its top up to [`MAX_COLLISION_TOP`].
fn any_collision_box() -> impl Strategy<Value = Box16> {
    (any_box(), 0_u8..=8).prop_map(|(one, rise)| {
        let mut one = one;
        if one.max[1] == GRID {
            one.max[1] += rise;
        }
        one
    })
}

proptest! {
    /// Review of B3-6a: a union of collision shapes is a valid collision shape, boxes rising
    /// past the cell included (a part cut from one could lie wholly above the cell).
    #[test]
    fn a_union_of_collision_shapes_stays_a_collision_shape(
        a in proptest::collection::vec(any_collision_box(), 1..4),
        b in proptest::collection::vec(any_collision_box(), 1..4),
    ) {
        let (one, two) = (Shape::collision(a).unwrap(), Shape::collision(b).unwrap());
        if let Ok(union) = one.union(&two) {
            prop_assert!(Shape::collision(union.boxes().to_vec()).is_ok(), "{union:?}");
        }
        if let Ok(common) = one.intersection(&two) {
            prop_assert!(Shape::collision(common.boxes().to_vec()).is_ok(), "{common:?}");
        }
    }
}
