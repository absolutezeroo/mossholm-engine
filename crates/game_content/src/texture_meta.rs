//! `assets/textures/blocks/<name>.mossmeta`: what a block texture's image cannot say (ADR 0022
//! stage C), beside its `<name>.png` and client-side like it. Today its animation: the image is
//! then a vertical strip of square frames. Parsed and compiled here, without I/O, into a
//! [`Timeline`] of equal time slots the terrain shader reads without searching.

use serde::Deserialize;

/// The extension of a texture's metadata file.
pub const TEXTURE_META_EXTENSION: &str = "mossmeta";

/// Whether a file of `assets/textures/blocks/` is metadata, to read as text, by its name.
#[must_use]
pub fn is_texture_meta(file_name: &str) -> bool {
    file_name
        .strip_suffix(TEXTURE_META_EXTENSION)
        .is_some_and(|stem| stem.ends_with('.'))
}

/// Most frames in one strip.
pub const MAX_ANIMATION_FRAMES: u16 = 256;
/// Most steps an animation plays before it starts again.
pub const MAX_ANIMATION_STEPS: usize = 1024;
/// Most equal time slots of a compiled animation.
pub const MAX_ANIMATION_SLOTS: u32 = 1024;
/// The least and the most time a frame stays, in milliseconds.
pub const FRAME_MS_RANGE: std::ops::RangeInclusive<u32> = 10..=60_000;
/// How fast a block may play a texture's animation, either way (`speed`).
pub const MAX_ANIMATION_SPEED: f64 = 8.0;

/// A `.mossmeta` file:
///
/// ```ron
/// (
///     animation: (
///         frame_ms: 50,
///         order: ping_pong,
///         interpolate: true,
///         start: scattered,
///     ),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureMeta {
    #[serde(default)]
    pub animation: Option<TextureAnimation>,
}

/// How a strip's frames are played; every value is optional.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextureAnimation {
    /// How long each frame stays, in milliseconds ([`FRAME_MS_RANGE`]; 100 when left out).
    pub frame_ms: u32,
    /// Which frame follows which.
    pub order: FrameOrder,
    /// Each frame fades into the next instead of being replaced by it.
    pub interpolate: bool,
    /// Whether every block shows the same frame at once.
    pub start: AnimationStart,
}

impl Default for TextureAnimation {
    fn default() -> Self {
        Self {
            frame_ms: 100,
            order: FrameOrder::Forward,
            interpolate: false,
            start: AnimationStart::Together,
        }
    }
}

/// The frames in the order they play, numbered from 0 at the top of the strip.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FrameOrder {
    /// Top to bottom, then again from the top.
    Forward,
    /// Bottom to top.
    Backward,
    /// Down then up, the two ends shown once.
    PingPong,
    /// `list([0, 1, 1, 4])`: these ones; a frame may come back or never be shown.
    List(Vec<u16>),
    /// `steps([(frame: 0, ms: 900), (frame: 1)])`: as `list`, each with its own time (the
    /// animation's `frame_ms` when left out).
    Steps(Vec<FrameStep>),
}

/// One step of [`FrameOrder::Steps`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameStep {
    pub frame: u16,
    #[serde(default)]
    pub ms: Option<u32>,
}

/// Where in its animation each block is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimationStart {
    /// Every block shows the same frame.
    Together,
    /// Each block is ahead by its own share, from its position.
    Scattered,
}

/// A compiled animation: slots of one duration, played in a loop.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Timeline {
    pub slot_ms: u32,
    /// Never empty.
    pub slots: Vec<TimelineSlot>,
    pub scattered: bool,
}

/// What one slot shows: `frame`, fading into `next` from `fade.0` to `fade.1` (65535 being
/// `next` alone) as the slot goes by. `(0, 0)` without a fade.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimelineSlot {
    pub frame: u16,
    pub next: u16,
    pub fade: (u16, u16),
}

/// Why an animation cannot be played.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum AnimationError {
    #[error("a frame stays 10 to 60000 ms, not {0}")]
    FrameTime(u32),
    #[error("the order must hold 1 to {MAX_ANIMATION_STEPS} steps, not {0}")]
    Steps(usize),
    #[error("the order names frame {frame}, and the image has {frames} (numbered from 0)")]
    UnknownFrame { frame: u16, frames: u16 },
    #[error(
        "the frames' times have too small a common step ({slot_ms} ms, {slots} of them): use \
         multiples of one time, at most {MAX_ANIMATION_SLOTS} steps of it in all"
    )]
    Uneven { slot_ms: u32, slots: u32 },
}

impl TextureAnimation {
    /// Every step with its time, for a strip of `frames`.
    fn steps(&self, frames: u16) -> Vec<(u16, u32)> {
        let plain = |frame| (frame, self.frame_ms);
        match &self.order {
            FrameOrder::Forward => (0..frames).map(plain).collect(),
            FrameOrder::Backward => (0..frames).rev().map(plain).collect(),
            FrameOrder::PingPong => (0..frames)
                .chain((1..frames.saturating_sub(1)).rev())
                .map(plain)
                .collect(),
            FrameOrder::List(order) => order.iter().copied().map(plain).collect(),
            FrameOrder::Steps(steps) => steps
                .iter()
                .map(|step| (step.frame, step.ms.unwrap_or(self.frame_ms)))
                .collect(),
        }
    }

    /// What can be checked without the image: the times and the number of steps written.
    pub fn check(&self) -> Result<(), AnimationError> {
        // Every order has at least one step on a strip of one frame.
        let steps = self.steps(1);
        check_steps(&steps)?;
        if FRAME_MS_RANGE.contains(&self.frame_ms) {
            Ok(())
        } else {
            Err(AnimationError::FrameTime(self.frame_ms))
        }
    }

