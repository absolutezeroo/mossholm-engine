//! Reads the shape tables of a snapshot, and each type's shapes out of them, within their bounds.

use game_voxel::{
    Face,
    registry::{SUPPORT_FULL, SUPPORT_NONE, ShapeSet},
    shape::{
        Box16, CornerShapes, FaceSupport, Footprint, MAX_BOXES_PER_SHAPE, Need, Shape, ShapeError,
        StateShapes,
    },
};

use super::SnapshotError;
use super::decode::Reader;

/// The shape tables as read, before the registry rebuilds its own (its re-encoding must then
/// give back these exact bytes).
pub(super) struct ReadTables {
    /// Each with its ramp's byte (`Shape::cut`).
    shapes: Vec<(Vec<Box16>, u8)>,
    footprints: Vec<Footprint>,
    sets: Vec<ShapeSet>,
}

impl ReadTables {
    /// The shapes set `index` names, each checked for its role (a collision box may rise
    /// higher than a selection box).
    pub(super) fn state_shapes(&self, index: u16) -> Result<StateShapes, SnapshotError> {
        let set = *self
            .sets
            .get(usize::from(index))
            .ok_or(SnapshotError::BadShapeRef(index))?;
        let mut support = [FaceSupport::None; 6];
        for (slot, reference) in support.iter_mut().zip(set.support) {
            *slot = self.support(reference)?;
        }
        // The needed face (0: none) and area; an area naming nothing is not
        // canonical (the registry drops it), which the re-encoding check refuses.
        let needs = match set.needs.checked_sub(1) {
            None => None,
            Some(face) => Some(Need {
                face: *Face::ALL
                    .get(usize::from(face))
                    .ok_or(SnapshotError::BadNeed(set.needs))?,
                area: self.support(set.needs_area)?,
            }),
        };
        Ok(StateShapes {
            collision: self.shape(set.collision, Shape::collision)?,
            selection: self.shape(set.selection, Shape::selection)?,
            support,
            occludes: set.occludes,
            needs,
        })
    }

    /// A state's corner variants from their shapes' indexes, each checked for
    /// its role.
    pub(super) fn corner_shapes(
        &self,
        state: [[u16; 2]; 4],
    ) -> Result<[CornerShapes; 4], SnapshotError> {
        self.variant_shapes(state)
    }

    /// A state's variants (corners, or connected masks) from their shapes' indexes, each
    /// checked for its role.
    pub(super) fn variant_shapes<const N: usize>(
        &self,
        state: [[u16; 2]; N],
    ) -> Result<[CornerShapes; N], SnapshotError> {
        let mut variants: [CornerShapes; N] = std::array::from_fn(|_| CornerShapes::default());
        for (slot, [collision, selection]) in variants.iter_mut().zip(state) {
            *slot = CornerShapes {
                collision: self.shape(collision, Shape::collision)?,
                selection: self.shape(selection, Shape::selection)?,
            };
        }
        Ok(variants)
    }

    /// The shape at `index`, its boxes checked for its role by `made`.
    fn shape(
        &self,
        index: u16,
        made: fn(Vec<Box16>) -> Result<Shape, ShapeError>,
    ) -> Result<Shape, SnapshotError> {
        let (boxes, ramp) = self
            .shapes
            .get(usize::from(index))
            .ok_or(SnapshotError::BadShapeRef(index))?;
        made(boxes.clone())
            .and_then(|shape| shape.cut(*ramp))
            .map_err(SnapshotError::BadShape)
    }

    /// The support a set's reference names, if the tables hold it.
    fn support(&self, reference: u16) -> Result<FaceSupport, SnapshotError> {
        Ok(match reference {
            SUPPORT_NONE => FaceSupport::None,
            SUPPORT_FULL => FaceSupport::Full,
            other => FaceSupport::Footprint(
                *self
                    .footprints
                    .get(usize::from(other - 2))
                    .ok_or(SnapshotError::BadShapeRef(other))?,
            ),
        })
    }
}

/// The shape tables at the end of a preimage, every list bounded before it is allocated: at
/// most `shape_refs` shapes (what the types and ids declared reference: every set's two,
/// every corner and connected variant's two, the empty and full ones),
/// [`MAX_BOXES_PER_SHAPE`] boxes a shape, seven footprints per id (six offered faces and a
/// need), one set per id.
pub(super) fn read_shape_tables(
    reader: &mut Reader<'_>,
    ids: usize,
    shape_refs: usize,
) -> Result<ReadTables, SnapshotError> {
    // Never more entries than a `u16` index reaches (two of the support references are not
    // footprints).
    let addressable = usize::from(u16::MAX) + 1;
    let shape_count = reader.len("shapes", shape_refs.min(addressable))?;
    let mut shapes = Vec::with_capacity(shape_count);
    for _ in 0..shape_count {
        let box_count = reader.len("boxes of a shape", MAX_BOXES_PER_SHAPE)?;
        let mut boxes = Vec::with_capacity(box_count);
        for _ in 0..box_count {
            boxes.push(Box16 {
                min: reader.take()?,
                max: reader.take()?,
            });
        }
        shapes.push((boxes, reader.take()?));
    }
    // Six faces and a needed area per set, a set per id.
    let footprint_count = reader.len("footprints", ids.saturating_mul(7).min(addressable - 2))?;
    let mut footprints = Vec::with_capacity(footprint_count);
    for _ in 0..footprint_count {
        footprints.push(Footprint(reader.take()?));
    }
    let set_count = reader.len("shape sets", ids)?;
    let mut sets = Vec::with_capacity(set_count);
    for _ in 0..set_count {
        sets.push(ShapeSet {
            collision: reader.take()?,
            selection: reader.take()?,
            support: reader.take()?,
            occludes: reader.take()?,
            needs: reader.take()?,
            needs_area: reader.take()?,
        });
    }
    Ok(ReadTables {
        shapes,
        footprints,
        sets,
    })
}
