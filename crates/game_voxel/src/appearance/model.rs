//! A look drawn from a free model (ADR 0076): quads anywhere in the cell and a little out of it,
//! turned by any angle, each with its own part of an image. Plain numbers, like the rest of a look:
//! the mesher only says which cells show one ([`ModelCell`](crate::mesher::ModelCell)), and the client
//! draws its quads, whose corners stand in one table for every block.
//!
//! The states of a block share a quad's shape and so do blocks: each different one has a number,
//! once. What a neighbour hides is found from the shape alone, never told by a pack, which could
//! open a hole through the ground.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{FaceTexture, Moved};
use crate::BlockId;
use crate::registry::{LinkSet, Links};
use crate::spatial::face::Face;

/// Most different quad shapes of one registry's looks: a terrain vertex numbers their corners
/// on 15 bits. The states past it have no model.
pub const MAX_MODEL_QUADS: usize = 1 << 13;
/// Units in a block of a model's lengths, and in an image of its texture coordinates.
pub const MODEL_UNITS: i16 = 256;
/// Units in a model's normals of length 1.
pub const MODEL_NORMAL_UNITS: i16 = 1 << 14;
/// Most quads of models one chunk mesh holds: their vertices are then numbered on two bytes. The
/// cells past it show their selection boxes.
pub const MAX_CHUNK_MODEL_QUADS: usize = u16::MAX as usize / 4;

/// A corner of a quad.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct ModelCorner {
    /// In [`MODEL_UNITS`]ths of a block from the cell's lowest corner; it may lie out of it.
    pub at: [i16; 3],
    /// In [`MODEL_UNITS`]ths of the image, right and down.
    pub uv: [i16; 2],
}

/// Where a quad lies in its cell and which part of its image it shows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct ModelQuad {
    /// Counter-clockwise from its front.
    pub corners: [ModelCorner; 4],
    /// The way its light is taken from, in [`MODEL_NORMAL_UNITS`]: its front's, or up for a sheet
    /// lit as the ground under it.
    pub normal: [i16; 3],
}

impl ModelQuad {
    /// The side of the cell it lies against, looking out: a neighbour that hides that side
    /// hides it whole.
    #[must_use]
    pub fn against(&self) -> Option<Face> {
        if self
            .corners
            .iter()
            .flat_map(|corner| corner.at)
            .any(|along| !(0..=MODEL_UNITS).contains(&along))
        {
            return None;
        }
        let across = self.across();
        Face::ALL.into_iter().find(|face| {
            face.offset().iter().enumerate().any(|(axis, &out)| {
                let side = if out > 0 { MODEL_UNITS } else { 0 };
                out != 0
                    && self.corners.iter().all(|corner| corner.at[axis] == side)
                    && across[axis].signum() == i64::from(out)
            })
        })
    }

    /// A vector out of its front, of any length: from its corners, whatever its light is
    /// taken from.
    #[must_use]
    pub fn across(&self) -> [i64; 3] {
        let [a, b, c, d] = self.corners.map(|corner| corner.at.map(i64::from));
        let between =
            |from: [i64; 3], to: [i64; 3]| -> [i64; 3] { std::array::from_fn(|i| to[i] - from[i]) };
        // Of its diagonals: right where two corners are one.
        let ([ux, uy, uz], [vx, vy, vz]) = (between(a, c), between(b, d));
        [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx]
    }

    /// Whether it lies in its cell whole.
    fn is_inside(&self) -> bool {
        let mut along = self.corners.iter().flat_map(|corner| corner.at);
        along.all(|along| (0..=MODEL_UNITS).contains(&along))
    }
}

/// A quad of a state's model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModelFace {
    pub quad: ModelQuad,
    pub texture: FaceTexture,
    /// Seen from behind too, lit as its front.
    pub both_sides: bool,
    /// Of a wire, or a block that carries: how it goes to its sides when this is drawn
    /// ([`BlockRegistry::drawn_links`](crate::BlockRegistry::drawn_links)).
    pub linked: LinkSet,
}

