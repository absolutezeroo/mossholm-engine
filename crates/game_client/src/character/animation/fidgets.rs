//! The small things a creature does by itself now and then (`fidgets` of its look, ADR 0096): each a clip that is played once,
//! at times drawn for this one creature. They are seen alone: no server knows of them, and two players see them at different times.

use std::sync::Arc;

use game_content::creature_looks::Between;

use super::clips::{Clip, Pose};

/// Cut short, one is gone within this many seconds.
const CUT: f32 = 0.2;

/// A fidget as it is played.
#[derive(Clone, Debug)]
pub(super) struct PlayedFidget {
    pub clip: Clip,
    /// Seconds to come in, and to go, within the clip.
    pub fade: f32,
    pub every: Between,
    /// Whatever the creature does, over its steps too.
    pub moving: bool,
}

impl PlayedFidget {
    /// How far in it is `time` seconds after its start, from 0 to 1.
    fn shown(&self, time: f32) -> f32 {
        // No longer than half of it, or it would never be all the way in.
        let fade = self.fade.min(self.clip.length() / 2.0);
        if fade <= 0.0 {
            return 1.0;
        }
        let into = (time.min(self.clip.length() - time) / fade).clamp(0.0, 1.0);
        into * into * (3.0 - 2.0 * into)
    }
}

/// Where one of them is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Turn {
    /// The seconds until it starts.
    Waits(f32),
    /// The seconds since it started, and the share of it that is left to see: 1, until it is cut short.
    Plays(f32, f32),
}

/// The fidgets of one creature, in the order of its clips.
#[derive(Clone, Debug, Default)]
pub(super) struct Fidgets {
    turns: Vec<Turn>,
    /// Of this creature among its kind.
    own: u8,
    /// How many waits were drawn.
    drawn: u32,
}

impl Fidgets {
    /// Those of a creature whose own number is `own`. The first of each comes anywhen within its longest wait: many that are
    /// seen at once do not start together.
    pub fn of(own: u8, all: &[PlayedFidget]) -> Self {
        let mut fidgets = Self {
            own,
            ..Self::default()
        };
        fidgets.turns = all
            .iter()
            .map(|fidget| Turn::Waits(fidget.every.most * fidgets.draw()))
            .collect();
        fidgets
    }

    /// A share, 0 to 1, that no other draw of this creature nor of another is near: the hash of SplitMix, cut short.
    fn draw(&mut self) -> f32 {
        self.drawn = self.drawn.wrapping_add(1);
        let mut mixed = (self.drawn << 8 | u32::from(self.own)).wrapping_mul(0x9E37_79B9);
        mixed = (mixed ^ mixed >> 16).wrapping_mul(0x85EB_CA6B);
        mixed = (mixed ^ mixed >> 13).wrapping_mul(0xC2B2_AE35);
        ((mixed ^ mixed >> 16) >> 8) as f32 / 16_777_216.0
    }

    /// Goes on by `seconds`. `free`: it stands still, does nothing and looks at no one.
    pub fn advance(&mut self, seconds: f32, free: bool, all: &[PlayedFidget]) {
        // One at a time of those that take the whole of it.
        let mut busy = (self.turns.iter().zip(all))
            .any(|(turn, fidget)| !fidget.moving && matches!(turn, Turn::Plays(..)));
        for (at, fidget) in all.iter().enumerate() {
            let Some(&turn) = self.turns.get(at) else {
                return;
            };
            let may = fidget.moving || free;
            let next = match turn {
                // Its time does not pass while it may not come: it would start as soon as the creature stands still.
                Turn::Waits(_) if !may => turn,
                Turn::Waits(left) if left > seconds => Turn::Waits(left - seconds),
                Turn::Waits(_) if !fidget.moving && busy => Turn::Waits(0.0),
                Turn::Waits(_) => {
                    busy |= !fidget.moving;
                    Turn::Plays(0.0, 1.0)
                }
                Turn::Plays(time, left) => {
                    let left = if may { left } else { left - seconds / CUT };
                    let time = time + seconds;
                    if left > 0.0 && time < fidget.clip.length() {
                        Turn::Plays(time, left)
                    } else {
                        Turn::Waits(fidget.every.at(self.draw()))
                    }
                }
            };
            if let Some(turn) = self.turns.get_mut(at) {
                *turn = next;
            }
        }
    }

    /// Over what is there, each on the bones it moves.
    pub fn lay(&self, all: &[PlayedFidget], pose: &mut Pose) {
        for (turn, fidget) in self.turns.iter().zip(all) {
            if let Turn::Plays(time, left) = *turn {
                pose.lay(&fidget.clip, time, fidget.shown(time) * left);
            }
        }
    }

    /// How many are seen now.
    #[cfg(test)]
    pub fn playing(&self) -> usize {
        let plays = self
            .turns
            .iter()
            .filter(|turn| matches!(turn, Turn::Plays(..)));
        plays.count()
    }
}

/// Those of a look, shared by the creatures of its kind.
pub(super) type AllFidgets = Arc<[PlayedFidget]>;

#[cfg(test)]
mod tests;
