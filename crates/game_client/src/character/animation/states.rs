//! How a character bears the statuses it has (ADR 0086): a loop each, added to what the whole body does, so
//! that it still walks, falls and holds what it holds. They come in as the statuses do and go out as they
//! end, several at once.

use std::time::Duration;

use super::carry::eased;
use super::clips::Pose;
use super::slots::Clips;

/// One that shows, coming in or going out.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shown {
    /// Its clip's, for [`Clips::status`].
    place: usize,
    /// Seconds since it came.
    time: f32,
    /// From 0 to 1.
    weight: f32,
}

#[derive(Clone, Debug, Default)]
pub struct States(Vec<Shown>);

impl States {
    /// Goes on by `seconds` towards those of `wanted`, the places of their clips, each coming and going in its
    /// own fade, or `fade`.
    pub fn advance(&mut self, seconds: f32, wanted: &[usize], clips: &Clips, fade: Duration) {
        for &place in wanted {
            if !self.0.iter().any(|shown| shown.place == place) {
                self.0.push(Shown {
                    place,
                    time: 0.0,
                    weight: 0.0,
                });
            }
        }
        self.0.retain_mut(|shown| {
            let Some(look) = clips.status(shown.place) else {
                return false;
            };
            let over = look.fade.unwrap_or(fade).as_secs_f32();
            let step = if over > 0.0 { seconds / over } else { 1.0 };
            let stays = wanted.contains(&shown.place);
            shown.time += seconds;
            shown.weight = (shown.weight + if stays { step } else { -step }).clamp(0.0, 1.0);
            stays || shown.weight > 0.0
        });
    }

    pub fn lay(&self, clips: &Clips, pose: &mut Pose) {
        for shown in &self.0 {
            if let Some(look) = clips.status(shown.place) {
                let time = shown.time % look.clip.length();
                pose.add(&clips.skeleton, &look.clip, time, eased(shown.weight));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::clips::BonePose;
    use super::super::clips::tests::{apart, shipped_clips};
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;
    const FADE: Duration = Duration::from_millis(200);

    fn pose(states: &States, clips: &Clips) -> Vec<BonePose> {
        let mut pose = Pose::default();
        pose.rest(&clips.skeleton);
        states.lay(clips, &mut pose);
        pose.bones().to_vec()
    }

    fn most_apart(a: &[BonePose], b: &[BonePose]) -> f32 {
        (a.iter().zip(b))
            .map(|(a, b)| apart(a.rotation, b.rotation))
            .fold(0.0, f32::max)
    }

    /// Every one the game ships comes, stays and goes, all at once too: no bone jumps, and nothing is left.
    #[test]
    fn statuses_come_and_go_smoothly() {
        let clips = shipped_clips();
        let all: Vec<usize> = (0..)
            .take_while(|place| clips.status(*place).is_some())
            .collect();
        assert!(!all.is_empty(), "the shipped player bears some");
        let mut wanted: Vec<&[usize]> = all.chunks(1).collect();
        wanted.push(&all);
        for wanted in wanted {
            let mut states = States::default();
            let rest = pose(&states, &clips);
            let (mut last, mut most) = (rest.clone(), 0.0_f32);
            for frame in 0..240 {
                let now = if frame < 180 { wanted } else { &[] };
                states.advance(FRAME, now, &clips, FADE);
                let held = pose(&states, &clips);
                let step = most_apart(&held, &last);
                assert!(step < 12.0, "{wanted:?}, frame {frame}: {step} degrees");
                most = most.max(most_apart(&held, &rest));
                last = held;
            }
            assert!(most > 3.0, "{wanted:?}: {most}");
            assert!(states.0.is_empty(), "{states:?}");
        }
    }

    /// One that comes back before it is gone goes on where it was.
    #[test]
    fn one_that_comes_back_does_not_start_again() {
        let clips = shipped_clips();
        let mut states = States::default();
        for _ in 0..60 {
            states.advance(FRAME, &[0], &clips, FADE);
        }
        states.advance(FRAME, &[], &clips, FADE);
        states.advance(FRAME, &[0], &clips, FADE);
        assert_eq!(states.0.len(), 1);
        assert!(states.0[0].time > 1.0, "{states:?}");
    }
}
