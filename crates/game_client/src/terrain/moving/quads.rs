//! The faces of the moving parts in a chunk's mesh, or in a copy of blocks on their way: each
//! names its box and its corners, and the vertex shader does the rest, so they stay as they are
//! while the parts move.

use bevy::math::Vec3A;
use bevy::shape::{Aabb3d, BoundingVolume};
use game_voxel::{
    Face,
    appearance::{BlockAppearances, FaceFlags, MovingBox, MovingRender},
    mesher::{MovingCell, texture_axes},
    shape::face_axis,
};

use super::passages::LiveParts;
use crate::terrain::vertex::FLAGS_SHIFT;
use crate::terrain::vertex::part::{HeldBy, PartFace};

/// The faces of some moving parts, four vertices each.
#[derive(Default, Debug)]
pub struct PartQuads {
    pub vertices: Vec<[u32; 3]>,
    /// All they may ever cover, in blocks from the chunk's corner.
    pub bounds: Option<Aabb3d>,
}

/// The order of a face's corners in its two triangles, both counter-clockwise from its front.
pub const CORNER_ORDER: [u32; 6] = [0, 1, 2, 0, 2, 3];

impl PartQuads {
    /// The faces, drawn as `render`, of the moving parts of `cells`: those of `live` held by
    /// their slots.
    pub fn new(
        cells: &[MovingCell],
        render: MovingRender,
        live: &LiveParts,
        looks: &BlockAppearances,
    ) -> Self {
        let mut quads = Self::default();
        for cell in cells {
            for &number in looks.moving().of(cell.block) {
                let boxes = looks.moving().boxes();
                if let Some(one) = boxes
                    .get(usize::from(number))
                    .filter(|one| one.render == render)
                {
                    quads.push(cell, number, one, live, looks);
                }
            }
        }
        quads
    }

    fn push(
        &mut self,
        cell: &MovingCell,
        number: u16,
        one: &MovingBox,
        live: &LiveParts,
        looks: &BlockAppearances,
    ) {
        let slot = live.slot(cell.cell, cell.block, one.part);
        let held = slot.map_or(HeldBy::Pose { phase: cell.phase }, HeldBy::Slot);
        let shown = Face::ALL
            .into_iter()
            .filter(|&face| one.shown & 1 << face as u8 != 0 && has_area(one, face));
        for face in shown {
            let part = PartFace {
                cell: cell.cell,
                number,
                face,
                texture: one.faces[face as usize],
                tint: looks.moving_tint_number(number),
                light: cell.light,
                held,
            };
            self.vertices
                .extend(corners(face).map(|corner| part.pack(corner)));
        }
        let [x, y, z] = [cell.cell.x(), cell.cell.y(), cell.cell.z()].map(f32::from);
        let covered = Aabb3d::new(
            Vec3A::new(x, y, z) + Vec3A::splat(0.5),
            Vec3A::splat(f32::from(one.reach) / 16.0),
        );
        self.bounds = Some(self.bounds.map_or(covered, |bounds| bounds.merge(&covered)));
    }

    /// Their textures turned as they are, never by where their block is: it moves.
    pub fn without_random_turns(mut self) -> Self {
        for [_, flags, _] in &mut self.vertices {
            *flags &= !(u32::from(FaceFlags::RANDOM_ROTATION.0) << FLAGS_SHIFT);
        }
        self
    }
}

/// Whether `face` of `one` is more than a line: a flat box has two faces.
fn has_area(one: &MovingBox, face: Face) -> bool {
    let (along, _) = face_axis(face);
    (0..3)
        .filter(|&axis| axis != along)
        .all(|axis| one.max[axis] > one.min[axis])
}

