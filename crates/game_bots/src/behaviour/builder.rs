//! `builder` stands still and breaks the block under its feet every `edit_interval_ticks`,
//! digging down: edits, `BlockChanged` broadcasts, journal rows and checkpoints.

use game_protocol::Edit;
use game_voxel::BlockPos;

use super::{Act, BotRng, Decide, Seen, Start};

#[derive(Clone, Debug)]
pub struct Builder {
    interval: u64,
    next: u64,
}

impl Decide for Builder {
    fn new(start: &Start) -> Self {
        Self {
            interval: start.edit_interval,
            next: start.first_edit,
        }
    }

    fn decide(&mut self, seen: Seen, _: &mut BotRng, act: &mut Act) {
        let Some(feet) = seen.feet else { return };
        if seen.tick >= self.next {
            self.next = seen.tick + self.interval;
            act.edit = Some(Edit::Break {
                block: BlockPos::new(feet.x, feet.y - 1, feet.z),
            });
        }
    }
}
