//! What a block does in the world, read by its state: its light, how it moves a body, its fluid,
//! what a press or its removal makes of it.

use super::state::{BlockType, Branching, Loss, PropertyId, Remains};
use super::{BlockFlags, BlockRegistry};
use crate::Cell;
use crate::chunk::storage::BlockId;
use crate::fluid::{FluidMotion, FluidState};
use crate::interact::Interact;
use crate::light::{Dampening, Emission, MAX_LIGHT_LEVEL};
use crate::mining::Mining;
use crate::motion::Motion;
use crate::spatial::raycast::Face;
use crate::surface::{Climb, Surface};

impl BlockRegistry {
    /// The most sky light entering a cell of `id` (ADR 0042 amendment of 2026-12-20: light
    /// through leaves): its type's `sky_cap`, else [`MAX_LIGHT_LEVEL`] (no cap; air, a
    /// placeholder, an unknown id).
    #[must_use]
    pub fn sky_cap(&self, id: BlockId) -> u8 {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| self.types.get(usize::from(state.block.0))?.sky_cap)
            .unwrap_or(MAX_LIGHT_LEVEL)
    }

    /// The light `id` emits (ADR 0042): its state's, from its type's `light`; none for air, a
    /// placeholder, an unknown id or an untyped registry.
    #[must_use]
    pub fn emission(&self, id: BlockId) -> Emission {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| {
                self.types
                    .get(usize::from(state.block.0))?
                    .light
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(Emission::NONE)
    }

    /// What `id` takes from the block light entering it (ADR 0042 amendment of 2026-12-23): its
    /// state's, from its type's `dampens`; nothing for air, a placeholder, an unknown id.
    #[must_use]
    pub fn dampening(&self, id: BlockId) -> Dampening {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| {
                self.types
                    .get(usize::from(state.block.0))?
                    .dampens
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(Dampening::NONE)
    }

    /// What each state of type `block` takes from block light, in state index order; empty when
    /// none of its states takes any.
    #[must_use]
    pub fn type_dampening(&self, block: BlockType) -> &[Dampening] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.dampens.as_slice())
    }

    /// Each state's light of type `block` (ADR 0042), in state index order; empty when none
    /// of its states emits.
    #[must_use]
    pub fn type_light(&self, block: BlockType) -> &[Emission] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.light.as_slice())
    }

    /// Type `block`'s sky cap (ADR 0042 amendment of 2026-12-20), `None` without one.
    pub fn type_sky_cap(&self, block: BlockType) -> Option<u8> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.sky_cap)
    }

    /// Each state's movement surface of type `block` (ADR 0051), in state index order; empty
    /// when every state is ordinary ground.
    #[must_use]
    pub fn type_surface(&self, block: BlockType) -> &[Surface] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.surface.as_slice())
    }

    /// The movement surface of state `id` (ADR 0051): ordinary ground for a state without one,
    /// and for an id absent from the registry (a body never stands on an unknown cell: the
    /// simulation stops it first).
    #[must_use]
    pub fn surface(&self, id: BlockId) -> Surface {
        self.state_of
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .and_then(|state| {
                self.types
                    .get(usize::from(state.block.0))?
                    .surface
                    .get(usize::from(state.index))
                    .copied()
            })
            .unwrap_or(Surface::DEFAULT)
    }

    /// What each state of type `block` does to a body's motion (ADR 0051), in state index order;
    /// empty when none does anything.
    #[must_use]
    pub fn type_motion(&self, block: BlockType) -> &[Motion] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.motion.as_slice())
    }

    /// What state `id` does to the motion of a body in it, on it or before it (ADR 0051).
    #[must_use]
    pub fn motion(&self, id: BlockId) -> Motion {
        let motion = || {
            let index = usize::from(self.state_index(id)?);
            self.type_motion(self.block_type(id)?).get(index).copied()
        };
        motion().unwrap_or(Motion::NONE)
    }

    /// For each direction ([`Face::ALL`](crate::Face::ALL)'s order), how many cells before its
    /// own the farthest-reaching block pushes that way; `None` when no block of this content
    /// slows, carries or pushes a body, so there is nothing to look for (a field is no reason to: the
    /// world knows where those are).
    #[must_use]
    pub const fn motion_reach(&self) -> Option<[u8; 6]> {
        self.motion_reach
    }

    /// How each state of type `block` is climbed (ADR 0051), in state index order; empty when
    /// none is.
    #[must_use]
    pub fn type_climb(&self, block: BlockType) -> &[Option<Climb>] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.climb.as_slice())
    }

    /// How a body with its feet in the cell of state `id` climbs it (ADR 0051); `None` when it
    /// does not.
    #[must_use]
    pub fn climb(&self, id: BlockId) -> Option<Climb> {
        let index = usize::from(self.state_index(id)?);
        *self.type_climb(self.block_type(id)?).get(index)?
    }

    /// Type `block`'s fluid motion (ADR 0047), `None` when it is no fluid.
    #[must_use]
    pub fn type_fluid(&self, block: BlockType) -> Option<&FluidMotion> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.fluid.as_ref())
    }

    /// The fluid state `id` is (ADR 0047): its level and whether it falls; `None` for any id
    /// that is no fluid state.
    #[must_use]
    pub fn fluid(&self, id: BlockId) -> Option<FluidState> {
        self.fluid_of.get(usize::from(id.0)).copied().flatten()
    }

    /// The motion of the fluid `id` is a state of (ADR 0047), `None` for any other id.
    #[must_use]
    pub fn fluid_motion(&self, id: BlockId) -> Option<&FluidMotion> {
        self.type_fluid(self.block_type(id)?)
    }

    /// Whether type `block` declares `holds_fluid` (ADR 0047).
    #[must_use]
    pub fn type_holds_fluid(&self, block: BlockType) -> bool {
        self.types
            .get(usize::from(block.0))
            .is_some_and(|entry| entry.holds_fluid)
    }

    /// ADR 0047's pair rule: whether a fluid may share `cell`. Air holds any fluid. A part
    /// holds one only if its type declares `holds_fluid`, it is no fluid itself, and its
    /// collision is not the full cube (a full cube never holds one). A mixed cell holds a
    /// fluid only if both its parts do; an unknown id holds none.
    #[must_use]
    pub fn holds_fluid(&self, cell: Cell) -> bool {
        [cell.first, cell.second]
            .into_iter()
            .all(|id| id == BlockId::AIR || self.part_holds_fluid(id))
    }

    fn part_holds_fluid(&self, id: BlockId) -> bool {
        !self.is(id, BlockFlags::LIQUID)
            && self
                .block_type(id)
                .is_some_and(|block| self.type_holds_fluid(block))
            && !self.collision(id).is_full()
    }

    /// Whether `fluid` may lie in `cell` (ADR 0047): no fluid (air) always may; otherwise it
    /// must be a fluid state, in a cell that [holds fluid](Self::holds_fluid). Placing a block
    /// into a fluid cell keeps the fluid when this still holds, and displaces it otherwise.
    #[must_use]
    pub fn fits_fluid(&self, cell: Cell, fluid: BlockId) -> bool {
        fluid == BlockId::AIR || (self.is(fluid, BlockFlags::LIQUID) && self.holds_fluid(cell))
    }

    /// Type `block`'s branching (ADR 0034 amendment of 2026-12-21), `None` when it is none.
    #[must_use]
    pub fn type_branching(&self, block: BlockType) -> Option<&Branching> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.branching.as_ref())
    }

    /// The groups type `block`'s sides join (ADR 0041).
    pub fn type_joins(&self, block: BlockType) -> &[String] {
        self.types
            .get(usize::from(block.0))
            .map_or(&[], |entry| entry.joins.as_slice())
    }

    /// The property an interact swings for type `block` (ADR 0041), by index; `None` for none.
    pub fn type_swing(&self, block: BlockType) -> Option<u8> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.swing)
    }

    /// The face `id`'s block faces (its horizontal `facing`: north is -Z), `None` without one.
    pub fn front_face(&self, id: BlockId) -> Option<Face> {
        self.front_of.get(usize::from(id.0)).copied().flatten()
    }

    /// The state an interact turns `id` into (ADR 0041, the `swing` component): closed opens
    /// away from the player, toward the back when `actor_in_front` (the actor stands on the
    /// side the block faces), else toward the front; open closes. `None` for a block nothing
    /// swings.
    pub fn swung(&self, id: BlockId, actor_in_front: bool) -> Option<BlockId> {
        let block = self.block_type(id)?;
        let property = PropertyId(self.type_swing(block)?);
        let target = match self.value(id, property)? {
            0 if actor_in_front => 2,
            0 => 1,
            _ => 0,
        };
        self.with_property(id, property, target)
    }

    /// What a press does to type `block` (ADR 0041, the `interact` component); `None`: nothing.
    #[must_use]
    pub fn type_interact(&self, block: BlockType) -> Option<&Interact> {
        self.types
            .get(usize::from(block.0))
            .and_then(|entry| entry.interact.as_ref())
    }

    /// `id`'s press when it answers on `face` (`interact`'s `faces`), whether or not it changes
    /// anything from this state.
    #[must_use]
    pub fn interact_on(&self, id: BlockId, face: Face) -> Option<&Interact> {
        let interact = self.type_interact(self.block_type(id)?)?;
        let answers = interact.faces.is_empty()
            || interact
                .faces
                .get(usize::from(self.state_index(id)?))
                .is_some_and(|faces| faces & (1 << face as u8) != 0);
        answers.then_some(interact)
    }

    /// The state a press on `face` turns `id` into (ADR 0041, the `interact` component): one
    /// property changed, the others kept; `id` itself for a press that changes nothing
    /// ([`Interact::NO_PROPERTY`]). `None` when the block does not answer here.
    #[must_use]
    pub fn pressed(&self, id: BlockId, face: Face) -> Option<BlockId> {
        let interact = self.interact_on(id, face)?;
        if interact.property == Interact::NO_PROPERTY {
            return Some(id);
        }
        let property = PropertyId(interact.property);
        let to = *interact.next.get(usize::from(self.value(id, property)?))?;
        self.with_property(id, property, to?.into())
    }

    /// What mining type `block` takes (ADR 0021); `None`: it breaks at once.
    #[must_use]
    pub fn type_mining(&self, block: BlockType) -> Option<&Mining> {
        self.entry(block).and_then(|entry| entry.mining.as_ref())
    }

    /// What mining `id` takes, its type's; `None` also for a block without a type.
    #[must_use]
    pub fn mining(&self, id: BlockId) -> Option<&Mining> {
        self.type_mining(self.state_ref(id)?.block)
    }

    /// What type `block` leaves in its place, as declared (ADR 0033 amendment of 2026-12-23, the
    /// `becomes` component); `None`: nothing.
    #[must_use]
    pub fn type_remains(&self, block: BlockType) -> Option<&Remains> {
        self.entry(block).and_then(|entry| entry.remains.as_ref())
    }

    /// The state `id` leaves in its place when `loss` takes it, air for nothing: the default one
    /// of the block its type names, with, when it `keeps` them, `id`'s value of each property both
    /// blocks have, where the new one has that value too. Whether it stands there is the caller's
    /// to judge.
    #[must_use]
    pub fn left_by(&self, id: BlockId, loss: Loss) -> BlockId {
        self.remaining(id, loss).unwrap_or(BlockId::AIR)
    }

    fn remaining(&self, id: BlockId, loss: Loss) -> Option<BlockId> {
        let from = self.block_type(id)?;
        let remains = self.type_remains(from)?;
        let block = self.type_of(remains.left.get(loss as usize)?.as_ref()?)?;
        if remains.keeps {
            self.like(id, block)
        } else {
            self.default_state(block)
        }
    }

    /// The state of `block` that is as `id` is: its default one, with `id`'s value of each
    /// property both blocks have, where `block` has that value too. `None` for an unknown block.
    #[must_use]
    pub fn like(&self, id: BlockId, block: BlockType) -> Option<BlockId> {
        let from = self.block_type(id)?;
        let mut state = self.default_state(block)?;
        for (slot, property) in (0..).zip(self.properties(from)) {
            let kept = self
                .value_name(id, PropertyId(slot))
                .zip(self.property_id(block, &property.name))
                .and_then(|(value, same)| {
                    let values = &self.properties(block).get(usize::from(same.0))?.values;
                    let value = values.iter().position(|known| known == value)?;
                    self.with_property(state, same, u16::try_from(value).ok()?)
                });
            state = kept.unwrap_or(state);
        }
        Some(state)
    }

    /// Whether `block`'s connected variants are chosen by the cells below and above it (the
    /// `tapered` component).
    #[must_use]
    pub fn type_connects_vertically(&self, block: BlockType) -> bool {
        self.types
            .get(usize::from(block.0))
            .is_some_and(|entry| entry.connects_vertically)
    }

    /// Whether `block`'s sides also connect to full faces (its `connected` component).
    #[must_use]
    pub fn type_connects_full_faces(&self, block: BlockType) -> bool {
        self.types
            .get(usize::from(block.0))
            .is_some_and(|entry| entry.connects_full_faces)
    }
}
