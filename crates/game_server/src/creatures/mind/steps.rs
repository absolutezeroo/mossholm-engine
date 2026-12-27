//! How a creature does the steps of a deed: how each begins, how it goes on, and when it is over.

use std::collections::BTreeSet;

use game_content::creatures::{Between, Pace};
use game_protocol::MoveInput;
use game_sim::{BodyMotion, TICK_HZ};
use game_voxel::registry::BlockType;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::{Ask, Doing, Draws, FAILED_REST, Mind};
use crate::creatures::rules::{Deed, Step};
use crate::creatures::senses::{Other, apart};
use crate::creatures::way::{Way, Wet, ahead, yaw_to};

/// How near a place counts as there, in units.
const ARRIVED: f32 = SUB_BLOCK_UNITS as f32 / 2.0;
/// Its heading is set again once it is this far off, in 1/65536 of a turn: each time is told to the clients.
const OFF_COURSE: u16 = 1024;
/// The same for one that stands and turns to who it looks at: an eighth of a right angle.
const OFF_LOOK: u16 = 2048;
/// The same for one that flees: away is away, within a third of a right angle.
const OFF_FLIGHT: u16 = 5461;
/// How many ways are looked at for one that is open.
const WAYS_TRIED: usize = 4;
/// The ways one that flees tries, from straight away on, to either side.
const FLIGHTS: [i16; 9] = [
    0, 5461, -5461, 10_923, -10_923, 16_384, -16_384, 21_845, -21_845,
];
/// How often one that looks around turns, in seconds.
const TURNS_S: (f32, f32) = (0.8, 2.5);
/// How long one goes to another before it gives up, or flees before it thinks again.
const PURSUIT: u64 = 60 * TICK_HZ as u64;
const FLIGHT: u64 = 20 * TICK_HZ as u64;
/// How many places are looked at for a block to go to, and how far up and down of its feet each, in blocks.
const PLACES_TRIED: usize = 48;
const PLACES_ASIDE: i32 = 3;

/// What its body does during a step.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Act {
    Stands,
    /// Turns at the tick `next`.
    Looks {
        next: u64,
    },
    LooksAt {
        who: Other,
    },
    /// To `(x, z)`, in units.
    Goes {
        to: (i32, i32),
        pace: Pace,
    },
    /// Until it is `far` blocks away.
    Flees {
        who: Other,
        far: f32,
        pace: Pace,
    },
    /// Until it is `near` blocks away.
    Approaches {
        who: Other,
        near: f32,
        pace: Pace,
    },
}

/// How a step, or a deed, goes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Goes {
    On,
    Done,
    Failed,
}

/// How a step begins.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Begun {
    /// It does this, until the tick there at most.
    Acts(Act, u64),
    /// There was nothing to do, or it is done.
    Done,
    Failed,
}

impl Mind {
    /// Begins the deed `deed`, of the number `index`; `On`: it is at it.
    pub(super) fn begin(
        &mut self,
        index: usize,
        deed: &Deed,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        let mut doing = Doing {
            deed: index,
            step: 0,
            since: ask.now,
            until: 0,
            act: Act::Stands,
        };
        let goes = self.next_step(&mut doing, deed, ask, input);
        if goes == Goes::On {
            self.doing = Some(doing);
        }
        goes
    }

    /// Goes through the steps of `deed` from the one `doing` says, until one takes time.
    fn next_step(
        &mut self,
        doing: &mut Doing,
        deed: &Deed,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        while let Some(step) = deed.steps.get(doing.step) {
            input.buttons = 0;
            match self.begin_step(step, ask, input) {
                Begun::Acts(act, until) => {
                    (doing.act, doing.until) = (act, until);
                    return Goes::On;
                }
                Begun::Done => doing.step += 1,
                Begun::Failed => return Goes::Failed,
            }
        }
        Goes::Done
    }

