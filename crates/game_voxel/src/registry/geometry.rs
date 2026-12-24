//! What shape a block has where it stands: what it needs and offers, what a body collides with, and
//! the variant its neighbours choose.

use super::BlockRegistry;
use super::build::left_of;
use super::shapes::{FULL_SHAPE, ShapeSet};
use super::state::{BlockType, TypeEntry};
use crate::Cell;
use crate::chunk::storage::BlockId;
use crate::shape::{
    ALL_FACES, CONNECTION_FACES, CONNECTION_VARIANTS, Corner, FaceSupport, Need, Shape,
    ShapeVariant, StateShapes, face_axis,
};
use crate::spatial::raycast::Face;

impl BlockRegistry {
    /// What `id`'s state needs to stand (step B3-5a: the `requires_support` component, a side
    /// and an area turned with the state); `None` for most blocks, an untyped or unknown id, and
    /// a part of a block of several cells whose support is another part of it (ADR 0056:
    /// [`BlockRegistry::held_by`] asks for that part).
    #[must_use]
    pub fn required_support(&self, id: BlockId) -> Option<Need> {
        self.shape_tables
            .need(self.shape_set(id)?)
            .filter(|need| self.part_across(id, need.face).is_none())
    }

    /// Whether `id`'s state stands next to `neighbour`, the block across its needed face (step
    /// B3-5a): the support `neighbour` offers on the face touching it covers the needed area.
    /// True when it needs nothing. One rule for placing and for breaking.
    #[must_use]
    pub fn stands_on(&self, id: BlockId, neighbour: BlockId) -> bool {
        self.required_support(id).is_none_or(|need| {
            self.support_offered(neighbour, need.face.opposite())
                .covers(need.area)
                && self.may_stand_on(id, neighbour)
        })
    }

    /// Whether `neighbour`'s block is one `id`'s block may stand on: any block when its
    /// `requires_support` names none, else one of the types it names (`on`, step B3-5a),
    /// directly or through a block tag (ADR 0040; an empty tag names none). A placeholder or an
    /// unknown id counts as one: a block of a removed pack still holds what stands on it (the
    /// audit's D05), as it offers a full face.
    pub(crate) fn may_stand_on(&self, id: BlockId, neighbour: BlockId) -> bool {
        let Some(entry) = self
            .block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
        else {
            return true;
        };
        // The list as declared, not as resolved: a list naming only a tag no block joins
        // (ADR 0040) resolves to nothing and lets the block stand on nothing, never on anything.
        entry.support_on.is_empty()
            || self.block_type(neighbour).is_none_or(|other| {
                entry.support_types.binary_search(&other).is_ok()
                    || entry.support_tags.iter().any(|&tag| {
                        self.tag_members
                            .get(usize::from(tag))
                            .is_some_and(|members| members.binary_search(&other).is_ok())
                    })
            })
    }

    /// The block type names `id`'s block may stand on (empty: any), as its type declares them.
    #[must_use]
    pub fn support_on(&self, id: BlockId) -> &[String] {
        self.block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
            .map_or(&[], |entry| entry.support_on.as_slice())
    }

    /// `id`'s connection group, if its block has one.
    #[must_use]
    pub fn connects_group(&self, id: BlockId) -> Option<&str> {
        self.block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
            .and_then(|entry| entry.connects.as_deref())
    }

    /// Whether `a` connects to `b`: both in one connection group (connected blocks, step B1-10).
    #[must_use]
    pub fn connects(&self, a: BlockId, b: BlockId) -> bool {
        self.connects_group(a)
            .is_some_and(|group| self.connects_group(b) == Some(group))
    }

    /// `id`'s shape set (ADR 0034); `None` for an id past the end.
    fn shape_set(&self, id: BlockId) -> Option<ShapeSet> {
        let set = *self.shape_set_of.get(usize::from(id.0))?;
        self.shape_tables.sets().get(usize::from(set)).copied()
    }

    /// What stops a body in `id`'s cell; the full cube for an unknown id (as
    /// [`BlockFlags::UNKNOWN_BLOCK`](super::BlockFlags::UNKNOWN_BLOCK)).
    pub fn collision(&self, id: BlockId) -> &Shape {
        let index = self.shape_set(id).map_or(FULL_SHAPE, |set| set.collision);
        self.shape_tables.shape(index)
    }

    /// Whether `id`'s block forms corners with its neighbours (step B3-6a, the `corners`
    /// component).
    #[must_use]
    pub fn forms_corners(&self, id: BlockId) -> bool {
        self.corner_entry(id).is_some()
    }

