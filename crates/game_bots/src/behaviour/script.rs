//! `script` stands where it first settles and does the steps its scenario writes down, in cells
//! counted from its feet: first some once, then others again and again. A mechanism that an edit
//! starts (a fall, a push, a block that answers its neighbours) needs a scenario file, not a new
//! behaviour.
//!
//! It sees no world. The steps make the ground they need themselves (a pit whose floor and walls
//! are the land's own); where the land does not allow one, the server refuses it and the script
//! goes on: the counts say how many.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::{Edit, PlaceAim};
use game_sim::EDIT_COOLDOWN_TICKS;
use game_voxel::{BlockPos, Face, registry::is_valid_name};
use serde::{Deserialize, Serialize};

use super::{Act, BotRng, Check, Decide, Params, Seen, Start};

const INTERVAL_TICKS_RANGE: RangeInclusive<u32> = EDIT_COOLDOWN_TICKS..=3_600;
const MAX_STEPS: usize = 512;
/// Cells between its feet and what it edits, along each axis, at most: the server checks its real
/// reach.
const MAX_OFFSET: i32 = 6;
const MAX_WAIT_TICKS: u32 = 3_600;
/// Ticks in one cell after which it takes itself to have landed where it joined.
const SETTLED_TICKS: u64 = 30;

/// One thing it does. Cells are (x, y, z) from the cell its feet settled in, which stays the same
/// cell when it digs under itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// Places `block` in the cell `at`, on top of the one below it.
    Place {
        block: String,
        at: [i32; 3],
        /// Where it looks: quarter turns from -Z, counter-clockwise seen from above.
        #[serde(default)]
        turn: u8,
    },
    Break([i32; 3]),
    /// Lets this many ticks pass.
    Wait(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScriptParams {
    pub interval_ticks: u32,
    pub first: Vec<Step>,
    pub then: Vec<Step>,
}

impl Default for ScriptParams {
    fn default() -> Self {
        Self {
            interval_ticks: 10,
            first: Vec::new(),
            then: Vec::new(),
        }
    }
}

impl Params for ScriptParams {
    fn check(&self, check: &mut Check<'_>) {
        check.range("interval_ticks", self.interval_ticks, INTERVAL_TICKS_RANGE);
        for (field, steps) in [("first", &self.first), ("then", &self.then)] {
            if steps.len() > MAX_STEPS {
                check.refuse(field, &format!("at most {MAX_STEPS} steps"));
            }
            let near = |at: &[i32; 3]| {
                at.iter()
                    .all(|along| (-MAX_OFFSET..=MAX_OFFSET).contains(along))
            };
            let right = |step: &Step| match step {
                Step::Place { block, at, turn } => is_valid_name(block) && near(at) && *turn < 4,
                Step::Break(at) => near(at),
                Step::Wait(ticks) => (1..=MAX_WAIT_TICKS).contains(ticks),
            };
            if let Some(wrong) = steps.iter().position(|step| !right(step)) {
                check.refuse(
                    field,
                    &format!(
                        "blocks named `ns:block`, cells within {MAX_OFFSET} of its feet, turns 0 \
                         to 3 and waits of 1 to {MAX_WAIT_TICKS} ticks (step {})",
                        wrong + 1
                    ),
                );
            }
        }
    }

    fn describe(&self, template: Template) -> Template {
        template
            .field(
                "interval_ticks",
                &format!(
                    "Ticks between two steps. Range: {} to {}.",
                    INTERVAL_TICKS_RANGE.start(),
                    INTERVAL_TICKS_RANGE.end()
                ),
                &self.interval_ticks,
            )
            .field(
                "first",
                "What it does once, where it settled. Cells are (x, y, z) from its feet:\n\
                 place(block: \"ns:block\", at: (1, 0, 0), turn: 0), on the cell below, looking\n\
                 that many quarter turns from -Z, counter-clockwise; break((0, -1, 0));\n\
                 wait(30), in ticks.",
                &self.first,
            )
            .field(
                "then",
                "What it does after that, again and again.",
                &self.then,
            )
    }

    fn blocks(&self) -> Vec<String> {
        let steps = self.first.iter().chain(&self.then);
        steps
            .filter_map(|step| match step {
                Step::Place { block, .. } => Some(block.clone()),
                Step::Break(_) | Step::Wait(_) => None,
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Script {
    first: Vec<Step>,
    then: Vec<Step>,
    interval: u64,
    /// Ticks between settling and its first step, so that the bots do not all act in one tick.
    delay: u64,
    /// The cell of its feet, and since when.
    cell: Option<(u64, BlockPos)>,
    /// The cell it settled in.
    origin: Option<BlockPos>,
    /// Steps done, and the tick of the next one.
    done: usize,
    next: u64,
}

impl Script {
    /// Where it settled, from the tick it did.
    fn settled(&mut self, tick: u64, feet: BlockPos) -> Option<BlockPos> {
        if self.origin.is_none() {
            match self.cell {
                Some((since, cell)) if cell == feet => {
                    if tick - since >= SETTLED_TICKS {
                        self.origin = Some(feet);
                        self.next = tick + self.delay;
                    }
                }
                _ => self.cell = Some((tick, feet)),
            }
        }
        self.origin
    }

    fn step(&self) -> Option<&Step> {
        self.first.get(self.done).or_else(|| {
            let after = self.done.checked_sub(self.first.len())?;
            self.then.get(after.checked_rem(self.then.len())?)
        })
    }
}

impl Decide for Script {
    type Params = ScriptParams;

    fn new(start: &Start, params: &ScriptParams) -> Self {
        let interval = u64::from(params.interval_ticks.max(EDIT_COOLDOWN_TICKS));
        Self {
            first: params.first.clone(),
            then: params.then.clone(),
            interval,
            delay: start.first(interval),
            cell: None,
            origin: None,
            done: 0,
            next: 0,
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, _: &mut BotRng, act: &mut Act<'_>) {
        let Some(feet) = seen.feet else { return };
        let Some(origin) = self.settled(seen.tick, feet) else {
            return;
        };
        if seen.tick < self.next {
            return;
        }
        let Some(step) = self.step() else { return };
        let mut pause = self.interval;
        match step {
            Step::Place { block, at, turn } => {
                // One that the server's content does not have was told when the bot joined.
                if let Some(&block) = seen.named.get(block) {
                    let [x, y, z] = *at;
                    act.edit(Edit::Place {
                        against: cell(origin, [x, y - 1, z]),
                        face: Face::PosY,
                        block,
                        aim: PlaceAim {
                            yaw: u16::from(*turn) * 0x4000,
                            ..PlaceAim::at_face_centre(Face::PosY)
                        },
                    });
                }
            }
            Step::Break(at) => {
                let block = cell(origin, *at);
                act.edit(Edit::Break { block });
            }
            Step::Wait(ticks) => pause = u64::from(*ticks),
        }
        self.done += 1;
        self.next = seen.tick + pause;
    }
}

fn cell(origin: BlockPos, [x, y, z]: [i32; 3]) -> BlockPos {
    BlockPos::new(
        origin.x.saturating_add(x),
        origin.y.saturating_add(y),
        origin.z.saturating_add(z),
    )
}