    /// The deed it is at, one more look at it.
    pub(super) fn go_on(
        &mut self,
        doing: &mut Doing,
        deed: &Deed,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        let goes = if doing.until <= ask.now {
            match doing.act {
                Act::Stands | Act::Looks { .. } | Act::LooksAt { .. } | Act::Flees { .. } => {
                    Goes::Done
                }
                Act::Goes { .. } | Act::Approaches { .. } => Goes::Failed,
            }
        } else {
            self.go_on_at(&mut doing.act, ask, input)
        };
        if goes != Goes::Done {
            return goes;
        }
        doing.step += 1;
        self.next_step(doing, deed, ask, input)
    }

    /// The step it is at, one more look at it.
    fn go_on_at(&mut self, act: &mut Act, ask: &Ask<'_>, input: &mut MoveInput) -> Goes {
        let at = ask.state.pos;
        match act {
            // Out of the fluid first.
            Act::Stands | Act::Looks { .. } | Act::LooksAt { .. } if ask.wet == Wet::Swims => {
                Goes::Failed
            }
            Act::Stands => Goes::On,
            Act::Looks { next } => {
                if *next <= ask.now {
                    input.yaw = self.draws.yaw();
                    *next = ask.now + self.draws.ticks(TURNS_S);
                }
                Goes::On
            }
            Act::LooksAt { who } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Done;
                };
                turn(input, towards(at, known.met.feet), OFF_LOOK);
                Goes::On
            }
            Act::Goes { to, pace } => {
                let (x, z) = (to.0.saturating_sub(at.x), to.1.saturating_sub(at.z));
                if (x as f32).hypot(z as f32) <= ARRIVED {
                    return Goes::Done;
                }
                go(ask, input, Some(yaw_to(x, z)), *pace)
            }
            Act::Approaches { who, near, pace } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Failed;
                };
                if apart(known.met.feet, at) <= *near {
                    return Goes::Done;
                }
                go(ask, input, towards(at, known.met.feet), *pace)
            }
            Act::Flees { who, far, pace } => {
                let Some(known) = self.inner.knows(*who) else {
                    return Goes::Done;
                };
                if apart(known.met.feet, at) >= *far {
                    return Goes::Done;
                }
                flee(ask, input, known.met.feet, *pace)
            }
        }
    }

    fn begin_step(&mut self, step: &Step, ask: &Ask<'_>, input: &mut MoveInput) -> Begun {
        let now = ask.now;
        let at = ask.state.pos;
        let begun = |goes: Goes, act: Act, until: u64| match goes {
            Goes::On => Begun::Acts(act, until),
            Goes::Done => Begun::Done,
            Goes::Failed => Begun::Failed,
        };
        let lasting = |draws: &mut Draws, s: &Between| now + draws.ticks((s.least, s.most));
        match step {
            Step::Stand { s } | Step::Act { s, .. } => {
                Begun::Acts(Act::Stands, lasting(&mut self.draws, s))
            }
            Step::LookAround { s } => {
                let until = lasting(&mut self.draws, s);
                input.yaw = self.draws.yaw();
                let next = now + self.draws.ticks(TURNS_S);
                Begun::Acts(Act::Looks { next }, until)
            }
            Step::LookAt { who, s } => {
                let until = lasting(&mut self.draws, s);
                let Some(known) = self.inner.find(who, ask) else {
                    return Begun::Failed;
                };
                turn(input, towards(at, known.met.feet), 0);
                let who = known.met.who;
                Begun::Acts(Act::LooksAt { who }, until)
            }
            Step::Wander { within, pace } => {
                let Some((yaw, far)) = self.way_out(ask, *within, *pace) else {
                    return Begun::Failed;
                };
                let (east, south) = ahead(yaw, far);
                let to = (at.x.saturating_add(east), at.z.saturating_add(south));
                input.yaw = yaw;
                input.buttons = held_for(*pace);
                let pace = *pace;
                Begun::Acts(Act::Goes { to, pace }, now + takes(ask, far, pace))
            }
            Step::GoTo {
                blocks,
                within,
                pace,
            } => {
                if ask.around.stands_on(at, blocks) {
                    return Begun::Done;
                }
                let Some((yaw, to)) = self.place_of(ask, blocks, *within, *pace) else {
                    return Begun::Failed;
                };
                input.yaw = yaw;
                input.buttons = held_for(*pace);
                let far = SubBlockPos::new(to.0, at.y, to.1);
                let far = (apart(at, far) * SUB_BLOCK_UNITS as f32) as i32;
                let pace = *pace;
                Begun::Acts(Act::Goes { to, pace }, now + takes(ask, far, pace))
            }
            Step::Approach { who, stops, pace } => {
                let Some(known) = self.inner.find(who, ask) else {
                    return Begun::Failed;
                };
                let (who, feet) = (known.met.who, known.met.feet);
                if apart(feet, at) <= *stops {
                    return Begun::Done;
                }
                let act = Act::Approaches {
                    who,
                    near: *stops,
                    pace: *pace,
                };
                let goes = go(ask, input, towards(at, feet), *pace);
                begun(goes, act, now + PURSUIT)
            }
            Step::Flee { from, to, pace } => {
                let Some(known) = self.inner.find(from, ask) else {
                    return Begun::Failed;
                };
                let (who, feet) = (known.met.who, known.met.feet);
                if apart(feet, at) >= *to {
                    return Begun::Done;
                }
                let act = Act::Flees {
                    who,
                    far: *to,
                    pace: *pace,
                };
                begun(flee(ask, input, feet, *pace), act, now + FLIGHT)
            }
            Step::Adds { gauge, amount } => {
                let gauges = &ask.rules.gauges;
                gauges.add(&mut self.inner.needs, *gauge, *amount, now);
                Begun::Done
            }
        }
    }

    /// A heading that is open where it begins, and how far to go that way, in units.
    fn way_out(&mut self, ask: &Ask<'_>, within: f32, pace: Pace) -> Option<(u16, i32)> {
        (0..WAYS_TRIED).find_map(|_| {
            let yaw = self.draws.yaw();
            // No shorter than a third of it: a step of nothing is no walk.
            let far = within * (1.0 + 2.0 * self.draws.share()) / 3.0;
            let far = (far * SUB_BLOCK_UNITS as f32) as i32;
            let way = ask.around.way(ask.state, yaw, pace, ask.wet);
            (way != Way::Shut).then_some((yaw, far))
        })
    }

    /// The nearest it finds of the `kinds` of blocks, `within` blocks around it, whose way is open where it
    /// begins: the heading, and the middle of its cell. It looks at places drawn, not at all of them.
    fn place_of(
        &mut self,
        ask: &Ask<'_>,
        kinds: &BTreeSet<BlockType>,
        within: f32,
        pace: Pace,
    ) -> Option<(u16, (i32, i32))> {
        let at = ask.state.pos;
        let mut found = Vec::new();
        for _ in 0..PLACES_TRIED {
            // The root spreads them evenly: as many far as near, for the room there is.
            let far = within * self.draws.share().sqrt();
            let (east, south) = ahead(self.draws.yaw(), (far * SUB_BLOCK_UNITS as f32) as i32);
            let there =
                SubBlockPos::new(at.x.saturating_add(east), at.y, at.z.saturating_add(south));
            found.extend(ask.around.floor_of(there.block(), kinds, PLACES_ASIDE));
        }
        let mut found: Vec<_> = (found.into_iter())
            .map(|feet| (apart(at, feet), (feet.x, feet.z)))
            .collect();
        found.sort_by(|(far, one), (farther, other)| far.total_cmp(farther).then(one.cmp(other)));
        found.dedup_by(|(_, one), (_, other)| one == other);
        found.into_iter().take(WAYS_TRIED).find_map(|(_, to)| {
            let (x, z) = (to.0.saturating_sub(at.x), to.1.saturating_sub(at.z));
            let yaw = yaw_to(x, z);
            let way = ask.around.way(ask.state, yaw, pace, ask.wet);
            (way != Way::Shut).then_some((yaw, to))
        })
    }
}

