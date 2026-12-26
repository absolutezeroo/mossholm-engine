//! The hit on a ramp: anywhere on its incline, on its sides under it, nowhere over it.

use game_voxel::{Face, shape::Shape};

use super::super::hit_on_selection;

#[test]
fn a_ramp_is_hit_on_its_incline_and_under_it() {
    // Rising to +X, from the ground to the top; then from half height, to −Z.
    let whole = Shape::rising(Face::PosX, 0, 16).unwrap();
    let upper = Shape::rising(Face::NegZ, 8, 16).unwrap();
    for (ramp, face, hit, expected) in [
        (&whole, Face::PosY, [64, 64, 128], true),
        (&whole, Face::PosY, [200, 200, 0], true),
        (&whole, Face::PosY, [255, 255, 255], true),
        (&whole, Face::PosY, [64, 128, 128], false),
        (&whole, Face::PosY, [200, 64, 128], false),
        // Its high side; its low one has nothing but its foot.
        (&whole, Face::PosX, [255, 200, 128], true),
        (&whole, Face::PosX, [128, 200, 128], false),
        (&whole, Face::NegX, [0, 128, 128], false),
        // A flank, under the incline and over it.
        (&whole, Face::PosZ, [200, 100, 255], true),
        (&whole, Face::PosZ, [64, 128, 255], false),
        (&whole, Face::NegY, [30, 0, 30], true),
        (&upper, Face::PosY, [128, 191, 128], true),
        (&upper, Face::PosY, [128, 128, 255], true),
        (&upper, Face::PosY, [128, 128, 0], false),
        (&upper, Face::PosZ, [128, 100, 255], true),
        (&upper, Face::PosZ, [128, 200, 255], false),
    ] {
        assert_eq!(
            hit_on_selection(ramp, face, hit),
            expected,
            "{ramp:?} {face:?} {hit:?}"
        );
    }
}
