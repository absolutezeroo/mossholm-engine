//! What a creature decides by itself (ADR 0097): which of its deeds it does, and the input its body is moved
//! by while it does it. A mind reads the world and writes a [`MoveInput`], nothing else.
//!
//! It thinks only when it said it would ([`Thought::next`]): when a deed is over, now and then while it goes
//! somewhere, and when something woke it.

use game_content::creatures::{Deed, Pace, Step};
use game_protocol::MoveInput;
use game_sim::{BodyMotion, PlayerState, TICK_HZ};
use game_voxel::SUB_BLOCK_UNITS;
use game_worldgen::splitmix64;

use super::way::{Around, Way, Wet, ahead, yaw_to};

/// Every how many ticks one that goes somewhere looks where it is going.
pub(super) const LOOKS_EVERY: u64 = 4;
/// The same for one whose body moves by itself: it falls, or drifts.
const FELT_EVERY: u64 = 10;
/// How long one waits that finds nothing to do.
const IDLE: u64 = 20;
/// The rest after a deed that did not come to its end, at least: what cannot be done is not tried at every
/// tick.
const FAILED_REST: u64 = 2 * TICK_HZ as u64;
/// How near a place counts as there, in units.
const ARRIVED: f32 = SUB_BLOCK_UNITS as f32 / 2.0;
/// Its heading is set again once it is this far off, in 1/65536 of a turn: each time is told to the clients.
const OFF_COURSE: u16 = 1024;
/// How many ways are looked at for one that is open.
const WAYS_TRIED: usize = 4;
/// How often one that looks around turns, in seconds.
const TURNS_S: (f32, f32) = (0.8, 2.5);

/// Numbers drawn one after the other, a row of its own for each creature.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Draws(u64);

impl Draws {
    pub fn new(seed: u64) -> Self {
        Self(splitmix64(seed))
    }

    fn next(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }

    /// From 0 to 1, 1 excluded.
    fn share(&mut self) -> f32 {
        // 24 bits: what an `f32` holds exactly.
        (self.next() >> 40) as f32 / (1_u32 << 24) as f32
    }

    /// Between two lengths of time in seconds, in ticks, one at least.
    fn ticks(&mut self, (least, most): (f32, f32)) -> u64 {
        let s = least + (most - least) * self.share();
        ticks(s).max(1)
    }

    fn yaw(&mut self) -> u16 {
        // The high bits: `as` keeps the low ones of what is left.
        (self.next() >> 48) as u16
    }
}

fn ticks(s: f32) -> u64 {
    // `as` saturates, and makes 0 of what is no number.
    (s * TICK_HZ as f32).round() as u64
}

/// What it is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Doing {
    /// Among the deeds of its kind.
    deed: usize,
    /// The tick it is over, done or not.
    until: u64,
    act: Act,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Stands,
    /// Turns at the tick `next`.
    Looks {
        next: u64,
    },
    /// To `(x, z)`, in units.
    Goes {
        to: (i32, i32),
        pace: Pace,
    },
}

/// How a deed goes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Goes {
    On,
    Done,
    Failed,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Mind {
    doing: Option<Doing>,
    /// The tick each deed may be begun again at, in the order of its kind.
    rests: Vec<u64>,
    draws: Draws,
}

/// What a mind came to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Thought {
    pub input: MoveInput,
    /// When it is to think again, unless something wakes it before.
    pub next: u64,
}

impl Mind {
    pub fn new(seed: u64) -> Self {
        Self {
            doing: None,
            rests: Vec::new(),
            draws: Draws::new(seed),
        }
    }