    fn corner_entry(&self, id: BlockId) -> Option<(&TypeEntry, u16)> {
        let state = self.state_ref(id)?;
        let entry = self.entry(state.block)?;
        (!entry.corner_shapes.is_empty()).then_some((entry, state.index))
    }

    /// The shape indexes of `id`'s `corner` variant: (collision, selection).
    fn corner_indexes(&self, id: BlockId, corner: Corner) -> Option<[u16; 2]> {
        let (entry, index) = self.corner_entry(id)?;
        let slot = Corner::ALL.iter().position(|one| *one == corner)?;
        entry
            .corner_shapes
            .get(usize::from(index))
            .and_then(|state| state.get(slot))
            .copied()
    }

    /// The shape indexes of `id`'s connected variant for `mask`: (collision, selection).
    fn connection_indexes(&self, id: BlockId, mask: u8) -> Option<[u16; 2]> {
        let state = self.state_ref(id)?;
        self.entry(state.block)?
            .connection_shapes
            .get(usize::from(state.index))
            .and_then(|variants| variants.get(usize::from(mask)))
            .copied()
    }

    fn variant_indexes(&self, id: BlockId, variant: ShapeVariant) -> Option<[u16; 2]> {
        match variant {
            ShapeVariant::Corner(corner) => self.corner_indexes(id, corner),
            ShapeVariant::Connected(mask) => self.connection_indexes(id, mask),
            // Computed on read, never tabulated (`collision_at`, `selection_at`).
            ShapeVariant::Branch { .. } => None,
        }
    }