/// The heading from `at` to `there`; `None` right over or under it.
fn towards(at: SubBlockPos, there: SubBlockPos) -> Option<u16> {
    let (x, z) = (there.x.saturating_sub(at.x), there.z.saturating_sub(at.z));
    ((x, z) != (0, 0)).then(|| yaw_to(x, z))
}

/// How far `to` is from the heading `yaw`, whichever way.
fn off(to: u16, yaw: u16) -> u16 {
    to.wrapping_sub(yaw).cast_signed().unsigned_abs()
}

/// Turns it `to` there once it is more than `least` off.
fn turn(input: &mut MoveInput, to: Option<u16>, least: u16) {
    if let Some(to) = to
        && off(to, input.yaw) > least
    {
        input.yaw = to;
    }
}

/// Goes on at `pace`, `to` that heading if any.
fn go(ask: &Ask<'_>, input: &mut MoveInput, to: Option<u16>, pace: Pace) -> Goes {
    // In the air it holds what it held: a jump is not judged half way.
    if ask.wet == Wet::Dry && !ask.state.movement.on_ground {
        return Goes::On;
    }
    turn(input, to, OFF_COURSE);
    if hold(ask, input, pace) {
        Goes::On
    } else {
        Goes::Failed
    }
}

/// Holds the keys that go on the way it heads for at `pace`; `false`: it is shut.
fn hold(ask: &Ask<'_>, input: &mut MoveInput, pace: Pace) -> bool {
    let held = input.buttons;
    let way = ask.around.way(ask.state, input.yaw, pace, ask.wet);
    if way == Way::Shut {
        return false;
    }
    input.buttons = held_for(pace);
    // Let go first when it still holds it: a jump begins as the key goes down.
    if way == Way::Jump && held & MoveInput::JUMP == 0 {
        input.buttons |= MoveInput::JUMP;
    }
    true
}

