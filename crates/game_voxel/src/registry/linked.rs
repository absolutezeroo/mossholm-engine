//! What a block drawn by its neighbours goes by: where a wire goes (ADR 0075), or the sides by which
//! others carry things into one that carries (ADR 0051). Read from the cells around as they are drawn:
//! no state keeps it, so nobody sends it, saves it or works it out for a cell nobody looks at.

use super::{BlockRegistry, Link, Links, ways_along};
use crate::spatial::face::Face;
use crate::{BlockId, Cell};

impl BlockRegistry {
    /// Whether `id` is a wire: drawn where it goes, whatever else it does.
    fn is_wire(&self, id: BlockId) -> bool {
        let block = self.block_type(id);
        let signal = block.and_then(|block| self.type_signal(block));
        signal.is_some_and(|signal| signal.points)
    }

    /// The side `id` lies on, around which are its four ways ([`ways_along`]), when it is drawn by what is
    /// around it: a wire's, and the block under one that carries. `None` for any other block.
    #[must_use]
    pub fn drawn_along(&self, id: BlockId) -> Option<Face> {
        if self.is_wire(id) {
            return Some(self.signal_table().surface(id));
        }
        self.motion(id).carry.map(|_| Face::NegY)
    }

    /// What a look whose parts are `linked` shows of `id`, among what `at` tells: the cell so many blocks
    /// from its own, `None` past the edge of the world. Where a wire goes ([`wire_links`](Self::wire_links)).
    /// Of a block that carries, each side by which the block there carries into it, [`Link::Level`]: at any
    /// speed, none included, so that one that stops keeps its look. Nowhere for any other block.
    pub fn drawn_links<E>(
        &self,
        id: BlockId,
        at: impl Fn([i32; 3]) -> Result<Option<Cell>, E>,
    ) -> Result<Links, E> {
        if self.is_wire(id) {
            return self.wire_links(id, at);
        }
        let mut links = Links::default();
        if self.motion(id).carry.is_none() {
            return Ok(links);
        }
        for (link, way) in links.0.iter_mut().zip(ways_along(Face::NegY)) {
            let beside = at(way.offset())?.filter(|cell| !cell.is_mixed());
            let carry = beside.and_then(|cell| self.motion(cell.first).carry);
            if carry.is_some_and(|carry| carry.toward == way.opposite()) {
                *link = Link::Level;
            }
        }
        Ok(links)
    }

