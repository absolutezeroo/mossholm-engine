//! How the texture of each face of a block lies in the world.

use crate::Face;
use crate::shape::axis_face;

/// One face direction. The outward normal comes from `face`; `u × v = normal` so quads wind
/// counter-clockwise seen from outside (Bevy's front face; right-handed, Y up), and
/// `tex_u × tex_v = -normal` so the texture is not mirrored seen from outside (image `x`
/// right, image `y` down). Side faces have `tex_v` = down: textures stand upright.
pub(crate) struct FaceAxes {
    pub(crate) face: Face,
    pub(crate) u: [i32; 3],
    pub(crate) v: [i32; 3],
    pub(crate) tex_u: [i32; 3],
    pub(crate) tex_v: [i32; 3],
}

pub(crate) const FACES: [FaceAxes; 6] = [
    FaceAxes {
        face: Face::PosX,
        u: [0, 1, 0],
        v: [0, 0, 1],
        tex_u: [0, 0, -1],
        tex_v: [0, -1, 0],
    },
    FaceAxes {
        face: Face::NegX,
        u: [0, 0, 1],
        v: [0, 1, 0],
        tex_u: [0, 0, 1],
        tex_v: [0, -1, 0],
    },
    // Seen from above, image right is east (+X) and image top is north (-Z), as on a map.
    FaceAxes {
        face: Face::PosY,
        u: [0, 0, 1],
        v: [1, 0, 0],
        tex_u: [1, 0, 0],
        tex_v: [0, 0, 1],
    },
    FaceAxes {
        face: Face::NegY,
        u: [1, 0, 0],
        v: [0, 0, 1],
        tex_u: [1, 0, 0],
        tex_v: [0, 0, -1],
    },
    FaceAxes {
        face: Face::PosZ,
        u: [1, 0, 0],
        v: [0, 1, 0],
        tex_u: [1, 0, 0],
        tex_v: [0, -1, 0],
    },
    FaceAxes {
        face: Face::NegZ,
        u: [0, 1, 0],
        v: [1, 0, 0],
        tex_u: [-1, 0, 0],
        tex_v: [0, -1, 0],
    },
];

/// The directions of `face`'s texture in the world, as the faces they point to: (image right,
/// image down), as the mesher draws it (an oriented block's appearance turns its
/// faces' images with the same turn as its shapes, `game_content`'s `oriented`).
#[must_use]
pub fn texture_axes(face: Face) -> (Face, Face) {
    let axes = FACES
        .iter()
        .find(|axes| axes.face == face)
        .map_or(([1, 0, 0], [0, -1, 0]), |axes| (axes.tex_u, axes.tex_v));
    (direction_face(axes.0), direction_face(axes.1))
}

/// The face whose outward normal is the unit vector `direction`.
pub(crate) fn direction_face(direction: [i32; 3]) -> Face {
    let axis = direction.iter().position(|&c| c != 0).unwrap_or(0);
    axis_face(axis, direction.get(axis).is_some_and(|&c| c > 0))
}
