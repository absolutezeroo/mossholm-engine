//! `builder` stands still and breaks the block under its feet every `interval_ticks`,
//! digging down: edits, `BlockChanged` broadcasts, journal rows and checkpoints.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::Edit;
use game_sim::EDIT_COOLDOWN_TICKS;
use game_voxel::BlockPos;
use serde::{Deserialize, Serialize};

use super::{Act, BotRng, Check, Decide, Params, Seen, Start};

pub const INTERVAL_TICKS_RANGE: RangeInclusive<u32> = EDIT_COOLDOWN_TICKS..=3_600;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BuilderParams {
    /// Ticks between two edits.
    pub interval_ticks: u32,
}

impl Default for BuilderParams {
    fn default() -> Self {
        Self { interval_ticks: 30 }
    }
}

impl Params for BuilderParams {
    fn check(&self, check: &mut Check<'_>) {
        check.range("interval_ticks", self.interval_ticks, INTERVAL_TICKS_RANGE);
    }

    fn describe(&self, template: Template) -> Template {
        template.field(
            "interval_ticks",
            &format!(
                "Ticks between two of its edits. Range: {} to {}.",
                INTERVAL_TICKS_RANGE.start(),
                INTERVAL_TICKS_RANGE.end()
            ),
            &self.interval_ticks,
        )
    }
}

#[derive(Clone, Debug)]
pub struct Builder {
    interval: u64,
    next: u64,
}

impl Decide for Builder {
    type Params = BuilderParams;

    fn new(start: &Start, params: &BuilderParams) -> Self {
        let interval = u64::from(params.interval_ticks.max(EDIT_COOLDOWN_TICKS));
        Self {
            interval,
            next: start.first(interval),
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, _: &mut BotRng, act: &mut Act<'_>) {
        let Some(feet) = seen.feet else { return };
        let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
        if seen.tick >= self.next && act.edit(Edit::Break { block: below }).is_some() {
            self.next = seen.tick + self.interval;
        }
    }
}