    /// The animation of a strip of `frames` frames, in slots of the steps' greatest common
    /// time.
    pub fn compile(&self, frames: u16) -> Result<Timeline, AnimationError> {
        self.check()?;
        let steps = self.steps(frames);
        check_steps(&steps)?;
        if let Some(&(frame, _)) = steps.iter().find(|(frame, _)| *frame >= frames) {
            return Err(AnimationError::UnknownFrame { frame, frames });
        }
        let slot_ms = steps.iter().fold(0, |common, &(_, ms)| gcd(common, ms));
        // At most 1024 steps of 60000 ms: fits in u32, and `slot_ms` is not zero.
        let count: u32 = steps.iter().map(|&(_, ms)| ms / slot_ms.max(1)).sum();
        if count > MAX_ANIMATION_SLOTS {
            return Err(AnimationError::Uneven {
                slot_ms,
                slots: count,
            });
        }
        let mut slots = Vec::new();
        let following = steps.iter().cycle().skip(1);
        for (&(frame, ms), &(next, _)) in steps.iter().zip(following) {
            let parts = ms / slot_ms.max(1);
            let share = |part: u32| {
                u16::try_from(u32::from(u16::MAX) * part / parts.max(1)).unwrap_or(u16::MAX)
            };
            slots.extend((0..parts).map(|part| {
                if self.interpolate {
                    TimelineSlot {
                        frame,
                        next,
                        fade: (share(part), share(part + 1)),
                    }
                } else {
                    TimelineSlot {
                        frame,
                        next: frame,
                        fade: (0, 0),
                    }
                }
            }));
        }
        Ok(Timeline {
            slot_ms,
            slots,
            scattered: self.start == AnimationStart::Scattered,
        })
    }
}

fn check_steps(steps: &[(u16, u32)]) -> Result<(), AnimationError> {
    if !(1..=MAX_ANIMATION_STEPS).contains(&steps.len()) {
        return Err(AnimationError::Steps(steps.len()));
    }
    match steps.iter().find(|(_, ms)| !FRAME_MS_RANGE.contains(ms)) {
        Some(&(_, ms)) => Err(AnimationError::FrameTime(ms)),
        None => Ok(()),
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> TextureAnimation {
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        options
            .from_str::<TextureMeta>(src)
            .unwrap()
            .animation
            .unwrap()
    }

    fn frames(src: &str, count: u16) -> Vec<u16> {
        let timeline = read(src).compile(count).unwrap();
        timeline.slots.iter().map(|slot| slot.frame).collect()
    }

    #[test]
    fn every_order_plays_its_frames() {
        assert_eq!(frames("(animation: ())", 3), [0, 1, 2]);
        assert_eq!(frames("(animation: (order: backward))", 3), [2, 1, 0]);
        assert_eq!(
            frames("(animation: (order: ping_pong))", 4),
            [0, 1, 2, 3, 2, 1]
        );
        assert_eq!(frames("(animation: (order: ping_pong))", 2), [0, 1]);
        assert_eq!(frames("(animation: (order: ping_pong))", 1), [0]);
        assert_eq!(
            frames("(animation: (order: list([2, 0, 2])))", 3),
            [2, 0, 2]
        );
    }

    /// Steps of different times share slots of their greatest common time.
    #[test]
    fn a_step_lasts_its_own_time() {
        let animation =
            read("(animation: (frame_ms: 100, order: steps([(frame: 0, ms: 250), (frame: 1)])))");
        let timeline = animation.compile(2).unwrap();
        assert_eq!(timeline.slot_ms, 50);
        let frames: Vec<u16> = timeline.slots.iter().map(|slot| slot.frame).collect();
        assert_eq!(frames, [0, 0, 0, 0, 0, 1, 1]);
        assert!(!timeline.scattered);
    }

    /// A fade goes on over a step's slots, and the last step fades into the first.
    #[test]
    fn a_fade_spans_the_whole_step_and_the_loop() {
        let timeline = read(
            "(animation: (interpolate: true, start: scattered, order: steps([(frame: 0, ms: 200), (frame: 1, ms: 100)])))",
        )
        .compile(2)
        .unwrap();
        let slot = |frame, next, fade| TimelineSlot { frame, next, fade };
        assert_eq!(
            timeline.slots,
            [
                slot(0, 1, (0, 32_767)),
                slot(0, 1, (32_767, 65_535)),
                slot(1, 0, (0, 65_535)),
            ]
        );
        assert!(timeline.scattered);
    }

    #[test]
    fn what_cannot_be_played_is_refused() {
        for (src, expected) in [
            ("(animation: (frame_ms: 9))", AnimationError::FrameTime(9)),
            (
                "(animation: (frame_ms: 0, order: steps([(frame: 0, ms: 50)])))",
                AnimationError::FrameTime(0),
            ),
            (
                "(animation: (order: steps([(frame: 0, ms: 60001)])))",
                AnimationError::FrameTime(60_001),
            ),
            ("(animation: (order: list([])))", AnimationError::Steps(0)),
            (
                "(animation: (order: list([0, 2])))",
                AnimationError::UnknownFrame {
                    frame: 2,
                    frames: 2,
                },
            ),
            (
                "(animation: (order: steps([(frame: 0, ms: 50000), (frame: 1, ms: 49999)])))",
                AnimationError::Uneven {
                    slot_ms: 1,
                    slots: 99_999,
                },
            ),
        ] {
            assert_eq!(read(src).compile(2), Err(expected), "{src}");
        }
        let long = TextureAnimation {
            order: FrameOrder::List(vec![0; MAX_ANIMATION_STEPS + 1]),
            ..TextureAnimation::default()
        };
        assert_eq!(long.check(), Err(AnimationError::Steps(1025)));
    }
}