/// One state's model.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ModelState {
    pub faces: Vec<ModelFace>,
    /// It is all there is to see of the block: its shape is not drawn. Never of a block that
    /// hides its neighbours' faces, but where the model fills them.
    pub alone: bool,
    /// How many chunks away it is still drawn; `None`: as far as its chunk is.
    pub until: Option<u16>,
}

/// A quad of a state's model, its shape by number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NumberedFace {
    /// Its shape's place in [`ModelLooks::quads`].
    pub quad: u16,
    pub texture: FaceTexture,
    pub both_sides: bool,
    /// The side of its cell that hides it when the neighbour there covers it: never for a face
    /// seen from both sides.
    against: Option<Face>,
    linked: LinkSet,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Numbered {
    faces: Arc<[NumberedFace]>,
    alone: bool,
    /// Nothing of it leaves its cell.
    inside: bool,
    until: Option<u16>,
}

/// The models of a registry's looks.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ModelLooks {
    quads: Vec<ModelQuad>,
    /// Indexed by `BlockId`, empty when no state has any.
    states: Vec<Option<Numbered>>,
    /// The states whose quads had no room.
    lost: BTreeSet<BlockId>,
}

impl ModelLooks {
    /// The model `states[i]` for `BlockId(i)`, the shapes of their quads numbered, each once.
    #[must_use]
    pub fn new(states: Vec<Option<ModelState>>) -> Self {
        let mut looks = Self::default();
        let mut numbers = BTreeMap::new();
        looks.states = (0..=u16::MAX)
            .zip(states)
            .map(|(id, state)| {
                let numbered = looks.number(&mut numbers, &state?);
                if numbered.is_none() {
                    looks.lost.insert(BlockId(id));
                }
                numbered
            })
            .collect();
        if looks.states.iter().all(Option::is_none) {
            looks.states = Vec::new();
        }
        looks
    }

    fn number(
        &mut self,
        numbers: &mut BTreeMap<ModelQuad, u16>,
        state: &ModelState,
    ) -> Option<Numbered> {
        // At most: a shape twice in one state is counted twice.
        let quads = state.faces.iter().map(|face| &face.quad);
        let new = quads.filter(|quad| !numbers.contains_key(*quad)).count();
        if self.quads.len() + new > MAX_MODEL_QUADS {
            return None;
        }
        let faces = state.faces.iter().map(|face| NumberedFace {
            quad: *numbers.entry(face.quad).or_insert_with(|| {
                self.quads.push(face.quad);
                // Below `MAX_MODEL_QUADS`.
                (self.quads.len() - 1) as u16
            }),
            texture: face.texture,
            both_sides: face.both_sides,
            against: (!face.both_sides).then(|| face.quad.against()).flatten(),
            linked: face.linked,
        });
        Some(Numbered {
            faces: faces.collect(),
            alone: state.alone,
            inside: state.faces.iter().all(|face| face.quad.is_inside()),
            until: state.until,
        })
    }

    #[inline]
    fn state(&self, id: BlockId) -> Option<&Numbered> {
        self.states.get(usize::from(id.0))?.as_ref()
    }

    /// Whether `id` has a model.
    #[inline]
    #[must_use]
    pub fn has(&self, id: BlockId) -> bool {
        self.state(id).is_some()
    }

    /// Whether the shape of `id` is not drawn, its model being the whole of it.
    #[inline]
    #[must_use]
    pub fn is_alone(&self, id: BlockId) -> bool {
        self.state(id).is_some_and(|state| state.alone)
    }

    /// Whether `id` lost its model, the looks having too many different quads: its shape shows,
    /// whatever else it has.
    #[must_use]
    pub fn is_lost(&self, id: BlockId) -> bool {
        self.lost.contains(&id)
    }

    /// How many chunks away the model of `id` is still drawn, if it stops at all.
    #[must_use]
    pub fn until(&self, id: BlockId) -> Option<u16> {
        self.state(id)?.until
    }

