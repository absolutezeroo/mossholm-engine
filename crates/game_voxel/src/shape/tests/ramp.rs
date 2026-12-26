//! A ramp: what it accepts, what it offers its neighbours, how it turns, and its byte.

use proptest::prelude::*;

use crate::shape::*;
use crate::spatial::raycast::Face;

fn any_ramp() -> impl Strategy<Value = Shape> {
    (0..4_usize, 0..16_u8, 1..=16_u8)
        .prop_filter("a ramp rises", |(_, from, to)| from < to)
        .prop_map(|(side, from, to)| Shape::rising(CONNECTION_FACES[side], from, to).unwrap())
}

#[test]
fn a_ramp_rises_to_a_side_within_its_cell() {
    for (toward, from, to) in [
        (Face::PosY, 0, 16),
        (Face::NegY, 0, 16),
        (Face::NegZ, 8, 8),
        (Face::NegZ, 9, 8),
        (Face::NegZ, 0, 0),
        (Face::NegZ, 0, 17),
    ] {
        assert_eq!(
            Shape::rising(toward, from, to),
            Err(ShapeError::BadRamp { from, to }),
            "{toward:?} from {from} to {to}"
        );
    }
}

/// The highest one fills its box, but is neither full nor a cover.
#[test]
fn a_ramp_is_never_a_full_cell() {
    let ramp = Shape::rising(Face::PosX, 0, 16).unwrap();
    assert_eq!(ramp.boxes(), Shape::full().boxes());
    assert!(!ramp.is_full());
    assert!(!ramp.covers_cell());
    assert_ne!(ramp, Shape::full());
}

#[test]
fn a_ramp_is_put_together_with_nothing() {
    let ramp = Shape::rising(Face::PosX, 0, 16).unwrap();
    for (one, other) in [(&ramp, &Shape::full()), (&Shape::full(), &ramp)] {
        assert_eq!(one.union(other), Err(ShapeError::RampAlone));
        assert_eq!(one.intersection(other), Err(ShapeError::RampAlone));
    }
}

/// Its bottom and its high side are whole, its top holds nothing, its flanks hold what is under
/// the incline.
#[test]
fn a_ramp_supports_what_is_under_its_incline() {
    let ramp = Shape::rising(Face::PosX, 0, 16).unwrap();
    assert_eq!(ramp.face_support(Face::NegY), FaceSupport::Full);
    assert_eq!(ramp.face_support(Face::PosX), FaceSupport::Full);
    assert_eq!(ramp.face_support(Face::PosY), FaceSupport::None);
    assert_eq!(ramp.face_support(Face::NegX), FaceSupport::None);
    for flank in [Face::NegZ, Face::PosZ] {
        let FaceSupport::Footprint(Footprint(rows)) = ramp.face_support(flank) else {
            panic!("{flank:?} is not partly covered");
        };
        // The lowest row is under the incline from the second column on, the top one nowhere.
        assert_eq!(rows[0], 0xfffe, "{flank:?}");
        assert_eq!(rows[15], 0, "{flank:?}");
    }
}

#[test]
fn a_ramp_turns_about_the_vertical_only() {
    let ramp = Shape::rising(Face::PosZ, 4, 12).unwrap();
    for quarters in 0..4 {
        let turn = CellTurn::about_y(quarters);
        let turned = ramp.turned(turn).unwrap().ramp().unwrap();
        assert_eq!(turned.toward(), turn.face(Face::PosZ));
        assert_eq!(turned.heights(), (4, 12));
    }
}

proptest! {
    /// Its byte and its box say all of it.
    #[test]
    fn a_ramp_comes_back_from_its_byte(ramp in any_ramp()) {
        let boxes = Shape::collision(ramp.boxes().to_vec()).unwrap();
        prop_assert_eq!(boxes.ramp_code(), 0);
        prop_assert_eq!(boxes.cut(ramp.ramp_code()).unwrap(), ramp);
    }

    /// No byte makes a shape that `rising` refuses, whatever the box it comes with.
    #[test]
    fn any_byte_is_a_ramp_or_refused(code in any::<u8>(), top in 1..=16_u8, side in 1..=16_u8) {
        let boxes = Shape::collision(vec![Box16 { min: [0; 3], max: [side, top, 16] }]).unwrap();
        if let Ok(shape) = boxes.clone().cut(code)
            && let Some(ramp) = shape.ramp()
        {
            let (from, to) = ramp.heights();
            prop_assert_eq!(side, 16);
            prop_assert_eq!(Shape::rising(ramp.toward(), from, to), Ok(shape));
        }
    }
}
