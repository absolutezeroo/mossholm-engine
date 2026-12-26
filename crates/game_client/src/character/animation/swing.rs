//! The arm that mines (ADR 0074's action layer): a clip in a loop, its pace fitted so that a
//! contact falls on the tick the block goes, whatever the time it takes.

use super::clips::{Clip, Pose, Skeleton};
use super::first_person::Raised;

/// How near a contact counts as reached, in cycles: less than a frame.
const REACHED: f32 = 0.02;

/// The clip of a swing.
#[derive(Clone, Debug)]
pub struct SwingClip {
    pub clip: Clip,
    /// When it touches, in seconds from its start.
    pub contact: f32,
    /// What its own player sees instead, as long.
    pub first_person: Option<Clip>,
    /// The fastest it is played to be on time, as a multiple of its own speed. Past it the arm lands
    /// late.
    pub fastest: f32,
}

impl SwingClip {
    /// The contact, as a share of the cycle.
    fn contact_share(&self) -> f32 {
        self.contact / self.clip.length()
    }

    /// From `from` (0 to 1), how far to the contact `seconds` from now, in cycles: the number of
    /// swings on the way whose pace is nearest to the clip's own.
    fn cycles_to_contact(&self, from: f32, seconds: f32) -> f32 {
        let contact = self.contact_share();
        let own = seconds / self.clip.length();
        let least = if contact > from { 0.0 } else { 1.0 };
        let cycles = |swings: f32| swings + contact - from;
        let fewer = (own + from - contact).floor().max(least);
        let off = |swings: f32| (cycles(swings) / own).ln().abs();
        cycles(if off(fewer) <= off(fewer + 1.0) {
            fewer
        } else {
            fewer + 1.0
        })
    }
}

/// The block being mined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mined {
    /// Changes at each start, so that the same block mined twice is two starts.
    pub start: u32,
    /// Seconds since then.
    pub elapsed: f32,
    /// Seconds from the start until it goes.
    pub needed: f32,
}

/// The swings of one start.
#[derive(Clone, Copy, Debug)]
struct Fitted {
    start: u32,
    /// Where the clip was then, in cycles.
    from: f32,
    /// Cycles a second.
    pace: f32,
    /// The contact the block goes at, in cycles.
    last: f32,
}

/// How far a character's arm is in its swing, and in the pose.
#[derive(Clone, Debug, Default)]
pub struct Swing {
    /// In cycles of the clip.
    cycle: f32,
    /// How much of the swing shows, from 0 to 1.
    shown: f32,
    fitted: Option<Fitted>,
    /// The contact it still has to reach, in cycles, for a block already gone.
    owed: Option<f32>,
}

impl Swing {
    /// `mined`: what is being mined. `broke`: a block went since the last call. `fades`: seconds
    /// it takes to come in and to go out.
    pub fn advance(
        &mut self,
        seconds: f32,
        mined: Option<Mined>,
        broke: bool,
        swing: &SwingClip,
        fades: (f32, f32),
    ) {
        let (fade_in, fade_out) = fades;
        let length = swing.clip.length();
        if self.shown <= 0.0 && self.owed.is_none() {
            self.cycle = 0.0;
        }
        let showing = if let Some(mined) = mined {
            let fitted = match self.fitted {
                Some(fitted) if fitted.start == mined.start => fitted,
                _ => self.fit(mined, swing),
            };
            self.owed = None;
            self.cycle = fitted.from + mined.elapsed.max(0.0) * fitted.pace;
            true
        } else {
            let before = self.fitted.take();
            if broke {
                self.owed = match before {
                    // Too short a time for the arm: it lands late.
                    Some(fitted) => (self.cycle + REACHED < fitted.last).then_some(fitted.last),
                    None => Some(self.strike(swing, fade_in)),
                };
            }
            if let Some(contact) = self.owed {
                self.cycle = (self.cycle + seconds / length * swing.fastest).min(contact);
                self.owed = (self.cycle < contact).then_some(contact);
                true
            } else {
                // Past the contact it recovers; before, it stays where it is, and strikes nothing.
                if self.cycle.fract() + REACHED >= swing.contact_share() {
                    let end = self.cycle.floor() + 1.0;
                    self.cycle = (self.cycle + seconds / length).min(end - f32::EPSILON * end);
                }
                false
            }
        };
        self.shown = if showing {
            fade(self.shown, seconds, fade_in)
        } else {
            1.0 - fade(1.0 - self.shown, seconds, fade_out)
        };
    }

    /// Fits the swings of a block that starts being mined, from where the arm is: never back.
    fn fit(&mut self, mined: Mined, swing: &SwingClip) -> Fitted {
        let from = self.cycle.fract();
        let needed = mined.needed.max(f32::EPSILON);
        let cycles = swing.cycles_to_contact(from, needed);
        let fitted = Fitted {
            start: mined.start,
            from,
            pace: (cycles / needed).min(swing.fastest / swing.clip.length()),
            last: from + cycles,
        };
        self.fitted = Some(fitted);
        fitted
    }

    /// A block that takes no time went: the contact to reach. An arm at rest comes in just before
    /// it, the block being gone already.
    fn strike(&mut self, swing: &SwingClip, fade_in: f32) -> f32 {
        let contact = swing.contact_share();
        if self.shown <= 0.0 {
            let ahead = fade_in / swing.clip.length() * swing.fastest;
            self.cycle = (contact - ahead).max(0.0);
        }
        let reached = self.cycle.floor() + contact;
        if self.cycle < reached {
            reached
        } else {
            reached + 1.0
        }
    }

    /// How much the arm is the swing's, from 0 to 1: eased, so that it leaves and joins the walk
    /// without a jolt.
    pub fn weight(&self) -> f32 {
        self.shown * self.shown * (3.0 - 2.0 * self.shown)
    }

    /// As [`Self::lay`], for its own player: without a clip of its own, the arm is let go to the one the
    /// others see.
    pub fn raise(&self, skeleton: &Skeleton, swing: &SwingClip, raised: &mut Raised) {
        if let Some(clip) = &swing.first_person {
            let time = self.cycle.fract() * swing.clip.length();
            raised.over(skeleton, clip, time, self.weight());
        } else {
            raised.give_way(self.weight());
        }
    }

    pub fn lay(&self, skeleton: &Skeleton, swing: &SwingClip, pose: &mut Pose) {
        let weight = self.weight();
        if weight > 0.0 {
            let time = self.cycle.fract() * swing.clip.length();
            pose.act(skeleton, &swing.clip, time, weight);
        }
    }
}

/// `shown` after `seconds` more of coming in over `over` seconds; at once when that is 0.
fn fade(shown: f32, seconds: f32, over: f32) -> f32 {
    if over > 0.0 {
        (shown + seconds / over).min(1.0)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests;