    /// Whether nothing of the model of `id`, standing so, leaves its cell.
    pub(crate) fn is_inside(&self, id: BlockId, moved: Moved) -> bool {
        moved.by == [0; 3] && self.state(id).is_some_and(|state| state.inside)
    }

    /// The quads drawn of the model of `id`, standing so in a cell whose sides `hidden` (a bit
    /// each, `1 << Face as u8`) are covered by its neighbours. One moved from its place is hidden
    /// by none. `links`: what its `linked` faces go by
    /// ([`BlockRegistry::drawn_links`](crate::BlockRegistry::drawn_links)).
    pub fn faces(
        &self,
        id: BlockId,
        moved: Moved,
        hidden: u8,
        links: Links,
    ) -> impl Iterator<Item = &NumberedFace> {
        let turn = moved.turn();
        let hidden = if moved.by == [0; 3] { hidden } else { 0 };
        let faces = self.state(id).map_or(&[][..], |state| &*state.faces);
        faces.iter().filter(move |face| {
            face.linked.holds(links)
                && face
                    .against
                    .is_none_or(|side| hidden & 1 << turn.face(side) as u8 == 0)
        })
    }

    /// Every quad's shape, by number.
    #[must_use]
    pub fn quads(&self) -> &[ModelQuad] {
        &self.quads
    }