/// The corners of `face`, each by the axes it is on the far side of, counter-clockwise from its
/// front, starting where its texture's lower left is.
fn corners(face: Face) -> [[bool; 3]; 4] {
    let (right, down) = texture_axes(face);
    [(false, true), (true, true), (true, false), (false, false)].map(|(to_right, to_bottom)| {
        let mut far = [false; 3];
        for (towards, is_there) in [(face, true), (right, to_right), (down, to_bottom)] {
            let (axis, positive) = face_axis(towards);
            far[axis] = positive == is_there;
        }
        far
    })
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;
    use game_voxel::{
        BlockId, LocalPos,
        appearance::{BlockAppearance, Ease, FaceTexture, MovingLooks, MovingState, Pose, Stance},
        shape::CellTurn,
    };

    use super::*;

    /// Each face is wound counter-clockwise from its front, which its two triangles cover whole.
    #[test]
    fn the_corners_of_a_face_turn_about_its_normal() {
        for face in Face::ALL {
            let at =
                corners(face).map(|far| Vec3::from_array(far.map(|far| f32::from(u8::from(far)))));
            let normal = Vec3::from_array(face.offset().map(|c| c as f32));
            for [a, b, c] in
                [[0, 1, 2], [3, 4, 5]].map(|of| of.map(|n: usize| at[CORNER_ORDER[n] as usize]))
            {
                let across = (b - a).cross(c - a);
                assert_eq!(across, normal, "{face:?}");
            }
            assert!(
                at.iter()
                    .all(|at| (at.dot(normal) > 0.5) == (normal.element_sum() > 0.0))
            );
        }
    }

    fn one(render: MovingRender, max: [i16; 3], shown: u8) -> MovingBox {
        MovingBox {
            min: [0; 3],
            max,
            painted: [0; 3],
            faces: [0, 1, 2, 3, 4, 5].map(|layer| FaceTexture {
                layer,
                flags: FaceFlags::RANDOM_ROTATION,
            }),
            tint: [255; 3],
            shown,
            render,
            part: 0,
            on: None,
            pose: 0,
            shaded: true,
            reach: 24,
        }
    }

    fn looks(boxes: Vec<MovingBox>) -> BlockAppearances {
        let pose = Pose {
            carried_by: None,
            pivot: [128; 3],
            stance: Stance::STILL,
            clips: Vec::new(),
            ease: Ease::default(),
            turn: CellTurn::IDENTITY,
            sixteenths: 0,
        };
        let state = MovingState {
            boxes,
            alone: false,
        };
        BlockAppearances::new(vec![BlockAppearance::MISSING; 2])
            .with_moving(MovingLooks::new(vec![pose], vec![None, Some(state)]))
    }

    fn cell() -> MovingCell {
        MovingCell {
            cell: LocalPos::new(1, 2, 31).unwrap(),
            block: BlockId(1),
            light: [0, 17, 34, 255],
            phase: 5,
        }
    }

    #[test]
    fn a_box_gives_its_shown_faces_to_its_bucket() {
        use MovingRender::{Cutout, Opaque, Translucent};
        let flat = [256, 256, 0];
        let looks = looks(vec![
            one(Opaque, [256; 3], 0b11_1111),
            one(Opaque, [256; 3], 0b00_1001),
            one(Cutout, flat, 0b11_1111),
        ]);
        let live = LiveParts::default();
        let faces = |render| {
            let quads = PartQuads::new(&[cell()], render, &live, &looks);
            let read = |words: &[u32; 3]| PartFace::unpack(*words).unwrap().0;
            quads
                .vertices
                .iter()
                .step_by(4)
                .map(read)
                .collect::<Vec<_>>()
        };
        assert_eq!(faces(Opaque).len(), 6 + 2);
        assert_eq!(faces(Opaque)[6].face, Face::NegX);
        assert_eq!(faces(Opaque)[6].texture.layer, 0);
        assert_eq!(faces(Opaque)[6].held, HeldBy::Pose { phase: 5 });
        // Flat: its front and its back.
        let sides: Vec<Face> = faces(Cutout).iter().map(|part| part.face).collect();
        assert_eq!(sides, [Face::NegZ, Face::PosZ]);
        assert!(faces(Translucent).is_empty());
        let quads = PartQuads::new(&[cell()], Cutout, &live, &looks);
        let bounds = quads.bounds.unwrap();
        assert_eq!(bounds.min, Vec3A::new(0.0, 1.0, 30.0));
        assert_eq!(bounds.max, Vec3A::new(3.0, 4.0, 33.0));
        let still = quads.without_random_turns();
        assert!(still.vertices.iter().all(|&words| {
            PartFace::unpack(words).unwrap().0.texture.flags == FaceFlags::default()
        }));
        assert!(PartQuads::new(&[], Opaque, &live, &looks).bounds.is_none());
    }
}
