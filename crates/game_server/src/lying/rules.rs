//! What the content says of the stacks that lie in the world (ADR 0091): how long those of each item stay,
//! which blocks destroy which, when and from how far players pick them up, and how near two alike join.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::{
    JOINS_WITHIN, LiesFor, LyingItems, TAKEN_AFTER_MS, TAKEN_WITHIN, THROWER_WAITS_MS,
};
use game_sim::{TICK_HZ, VoxelWorld, fluid_at, touched};
use game_voxel::{Aabb, BlockId, BlockRegistry, SubBlockPos};

use crate::mechanisms::TouchRules;
use crate::ticks::ticks_of_ms;

/// When and from how far the stacks of an item are picked up, as the server counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Taking {
    /// The ticks before anybody picks up one that came to the ground.
    pub after: u64,
    /// The ticks before who threw it does: never fewer than [`Self::after`].
    pub thrower_after: u64,
    /// How far around a player's box, in units; half as much above and below.
    pub within: i32,
    /// Whether blocks that gather pick it up.
    pub gathered: bool,
}

impl Taking {
    fn of(rules: &game_content::items::LyingRules) -> Self {
        // No wait is none, where `ticks_of_ms` never counts less than one tick.
        let ticks = |ms: u32| {
            if ms == 0 {
                0
            } else {
                u64::from(ticks_of_ms(ms))
            }
        };
        let after = ticks(rules.taken_after_s.unwrap_or(TAKEN_AFTER_MS));
        let more = ticks(rules.thrower_waits_s.unwrap_or(THROWER_WAITS_MS));
        Self {
            after,
            thrower_after: after.saturating_add(more),
            within: rules.taken_within.unwrap_or(TAKEN_WITHIN),
            gathered: rules.gathered.unwrap_or(true),
        }
    }
}

/// Of an item whose pack says nothing.
impl Default for Taking {
    fn default() -> Self {
        Self::of(&game_content::items::LyingRules::default())
    }
}

/// The rules of the packs, by the name of the item.
#[derive(Resource, Default, Debug)]
pub(crate) struct LyingRules {
    touch: Arc<TouchRules>,
    items: BTreeMap<String, OfItem>,
    /// The furthest any item says it is picked up from, in units; 0 when none does.
    furthest: i32,
}

#[derive(Debug)]
struct OfItem {
    lasts: Option<LiesFor>,
    survives: BTreeSet<String>,
    taking: Taking,
    joins_within: i32,
}

impl LyingRules {
    pub fn new(touch: Arc<TouchRules>, items: &LyingItems) -> Self {
        let of = |(name, rules): (&str, &game_content::items::LyingRules)| {
            let rules = OfItem {
                lasts: rules.lasts,
                survives: rules.survives.clone(),
                taking: Taking::of(rules),
                joins_within: rules.joins_within.unwrap_or(JOINS_WITHIN),
            };
            (name.to_owned(), rules)
        };
        let items: BTreeMap<String, OfItem> = items.iter().map(of).collect();
        let within = items.values().map(|rules| rules.taking.within);
        Self {
            touch,
            furthest: within.max().unwrap_or(0),
            items,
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

    /// When and from how far a stack of `item` is picked up.
    pub fn taking(&self, item: &str) -> Taking {
        (self.items.get(item)).map_or_else(Taking::default, |rules| rules.taking)
    }

    /// How far around a stack of `item` that comes to rest another like it is joined, in units; `None`: none is.
    pub fn joins_within(&self, item: &str) -> Option<i32> {
        let within = (self.items.get(item)).map_or(JOINS_WITHIN, |rules| rules.joins_within);
        (within > 0).then_some(within)
    }

    /// How far around a player any stack may be picked up, in units: where to look for them. Every player looks that far
    /// at every tick, so one item picked up from far away makes the look dearer for all: up to ten cells a side rather than
    /// four at the most a pack may say, and only near chunks where something lies.
    pub fn furthest(&self) -> i32 {
        self.furthest.max(TAKEN_WITHIN)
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