    /// What a creature that may do `does` does from the tick `now` on, its body in `state` and holding
    /// `input`; `moves`: whether its body is being moved.
    pub fn think(
        &mut self,
        does: &[Deed],
        around: &Around<'_>,
        (state, input): (&PlayerState, MoveInput),
        (now, moves): (u64, bool),
    ) -> Thought {
        self.rests.resize(does.len(), 0);
        let Some(wet) = around.wet(state.pos) else {
            // Beside what is not loaded: it is stopped there too.
            let next = now + FELT_EVERY;
            return Thought { input, next };
        };
        let mut input = input;
        if let Some(mut doing) = self.doing {
            let goes = if doing.until <= now {
                match doing.act {
                    Act::Stands | Act::Looks { .. } => Goes::Done,
                    Act::Goes { .. } => Goes::Failed,
                }
            } else {
                self.go_on(&mut doing, around, (state, &mut input), (now, wet))
            };
            self.doing = (goes == Goes::On).then_some(doing);
            if goes != Goes::On {
                self.rest(does, doing.deed, goes, now);
            }
        }
        if self.doing.is_none() {
            input.buttons = 0;
            self.begin(does, around, (state, &mut input), (now, wet));
        }
        if wet == Wet::Swims {
            input.buttons |= MoveInput::JUMP;
        }
        let next = match self.doing {
            Some(doing) => match doing.act {
                Act::Stands => doing.until,
                Act::Looks { next } => next.min(doing.until),
                Act::Goes { .. } => doing.until.min(now + LOOKS_EVERY),
            },
            None => now + IDLE,
        };
        let next = if moves {
            next.min(now + FELT_EVERY)
        } else {
            next
        };
        Thought {
            input,
            next: next.max(now + 1),
        }
    }

    /// The deed it is at, one more look at it.
    fn go_on(
        &mut self,
        doing: &mut Doing,
        around: &Around<'_>,
        (state, input): (&PlayerState, &mut MoveInput),
        (now, wet): (u64, Wet),
    ) -> Goes {
        match &mut doing.act {
            // Out of the fluid first, if it may.
            Act::Stands | Act::Looks { .. } if wet == Wet::Swims => Goes::Done,
            Act::Stands => Goes::On,
            Act::Looks { next } => {
                if *next <= now {
                    input.yaw = self.draws.yaw();
                    *next = now + self.draws.ticks(TURNS_S);
                }
                Goes::On
            }
            Act::Goes { to, pace } => {
                let (x, z) = (to.0 - state.pos.x, to.1 - state.pos.z);
                if (x as f32).hypot(z as f32) <= ARRIVED {
                    return Goes::Done;
                }
                // In the air it holds what it held: a jump is not judged half way.
                if wet == Wet::Dry && !state.movement.on_ground {
                    return Goes::On;
                }
                let straight = yaw_to(x, z);
                let off = straight.wrapping_sub(input.yaw).cast_signed();
                if off.unsigned_abs() > OFF_COURSE {
                    input.yaw = straight;
                }
                let held = input.buttons;
                input.buttons = held_for(*pace);
                match around.way(state, input.yaw, *pace, wet) {
                    Way::Open => {}
                    // Let go first when it still holds it: a jump begins as the key goes down.
                    Way::Jump if held & MoveInput::JUMP != 0 => {}
                    Way::Jump => input.buttons |= MoveInput::JUMP,
                    Way::Shut => return Goes::Failed,
                }
                Goes::On
            }
        }
    }

    /// The deed `deed` is over: when it may be begun again.
    fn rest(&mut self, does: &[Deed], deed: usize, how: Goes, now: u64) {
        let again = (does.get(deed).and_then(|deed| deed.again_s))
            .map_or(0, |again| ticks(again.at(self.draws.share())));
        let rest = if how == Goes::Failed {
            again.max(FAILED_REST)
        } else {
            again
        };
        if let Some(until) = self.rests.get_mut(deed) {
            *until = now + rest;
        }
    }