    /// What `id` collides with in `variant` (its own collision without one, or for a block
    /// whose shape no neighbour chooses).
    pub fn collision_at(
        &self,
        id: BlockId,
        variant: Option<ShapeVariant>,
    ) -> std::borrow::Cow<'_, Shape> {
        if let Some(ShapeVariant::Branch { arms }) = variant
            && let Some((radius, solid_from)) = self.branch(id)
        {
            return std::borrow::Cow::Owned(
                Shape::collision(crate::shape::branch_boxes(radius, arms, solid_from))
                    .unwrap_or_default(),
            );
        }
        std::borrow::Cow::Borrowed(
            match variant.and_then(|variant| self.variant_indexes(id, variant)) {
                Some([collision, _]) => self.shape_tables.shape(collision),
                None => self.collision(id),
            },
        )
    }

    /// What the aiming ray hits in `id`'s cell, and what is drawn, in `variant`.
    pub fn selection_at(
        &self,
        id: BlockId,
        variant: Option<ShapeVariant>,
    ) -> std::borrow::Cow<'_, Shape> {
        if let Some(ShapeVariant::Branch { arms }) = variant
            && let Some((radius, _)) = self.branch(id)
        {
            return match Shape::selection(crate::shape::branch_boxes(radius, arms, 1)) {
                Ok(shape) => std::borrow::Cow::Owned(shape),
                Err(_) => std::borrow::Cow::Borrowed(self.selection(id)),
            };
        }
        std::borrow::Cow::Borrowed(
            match variant.and_then(|variant| self.variant_indexes(id, variant)) {
                Some([_, selection]) => self.shape_tables.shape(selection),
                None => self.selection(id),
            },
        )
    }

    /// The radius and `solid_from` of branching state `id` (ADR 0034 amendment of
    /// 2026-12-21), `None` for any other id.
    #[must_use]
    pub fn branch(&self, id: BlockId) -> Option<(u8, u8)> {
        let state = self.state_ref(id)?;
        let branching = self.entry(state.block)?.branching.as_ref()?;
        Some((
            *branching.radii.get(usize::from(state.index))?,
            branching.solid_from,
        ))
    }

    /// The arms branching state `id` grows toward its neighbours (`neighbour(face)`: the cell
    /// across `face`, `None` when unknown), in `Face as usize` order (ADR 0034 amendment of
    /// 2026-12-21, option M): toward a single cell of the same type, the thinner of the two
    /// radii; below, toward a cell offering a full top face, its own radius (a stem stands on
    /// the ground); otherwise, or toward an unknown cell, none. All zero for any other id.
    pub fn branch_arms(&self, id: BlockId, neighbour: impl Fn(Face) -> Option<Cell>) -> [u8; 6] {
        let mut arms = [0; 6];
        let Some((radius, _)) = self.branch(id) else {
            return arms;
        };
        let own = self.block_type(id);
        for face in Face::ALL {
            let Some(cell) = neighbour(face) else {
                continue;
            };
            let same_type = !cell.is_mixed() && own.is_some() && self.block_type(cell.first) == own;
            let arm = if same_type {
                self.branch(cell.first)
                    .map_or(0, |(theirs, _)| radius.min(theirs))
            } else if face == Face::NegY
                && self.cell_support_offered(cell, Face::PosY) == FaceSupport::Full
            {
                radius
            } else {
                0
            };
            if let Some(slot) = arms.get_mut(face as usize) {
                *slot = arm;
            }
        }
        arms
    }

    /// Whether `id`'s shape is chosen by its neighbours when read (a block forming corners, a
    /// connected block, a branching block): the one test every reader makes before
    /// [`Self::variant_at`].
    #[must_use]
    pub fn derives_from_neighbours(&self, id: BlockId) -> bool {
        self.forms_corners(id) || self.connects_shapes(id) || self.branch(id).is_some()
    }

    /// Whether `id`'s block is a connected block (the `connected` component).
    #[must_use]
    pub fn connects_shapes(&self, id: BlockId) -> bool {
        self.state_ref(id)
            .and_then(|state| self.entry(state.block))
            .is_some_and(|entry| !entry.connections.is_empty())
    }

    /// The variant `id` takes from its neighbours (`neighbour(face)`: the cell across `face`,
    /// `None` when unknown): its corner, or its connection mask; `None` for a block whose
    /// shape no neighbour chooses, or a block forming corners its neighbours leave straight.
    pub fn variant_at(
        &self,
        id: BlockId,
        neighbour: impl Fn(Face) -> Option<Cell>,
    ) -> Option<ShapeVariant> {
        if self.forms_corners(id) {
            return self
                .corner_at(id, |face| neighbour(face).map(|cell| cell.first))
                .map(ShapeVariant::Corner);
        }
        if self.branch(id).is_some() {
            return Some(ShapeVariant::Branch {
                arms: self.branch_arms(id, neighbour),
            });
        }
        self.connects_shapes(id)
            .then(|| ShapeVariant::Connected(self.connection_mask(id, neighbour)))
    }

    /// The sides `id` connects to (ADR 0034 amendment of 2026-12-19), bit `i` for
    /// [`CONNECTION_FACES`]`[i]`: a side connects when the cell across it is known and either
    /// holds a connected block of `id`'s `connects` group, or, when `id`'s type accepts full
    /// faces, offers a full face on the touching side (the whole cell: a mixed cell's halves
    /// together). A connected block's own sides offer only its post, so two groups never
    /// join; an unknown cell never connects.
    pub fn connection_mask(&self, id: BlockId, neighbour: impl Fn(Face) -> Option<Cell>) -> u8 {
        let Some(group) = self.connects_group(id) else {
            return 0;
        };
        let full_faces = self
            .state_ref(id)
            .and_then(|state| self.entry(state.block))
            .is_some_and(|entry| entry.connects_full_faces);
        // A tapered stack (`connects_vertically`): bit 0 below, bit 1 above.
        let vertical = self
            .state_ref(id)
            .and_then(|state| self.entry(state.block))
            .is_some_and(|entry| entry.connects_vertically);
        let faces: &[Face] = if vertical {
            &[Face::NegY, Face::PosY]
        } else {
            &CONNECTION_FACES
        };
        let mut mask = 0;
        for (bit, &face) in faces.iter().enumerate() {
            let Some(cell) = neighbour(face) else {
                continue;
            };
            let joins = !cell.is_mixed()
                && ((self.connects_shapes(cell.first)
                    && self.connects_group(cell.first) == Some(group))
                    || self.offers_side(cell.first, face.opposite(), group));
            let full =
                full_faces && self.cell_support_offered(cell, face.opposite()) == FaceSupport::Full;
            if joins || full {
                mask |= 1 << bit;
            }
        }
        mask
    }

    /// The corner `id` forms with its neighbours (step B3-6a; `neighbour(face)` is the block
    /// across `face` of its cell, `None` when unknown), or none (straight). Only blocks
    /// forming corners take part, by their `facing` (four values) and `half` (a type without
    /// `half` makes corners only with types without one), never by name. Behind it, a perpendicular one of the same half makes
    /// an outer corner on the side that one's back points to, unless the cell across from
    /// that side continues its straight run (one facing and half like it); otherwise, in
    /// front of it, a perpendicular one of the same half makes an inner corner on the side
    /// its back points to, unless the cell on that side continues the run. Unknown cells
    /// count as no such block: the corner is that of the cells both sides know.
    pub fn corner_at(
        &self,
        id: BlockId,
        neighbour: impl Fn(Face) -> Option<BlockId>,
    ) -> Option<Corner> {
        let (front, half) = self.corner_pose(id)?;
        let pose = |face: Face| neighbour(face).and_then(|other| self.corner_pose(other));
        let continues = |face: Face| pose(face) == Some((front, half));
        let perpendicular = |other: Face| face_axis(other).0 != face_axis(front).0;
        let left = left_of(front);
        if let Some((other, other_half)) = pose(front.opposite())
            && other_half == half
            && perpendicular(other)
        {
            let side = other.opposite();
            if !continues(side.opposite()) {
                return Some(if side == left {
                    Corner::OuterLeft
                } else {
                    Corner::OuterRight
                });
            }
        }
        if let Some((other, other_half)) = pose(front)
            && other_half == half
            && perpendicular(other)
        {
            let side = other.opposite();
            if !continues(side) {
                return Some(if side == left {
                    Corner::InnerLeft
                } else {
                    Corner::InnerRight
                });
            }
        }
        None
    }

    /// The front face and the `half` value index of a block forming corners.
    fn corner_pose(&self, id: BlockId) -> Option<(Face, Option<u16>)> {
        let half = self.corner_entry(id)?.0.half;
        Some((
            self.front_face(id)?,
            half.and_then(|half| self.value(id, half)),
        ))
    }

    /// What the aiming ray hits in `id`'s cell; the full cube for an unknown id.
    pub fn selection(&self, id: BlockId) -> &Shape {
        let index = self.shape_set(id).map_or(FULL_SHAPE, |set| set.selection);
        self.shape_tables.shape(index)
    }

    /// What `face` of `id`'s cell offers a neighbour to stand on; the whole face for an
    /// unknown id.
    pub fn support_offered(&self, id: BlockId, face: Face) -> FaceSupport {
        self.shape_set(id)
            .and_then(|set| set.support.get(face as usize).copied())
            .map_or(FaceSupport::Full, |reference| {
                self.shape_tables.support(reference)
            })
    }

    /// Whether `face` of `id`'s cell fully hides the neighbour face it touches; true for an
    /// unknown id.
    pub fn occludes(&self, id: BlockId, face: Face) -> bool {
        self.shape_set(id)
            .is_none_or(|set| set.occludes & (1 << face as u8) != 0)
    }

    /// Which faces of `id`'s cell fully hide the neighbour face they touch, one bit per face
    /// (`1 << face as u8`); all six for an unknown id.
    pub fn occluded_faces(&self, id: BlockId) -> u8 {
        self.shape_set(id).map_or(ALL_FACES, |set| set.occludes)
    }

    /// All four shapes of `id` (owned: for tools and tests; hot paths use the lookups above).
    pub fn state_shapes(&self, id: BlockId) -> Option<StateShapes> {
        Some(self.shape_tables.state_shapes(self.shape_set(id)?))
    }

    /// The declared shape set of each state of `block` (empty when the type declares none),
    /// in state index order (the snapshot writes them).
    pub fn type_shape_sets(&self, block: BlockType) -> &[u16] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.state_sets.as_slice())
    }

    /// The corner variants of `block`'s states (step B3-6a): per state index, per corner of
    /// [`Corner::ALL`], its collision and selection shapes' indexes in the shape tables;
    /// empty for a type forming none.
    pub fn type_corner_shapes(&self, block: BlockType) -> &[[[u16; 2]; 4]] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.corner_shapes.as_slice())
    }

    /// The connected variants of `block`'s states (ADR 0034 amendment of 2026-12-19): per
    /// state index, per mask, its collision and selection shapes' indexes; empty for a type
    /// that connects to nothing.
    pub fn type_connection_shapes(&self, block: BlockType) -> &[[[u16; 2]; CONNECTION_VARIANTS]] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.connection_shapes.as_slice())
    }

    /// Whether `id`'s face `face` is one of its sides offered to connection group `group` (ADR
    /// 0041: a gate's left and right, across its facing, to the groups it `joins`). The offer
    /// does not depend on its other properties: opening a gate never changes its neighbours.
    pub fn offers_side(&self, id: BlockId, face: Face, group: &str) -> bool {
        let Some(entry) = self
            .block_type(id)
            .and_then(|block| self.types.get(usize::from(block.0)))
        else {
            return false;
        };
        let across = |front: Face| face != front && face != front.opposite();
        entry
            .joins
            .binary_search_by(|joined| joined.as_str().cmp(group))
            .is_ok()
            && matches!(face, Face::NegX | Face::PosX | Face::NegZ | Face::PosZ)
            && self.front_face(id).is_some_and(across)
    }
}