    /// Whether no block has a model.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Whether some state has lost its model, the looks having too many different quads.
    #[must_use]
    pub fn is_crowded(&self) -> bool {
        !self.lost.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{BlockAppearance, BlockAppearances, MovingLooks, MovingState};
    use crate::registry::Link;

    /// A quad of these corners, its image over it whole.
    fn quad(corners: [[i16; 3]; 4]) -> ModelQuad {
        let uvs = [[0, 256], [256, 256], [256, 0], [0, 0]];
        let mut uvs = uvs.into_iter();
        ModelQuad {
            corners: corners.map(|at| ModelCorner {
                at,
                uv: uvs.next().unwrap(),
            }),
            normal: [0, MODEL_NORMAL_UNITS, 0],
        }
    }

    /// Looking up, at height `y`.
    fn floor(y: i16) -> ModelQuad {
        quad([[0, y, 256], [256, y, 256], [256, y, 0], [0, y, 0]])
    }

    fn face(quad: ModelQuad, both_sides: bool) -> ModelFace {
        ModelFace {
            quad,
            texture: FaceTexture::default(),
            both_sides,
            linked: LinkSet::EVERY,
        }
    }

    fn state(faces: Vec<ModelFace>) -> Option<ModelState> {
        Some(ModelState {
            faces,
            alone: true,
            until: Some(8),
        })
    }

    #[test]
    fn a_quad_lies_against_the_side_it_looks_out_of() {
        assert_eq!(floor(256).against(), Some(Face::PosY));
        // Looking in, over the bottom; short of the top.
        assert_eq!(floor(0).against(), None);
        assert_eq!(floor(255).against(), None);
        let mut down = floor(0);
        down.corners.reverse();
        assert_eq!(down.against(), Some(Face::NegY));
        // Past the edge of the side: the neighbour covers a part of it alone.
        let mut wide = floor(256);
        wide.corners[1].at[0] = 257;
        assert_eq!(wide.against(), None);
        // Its light says nothing of where it looks.
        let mut lit = down;
        lit.normal = [MODEL_NORMAL_UNITS, 0, 0];
        assert_eq!(lit.against(), Some(Face::NegY));
    }

    #[test]
    fn equal_shapes_share_a_number() {
        let looks = ModelLooks::new(vec![
            None,
            state(vec![face(floor(256), false), face(floor(8), true)]),
            state(vec![face(floor(8), false)]),
        ]);
        assert_eq!(looks.quads().len(), 2);
        let numbers = |id| {
            let faces = looks.faces(BlockId(id), Moved::default(), 0, Links::default());
            faces.map(|face| face.quad).collect::<Vec<_>>()
        };
        assert_eq!(numbers(1), [0, 1]);
        assert_eq!(numbers(2), [1]);
        assert!(numbers(0).is_empty() && numbers(9).is_empty());
        assert!(!looks.has(BlockId(0)) && looks.has(BlockId(2)));
        assert!(looks.is_alone(BlockId(1)) && !looks.is_alone(BlockId(0)));
        assert_eq!(looks.until(BlockId(1)), Some(8));
        assert!(!looks.is_empty() && !looks.is_crowded());
        assert!(ModelLooks::new(vec![None; 3]).is_empty());
    }

    #[test]
    fn a_covered_side_hides_what_lies_against_it() {
        let wall = quad([[256, 0, 256], [256, 0, 0], [256, 256, 0], [256, 256, 256]]);
        assert_eq!(wall.against(), Some(Face::PosX));
        let looks = ModelLooks::new(vec![
            None,
            state(vec![
                face(wall, false),
                face(wall, true),
                face(floor(8), false),
            ]),
        ]);
        let drawn = |moved: Moved, side: Face| {
            let hidden = 1 << side as u8;
            looks
                .faces(BlockId(1), moved, hidden, Links::default())
                .count()
        };
        // The one seen from both sides shows its back.
        assert_eq!(drawn(Moved::default(), Face::PosX), 2);
        assert_eq!(drawn(Moved::default(), Face::NegX), 3);
        // Turned, it lies against another side.
        let turned = Moved {
            quarter_turns: 1,
            ..Moved::default()
        };
        assert_eq!(drawn(turned, Face::PosX), 3);
        assert_eq!(drawn(turned, turned.turn().face(Face::PosX)), 2);
        // Away from its place, it lies against none.
        let away = Moved {
            by: [-1, 0, 0],
            ..Moved::default()
        };
        assert_eq!(drawn(away, Face::PosX), 3);
        assert!(!looks.is_inside(BlockId(1), away));
        assert!(looks.is_inside(BlockId(1), turned));
    }

    #[test]
    fn a_part_shows_where_its_links_say() {
        let mut arm = face(floor(8), true);
        arm.linked = LinkSet::of(|Links([north, ..])| north != Link::None);
        let looks = ModelLooks::new(vec![None, state(vec![face(floor(4), true), arm])]);
        for links in Links::all() {
            let drawn = looks.faces(BlockId(1), Moved::default(), 0, links).count();
            assert_eq!(
                drawn,
                1 + usize::from(links.goes(Face::NegY, Face::NegZ)),
                "{links:?}"
            );
        }
    }

    #[test]
    fn a_state_past_the_cap_has_no_model() {
        let each = |n: usize| floor(n as i16);
        let mut states: Vec<Option<ModelState>> = (0..MAX_MODEL_QUADS - 1)
            .map(|n| state(vec![face(each(n), true)]))
            .collect();
        let new = |n: usize| face(each(MAX_MODEL_QUADS + n), true);
        states.push(state(vec![new(0), new(1)]));
        states.push(state(vec![new(0)]));
        let last = states.len() - 1;
        let looks = ModelLooks::new(states);
        assert!(looks.is_crowded());
        let lost = BlockId(last as u16 - 1);
        assert!(!looks.has(lost) && !looks.is_alone(lost), "its shape shows");
        assert!(looks.is_lost(lost) && !looks.is_lost(BlockId(last as u16)));
        // Even with moving parts that would have been the rest of its look.
        let parts = MovingState {
            boxes: Vec::new(),
            alone: true,
        };
        let moving = MovingLooks::new(Vec::new(), vec![Some(parts); last + 1]);
        let looks_of = |models| {
            BlockAppearances::new(vec![BlockAppearance::MISSING; last + 1])
                .with_moving(moving.clone())
                .with_models(models)
        };
        assert!(!looks_of(looks.clone()).hides_shape(lost));
        assert!(looks_of(ModelLooks::default()).hides_shape(lost));
        assert!(looks.has(BlockId(last as u16)));
        assert_eq!(looks.quads().len(), MAX_MODEL_QUADS);
    }
}