    /// Begins one of the deeds it may do now, if it can.
    fn begin(
        &mut self,
        does: &[Deed],
        around: &Around<'_>,
        (state, input): (&PlayerState, &mut MoveInput),
        (now, wet): (u64, Wet),
    ) {
        let Some(picked) = self.pick(does, (now, wet)) else {
            return;
        };
        let Some(deed) = does.get(picked) else {
            return;
        };
        let (until, act) = match deed.step {
            Step::Stand { s } => {
                let until = now + self.draws.ticks((s.least, s.most));
                (until, Act::Stands)
            }
            Step::LookAround { s } => {
                let until = now + self.draws.ticks((s.least, s.most));
                input.yaw = self.draws.yaw();
                let next = now + self.draws.ticks(TURNS_S);
                (until, Act::Looks { next })
            }
            Step::Wander { within, pace } => {
                let Some((yaw, far)) = self.way_out(around, (state, wet), within, pace) else {
                    self.rest(does, picked, Goes::Failed, now);
                    return;
                };
                input.yaw = yaw;
                input.buttons = held_for(pace);
                let (east, south) = ahead(yaw, far);
                let to = (
                    state.pos.x.saturating_add(east),
                    state.pos.z.saturating_add(south),
                );
                // Twice what the way takes at its pace, and three times in a fluid: past it, it is stuck.
                let speed = pace_of(around.body, pace).max(1);
                let slow = if wet == Wet::Swims { 3 } else { 2 };
                let takes = u64::from(far.unsigned_abs() / speed.unsigned_abs());
                let until = now + takes * slow + FAILED_REST;
                (until, Act::Goes { to, pace })
            }
        };
        self.doing = Some(Doing {
            deed: picked,
            until,
            act,
        });
    }

    /// Which deed it begins: of the highest rank among those rested, one drawn by its weight. One that swims
    /// goes somewhere, rested or not, if any of its deeds does.
    fn pick(&mut self, does: &[Deed], (now, wet): (u64, Wet)) -> Option<usize> {
        let goes = |deed: &Deed| matches!(deed.step, Step::Wander { .. });
        let away = wet == Wet::Swims && does.iter().any(goes);
        let may: Vec<(usize, &Deed)> = (does.iter().enumerate().zip(&self.rests))
            .filter(|((_, deed), until)| if away { goes(deed) } else { **until <= now })
            .map(|(deed, _)| deed)
            .collect();
        let highest = may.iter().map(|(_, deed)| deed.rank).max()?;
        let of_rank = || may.iter().filter(|(_, deed)| deed.rank == highest);
        let all: f32 = of_rank().map(|(_, deed)| deed.weight).sum();
        let mut drawn = self.draws.share() * all;
        let mut last = None;
        for (index, deed) in of_rank() {
            last = Some(*index);
            drawn -= deed.weight;
            if drawn < 0.0 {
                break;
            }
        }
        last
    }

    /// A heading that is open where it begins, and how far to go that way, in units.
    fn way_out(
        &mut self,
        around: &Around<'_>,
        (state, wet): (&PlayerState, Wet),
        within: f32,
        pace: Pace,
    ) -> Option<(u16, i32)> {
        (0..WAYS_TRIED).find_map(|_| {
            let yaw = self.draws.yaw();
            // No shorter than a third of it: a step of nothing is no walk.
            let far = within * (1.0 + 2.0 * self.draws.share()) / 3.0;
            let far = (far * SUB_BLOCK_UNITS as f32) as i32;
            (around.way(state, yaw, pace, wet) != Way::Shut).then_some((yaw, far))
        })
    }
}

/// The keys held to go somewhere at `pace`.
fn held_for(pace: Pace) -> u8 {
    match pace {
        Pace::Walk => MoveInput::FORWARD,
        Pace::Run => MoveInput::FORWARD | MoveInput::SPRINT,
    }
}

/// The speed `body` comes to at `pace` on ordinary ground, in units per tick.
pub(super) fn pace_of(body: &BodyMotion, pace: Pace) -> i32 {
    const WHOLE: i64 = 1 << 16;
    let accel = match pace {
        Pace::Walk => body.walk.accel,
        Pace::Run => body.walk.sprint_accel,
    };
    // What it adds in a tick over what it loses of it.
    let lost = (WHOLE - i64::from(body.walk.momentum)).max(1);
    i32::try_from(i64::from(accel) * WHOLE / lost).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests;
