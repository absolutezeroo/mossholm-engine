//! The timed reverts of the content on the world's ids (ADR 0041, the `interact` component's
//! `revert`): which states are owed a change back, to what and after how long; and the states that
//! wait for a rule of theirs (ADR 0058, `after`). The state is the only record of what is owed: a
//! chunk's scan ([`RevertRules::scan`]) finds it again whatever stopped the server.

use std::collections::BTreeMap;

use game_content::blocks::RevertRule;
use game_protocol::Edit;
use game_sim::TICK_HZ;
use game_voxel::{
    BlockId, BlockRegistry, ChunkStorage, LocalPos,
    registry::{Loss, PropertyId},
};

use crate::mechanisms::ResponseRules;

/// What a state is owed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Revert {
    /// The state it goes back to: the same with one property at rest. `None`: what the rules of
    /// its block make of it ([`ResponseRules`]), and again each time that passes.
    pub to: Option<BlockId>,
    /// Ticks after the change that made it, at least 1.
    pub after: u32,
}

/// The states owed a revert, by block id.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RevertRules {
    /// Empty when no state is owed any.
    of: Vec<Option<Revert>>,
}

/// `ms` in ticks, rounded up: never shorter than the pack says.
pub(crate) fn ticks(ms: u32) -> u32 {
    let ticks = (u64::from(ms) * u64::from(TICK_HZ)).div_ceil(1000);
    u32::try_from(ticks).unwrap_or(u32::MAX).max(1)
}

impl RevertRules {
    /// The rules of `content` (each type's `revert`, by type name) on `registry`'s ids. A name
    /// or a value the registry lacks does nothing (the content's loader checked them).
    #[must_use]
    pub fn new(content: &BTreeMap<String, RevertRule>, registry: &BlockRegistry) -> Self {
        let revert = |id: BlockId| {
            let block = registry.block_type(id)?;
            let rule = content.get(registry.type_name(block)?)?;
            let interact = registry.type_interact(block)?;
            let property = PropertyId(interact.property);
            let rest = match &rule.to {
                Some(name) => {
                    let values = &registry
                        .properties(block)
                        .get(usize::from(interact.property))?
                        .values;
                    u16::try_from(values.iter().position(|value| value == name)?).ok()?
                }
                None => registry.value(registry.default_state(block)?, property)?,
            };
            let value = registry.value(id, property)?;
            // Only what a press writes: a value no press gives stays.
            let pressed = interact
                .next
                .iter()
                .flatten()
                .any(|&next| u16::from(next) == value);
            (pressed && value != rest).then_some(Revert {
                to: Some(registry.with_property(id, property, rest)?),
                after: ticks(rule.after_ms),
            })
        };
        Self::from_states(registry.ids().map(revert).collect())
    }

    /// These and the states that wait for one of `rules` (a type has one or the other: the
    /// content's loader checked it).
    #[must_use]
    pub fn and_waits(self, rules: &ResponseRules, registry: &BlockRegistry) -> Self {
        let owed = |id: BlockId| {
            self.of(id).or_else(|| {
                let after = rules.waits(id)?;
                Some(Revert { to: None, after })
            })
        };
        Self::from_states(registry.ids().map(owed).collect())
    }

    /// The states owed a revert, by block id.
    pub(crate) fn from_states(of: Vec<Option<Revert>>) -> Self {
        if of.iter().any(Option::is_some) {
            Self { of }
        } else {
            Self::default()
        }
    }

    /// Whether no state is owed anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// What `block` is owed.
    #[must_use]
    pub fn of(&self, block: BlockId) -> Option<Revert> {
        self.of.get(usize::from(block.0)).copied().flatten()
    }

    /// Whether `edit` of a cell where `held` stands, once accepted, leaves a state owed a revert; a press leaves
    /// `worked` where what is in hand works the block.
    pub(crate) fn owed_after(
        &self,
        registry: &BlockRegistry,
        (edit, worked): (Edit, Option<BlockId>),
        held: Option<BlockId>,
    ) -> bool {
        let written = match edit {
            Edit::Interact { face, expected, .. } => registry.pressed(expected, face).or(worked),
            Edit::Place { block, .. } => Some(block),
            // What the block leaves in its place (ADR 0033).
            Edit::Break { .. } | Edit::BreakPart { .. } => {
                held.map(|held| registry.left_by(held, Loss::Broken))
            }
            Edit::Pour { .. } => held.map(|held| registry.left_by(held, Loss::Washed)),
            Edit::Scoop { .. } => None,
        };
        written.is_some_and(|block| self.of(block).is_some())
    }

    /// The cells of a chunk that enters the world owed a revert, made before a stop or an unload, so
    /// due now, or waiting for a rule of theirs. Off the tick; a chunk whose palette holds no such
    /// state costs no cell read.
    #[must_use]
    pub fn scan(&self, blocks: &ChunkStorage, parts: Option<&ChunkStorage>) -> Vec<LocalPos> {
        if self.is_empty() || !blocks.may_hold(|id| self.of(id).is_some()) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| {
                self.of(blocks.get(at)).is_some()
                    && parts.is_none_or(|parts| parts.get(at) == BlockId::AIR)
            })
            .collect()
    }
}
