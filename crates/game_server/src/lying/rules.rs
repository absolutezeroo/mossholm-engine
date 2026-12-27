//! What the content says of the stacks that lie in the world (ADR 0091): how long those of each item stay,
//! and which blocks destroy which.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::{LiesFor, LyingItems};
use game_sim::{TICK_HZ, VoxelWorld, fluid_at, touched};
use game_voxel::{Aabb, BlockId, BlockRegistry, SubBlockPos};

use crate::mechanisms::TouchRules;

/// The rules of the packs, by the name of the item.
#[derive(Resource, Default, Debug)]
pub(crate) struct LyingRules {
    touch: Arc<TouchRules>,
    items: BTreeMap<String, OfItem>,
}

#[derive(Default, Debug)]
struct OfItem {
    lasts: Option<LiesFor>,
    survives: BTreeSet<String>,
}

impl LyingRules {
    pub fn new(touch: Arc<TouchRules>, items: &LyingItems) -> Self {
        let of = |(name, rules): (&str, &game_content::items::LyingRules)| {
            let rules = OfItem {
                lasts: rules.lasts,
                survives: rules.survives.clone(),
            };
            (name.to_owned(), rules)
        };
        Self {
            touch,
            items: items.iter().map(of).collect(),
        }
    }

    /// The ticks a stack of `item` lies before it goes, `None` being for ever; `otherwise` when its pack
    /// does not say.
    pub fn lifetime(&self, item: &str, otherwise: Option<u64>) -> Option<u64> {
        match self.items.get(item).and_then(|rules| rules.lasts) {
            Some(LiesFor::S(seconds)) => Some(u64::from(seconds) * u64::from(TICK_HZ)),
            Some(LiesFor::Forever) => None,
            None => otherwise,
        }
    }

    /// Whether what `box_`, whose bottom's middle is at `at`, touches or is in destroys the stacks of `item`.
    /// `None`: those of any that survives nothing.
    pub fn destroys(
        &self,
        (world, blocks): (&VoxelWorld, &BlockRegistry),
        (at, box_): (SubBlockPos, Aabb),
        item: Option<&str>,
    ) -> bool {
        if !self.touch.any_destroys() {
            return false;
        }
        let survives = item
            .and_then(|item| self.items.get(item))
            .map(|rules| &rules.survives);
        let does = |id: BlockId| {
            (self.touch.destroys(id)).is_some_and(|kind| {
                survives.is_none_or(|survives| !self.touch.is_of(kind, survives))
            })
        };
        let fluid = fluid_at(world, blocks, at).flatten();
        let mut found = fluid.is_some_and(does);
        if !found {
            touched(world, blocks, box_, |id| found |= does(id));
        }
        found
    }
}
