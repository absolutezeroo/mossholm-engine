//! The clips of the whole body, each fading in over the one before (ADR 0074's locomotion layer); those
//! of a part it wears too ([`super::part`]).

use std::time::Duration;

use game_content::animations::BodySlot;

use super::clips::Pose;
use super::slots::{Slots, loops};

/// Under this share of the pose, what the gaits that show say of their stride is no number to go by.
const SHOWS: f32 = 1e-4;

/// A clip on its way in, or all the way in.
#[derive(Clone, Copy, Debug)]
struct Playing {
    anim: BodySlot,
    /// Seconds from the clip's start.
    time: f32,
    /// Multiplier of the clip's own speed.
    speed: f32,
    /// How far in it is, from 0 to 1.
    shown: f32,
    /// Seconds it takes to come in; 0: at once.
    fade: f32,
}

/// The clips playing, the last to start on top. One still coming in keeps its place when another
/// starts: nothing jumps.
#[derive(Clone, Debug)]
pub struct Fades {
    /// What started before, the first at the bottom.
    under: Vec<Playing>,
    top: Playing,
    /// How far the gaits are in their cycle, from 0 to 1: one for them all, so that a walk turns
    /// into a run on the same foot.
    step: f32,
}

impl Fades {
    pub fn new(anim: BodySlot) -> Self {
        Self {
            under: Vec::new(),
            step: 0.0,
            top: Playing {
                anim,
                time: 0.0,
                speed: 1.0,
                shown: 1.0,
                fade: 0.0,
            },
        }
    }

    /// The same, `seconds` after it started.
    pub fn since(anim: BodySlot, seconds: f32) -> Self {
        let mut fades = Self::new(anim);
        fades.top.time = seconds;
        fades
    }

    pub fn current(&self) -> BodySlot {
        self.top.anim
    }

    /// Whether the current clip plays once and has reached its end.
    pub fn done(&self, clips: &Slots) -> bool {
        let anim = self.top.anim;
        !loops(anim) && self.top.time >= clips.of(anim).clip.length()
    }

    /// Starts `anim`, over what plays, in `fade`.
    pub fn start(&mut self, anim: BodySlot, fade: Duration, clips: &Slots) {
        if self.stride(clips).is_none() {
            // Off on the right foot.
            self.step = 0.0;
        }
        let next = Playing {
            anim,
            time: 0.0,
            speed: 1.0,
            shown: 0.0,
            fade: fade.as_secs_f32(),
        };
        self.under.push(std::mem::replace(&mut self.top, next));
    }

    /// The current clip plays at `speed` times its own from now on.
    pub fn set_speed(&mut self, speed: f32) {
        self.top.speed = speed;
    }

    /// How far a cycle goes: the strides of the gaits that show, each by as much as it does. A foot that is down in
    /// two of them goes back as fast as the body goes on, all along the change from one to the other.
    fn stride(&self, clips: &Slots) -> Option<f32> {
        let playing = || self.under.iter().chain([&self.top]);
        let last = playing()
            .rev()
            .find_map(|playing| clips.of(playing.anim).stride)?;
        let (stride, shown) = playing().fold((0.0, 0.0), |(stride, shown), playing| {
            let (own, steps) = (clips.of(playing.anim).stride).map_or((0.0, 0.0), |own| (own, 1.0));
            let part = playing.shown;
            (
                stride + (own - stride) * part,
                shown + (steps - shown) * part,
            )
        });
        // One that has only just started shows nothing yet.
        Some(if shown > SHOWS { stride / shown } else { last })
    }

    /// Goes on by `seconds`, in which the body went `travelled` blocks (negative: backward).
    pub fn advance(&mut self, seconds: f32, travelled: f32, clips: &Slots) {
        if let Some(stride) = self.stride(clips) {
            self.step = (self.step + travelled / stride).rem_euclid(1.0);
        }
        for playing in self.under.iter_mut().chain([&mut self.top]) {
            let length = clips.of(playing.anim).clip.length();
            let time = playing.time + seconds * playing.speed;
            playing.time = if loops(playing.anim) {
                time.rem_euclid(length)
            } else {
                time.min(length)
            };
            playing.shown = if playing.fade > 0.0 {
                (playing.shown + seconds / playing.fade).min(1.0)
            } else {
                1.0
            };
        }
        // What is all the way in hides the ones under it.
        if self.top.shown >= 1.0 {
            self.under.clear();
        } else if let Some(hiding) = self.under.iter().rposition(|under| under.shown >= 1.0) {
            self.under.drain(..hiding);
        }
    }

    /// How far the legs are in their cycle, and how much they step, both from 0 to 1.
    pub fn steps(&self, clips: &Slots) -> (f32, f32) {
        let playing = self.under.iter().chain([&self.top]);
        let stepping = playing.fold(0.0, |stepping, playing| {
            let steps = playing.anim != BodySlot::Climb && clips.of(playing.anim).stride.is_some();
            let into = if steps { 1.0 } else { 0.0 };
            stepping + (into - stepping) * playing.shown
        });
        (self.step, stepping)
    }

    pub fn lay(&self, clips: &Slots, pose: &mut Pose) {
        for playing in self.under.iter().chain([&self.top]) {
            let played = clips.of(playing.anim);
            let time = match played.stride {
                Some(_) => self.step * played.clip.length(),
                None => playing.time,
            };
            pose.lay(&played.clip, time, playing.shown);
        }
    }
}

#[cfg(test)]
mod tests;