    /// The same of `id` by itself, held or in a slot: a wire goes everywhere, and nothing is carried into
    /// another.
    #[must_use]
    pub fn links_alone(&self, id: BlockId) -> Links {
        if self.is_wire(id) {
            Links::CROSS
        } else {
            Links::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;
    use crate::motion::{Carry, Motion};
    use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockTypeDef, SignalShape};
    use crate::shape::ALL_FACES;

    const NORTH: BlockId = BlockId(1);
    const EAST: BlockId = BlockId(2);
    const SOUTH: BlockId = BlockId(3);
    const WEST: BlockId = BlockId(4);
    /// Carries west, at no speed.
    const STILL: BlockId = BlockId(5);
    const WIRE: BlockId = BlockId(6);
    /// A wire that carries north too.
    const BOTH: BlockId = BlockId(7);

    fn registry() -> BlockRegistry {
        let carries = |toward, speed| {
            vec![Motion {
                carry: Some(Carry {
                    toward,
                    speed,
                    walking: true,
                    sneaking: true,
                }),
                ..Motion::NONE
            }]
        };
        let wire = Some(SignalShape {
            joins: vec![ALL_FACES],
            points: true,
            ..SignalShape::default()
        });
        let kinds = [
            (AIR_NAME, Vec::new(), None),
            ("test:north", carries(Face::NegZ, 2000), None),
            ("test:east", carries(Face::PosX, 2000), None),
            ("test:south", carries(Face::PosZ, 2000), None),
            ("test:west", carries(Face::NegX, 2000), None),
            ("test:still", carries(Face::NegX, 0), None),
            ("test:wire", Vec::new(), wire.clone()),
            ("test:both", carries(Face::NegZ, 2000), wire),
        ];
        let defs = kinds.iter().map(|(name, ..)| BlockDef {
            name: (*name).to_owned(),
            flags: BlockFlags::default(),
            color: [0; 3],
        });
        let types = kinds.iter().map(|(name, motion, signal)| BlockTypeDef {
            name: (*name).to_owned(),
            motion: motion.clone(),
            signal: signal.clone(),
            ..BlockTypeDef::default()
        });
        BlockRegistry::with_types(defs.collect(), types.collect()).unwrap()
    }

    /// What is drawn of `id`, with these blocks to its north, east, south and west, and others that carry
    /// over it, under it and across its corners.
    fn among(id: BlockId, around: [BlockId; 4]) -> [Link; 4] {
        let at = |by: [i32; 3]| {
            let sides = ways_along(Face::NegY).into_iter().zip(around);
            let mut sides = sides.filter(|(way, _)| way.offset() == by);
            let block = sides.next().map_or(SOUTH, |(_, block)| block);
            Ok::<_, Infallible>(Some(Cell::single(block)))
        };
        let Ok(links) = registry().drawn_links(id, at);
        links.0
    }

    #[test]
    fn one_that_carries_shows_the_sides_it_is_carried_into_by() {
        use Link::{Level as L, None as N};
        const NONE: BlockId = BlockId::AIR;
        assert_eq!(among(NORTH, [NONE; 4]), [N; 4]);
        // From behind, as the next of a straight line.
        assert_eq!(among(NORTH, [NORTH, NONE, NORTH, NONE]), [N, N, L, N]);
        // From its right, from its left, from both.
        assert_eq!(among(NORTH, [NONE, WEST, NONE, NONE]), [N, L, N, N]);
        assert_eq!(among(NORTH, [NONE, NONE, NONE, EAST]), [N, N, N, L]);
        assert_eq!(among(NORTH, [NONE, WEST, NONE, EAST]), [N, L, N, L]);
        // Those beside it that run along it or away from it do not come into it.
        assert_eq!(among(NORTH, [NONE, NORTH, NONE, WEST]), [N; 4]);
        // Two face to face each come into the other.
        assert_eq!(among(NORTH, [SOUTH, NONE, NONE, NONE]), [L, N, N, N]);
        // One that is stopped keeps its look, and so does what it comes into.
        assert_eq!(among(NORTH, [NONE, STILL, NONE, NONE]), [N, L, N, N]);
        assert_eq!(among(STILL, [SOUTH, NONE, NONE, NONE]), [L, N, N, N]);
    }

    #[test]
    fn a_wire_is_drawn_where_it_goes_and_any_other_block_nowhere() {
        let registry = registry();
        // It joins the other wire to its north, then goes on across.
        let around = [WIRE, BlockId::AIR, BlockId::AIR, EAST];
        for wire in [WIRE, BOTH] {
            use Link::{Level as L, None as N};
            assert_eq!(among(wire, around), [L, N, L, N], "{wire:?}");
            assert_eq!(registry.links_alone(wire), Links::CROSS);
            assert_eq!(registry.drawn_along(wire), Some(Face::NegY));
        }
        assert_eq!(
            among(BlockId::AIR, [SOUTH, WEST, NORTH, EAST]),
            [Link::None; 4]
        );
        assert_eq!(registry.drawn_along(BlockId::AIR), None);
        assert_eq!(registry.drawn_along(NORTH), Some(Face::NegY));
        assert_eq!(registry.links_alone(NORTH), Links::default());
    }

    #[test]
    fn past_the_edge_of_the_world_nothing_comes_and_an_error_does() {
        let registry = registry();
        let edge = registry.drawn_links(NORTH, |_| Ok::<_, Infallible>(None));
        assert_eq!(edge, Ok(Links::default()));
        let error =
            registry.drawn_links(NORTH, |by| if by == [1, 0, 0] { Err(by) } else { Ok(None) });
        assert_eq!(error, Err([1, 0, 0]));
    }
}