/// Runs from `feet`: straight away, or to the nearest side that is open.
fn flee(ask: &Ask<'_>, input: &mut MoveInput, feet: SubBlockPos, pace: Pace) -> Goes {
    if ask.wet == Wet::Dry && !ask.state.movement.on_ground {
        return Goes::On;
    }
    // On top of it, any way is away.
    let away = towards(feet, ask.state.pos).unwrap_or(input.yaw);
    let goes = input.buttons & MoveInput::FORWARD != 0;
    if goes && off(away, input.yaw) <= OFF_FLIGHT && hold(ask, input, pace) {
        return Goes::On;
    }
    for aside in FLIGHTS {
        input.yaw = away.wrapping_add_signed(aside);
        if hold(ask, input, pace) {
            return Goes::On;
        }
    }
    Goes::Failed
}

/// The most ticks a way of `far` units takes at `pace`: twice what it should, and three times in a fluid. Past
/// it, it is stuck.
fn takes(ask: &Ask<'_>, far: i32, pace: Pace) -> u64 {
    let speed = pace_of(ask.around.body, pace).max(1);
    let slow = if ask.wet == Wet::Swims { 3 } else { 2 };
    u64::from(far.unsigned_abs() / speed.unsigned_abs()) * slow + FAILED_REST
}

/// The keys held to go somewhere at `pace`.
fn held_for(pace: Pace) -> u8 {
    match pace {
        Pace::Walk => MoveInput::FORWARD,
        Pace::Run => MoveInput::FORWARD | MoveInput::SPRINT,
    }
}

/// The speed `body` comes to at `pace` on ordinary ground, in units per tick.
pub(in crate::creatures) fn pace_of(body: &BodyMotion, pace: Pace) -> i32 {
    const WHOLE: i64 = 1 << 16;
    let accel = match pace {
        Pace::Walk => body.walk.accel,
        Pace::Run => body.walk.sprint_accel,
    };
    // What it adds in a tick over what it loses of it.
    let lost = (WHOLE - i64::from(body.walk.momentum)).max(1);
    i32::try_from(i64::from(accel) * WHOLE / lost).unwrap_or(i32::MAX)
}
