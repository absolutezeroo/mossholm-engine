//! How the item in hand is carried (ADR 0074's hold layer): a pose or a loop added to what the arms
//! do, so that they still swing with the gait, and mine over it. Another item's comes in as the last
//! one's goes out.

use super::clips::Pose;
use super::first_person::Raised;
use super::slots::{Clips, HoldClip};

/// The holds that show, each its place for [`Clips::hold`] and how much of it shows, from 0 to 1.
#[derive(Clone, Debug, Default)]
pub struct Carry {
    /// At most one coming in; the others go out.
    shown: Vec<(usize, f32)>,
    /// Seconds since something is carried.
    time: f32,
}

impl Carry {
    /// Goes on by `seconds` towards the hold `wanted`, each coming and going in `fade` seconds.
    pub fn advance(&mut self, seconds: f32, wanted: Option<usize>, fade: f32) {
        self.time += seconds;
        if let Some(wanted) = wanted
            && !self.shown.iter().any(|(hold, _)| *hold == wanted)
        {
            if self.shown.is_empty() {
                self.time = 0.0;
            }
            self.shown.push((wanted, 0.0));
        }
        let step = if fade > 0.0 { seconds / fade } else { 1.0 };
        for (hold, shown) in &mut self.shown {
            let way = if Some(*hold) == wanted { step } else { -step };
            *shown = (*shown + way).clamp(0.0, 1.0);
        }
        self.shown
            .retain(|(hold, shown)| *shown > 0.0 || Some(*hold) == wanted);
    }

    pub fn lay(&self, clips: &Clips, pose: &mut Pose) {
        for &(hold, shown) in &self.shown {
            if let Some(HoldClip { clip, .. }) = clips.hold(hold) {
                pose.add(
                    &clips.skeleton,
                    clip,
                    self.time % clip.length(),
                    eased(shown),
                );
            }
        }
    }

    /// As [`Self::lay`], for its own player.
    pub fn raise(&self, clips: &Clips, raised: &mut Raised) {
        for &(hold, shown) in &self.shown {
            if let Some(clip) = clips.hold(hold).and_then(|hold| hold.first_person.as_ref()) {
                let time = self.time % clip.length();
                raised.over(&clips.skeleton, clip, time, eased(shown));
            }
        }
    }
}

pub(super) fn eased(shown: f32) -> f32 {
    shown * shown * (3.0 - 2.0 * shown)
}

#[cfg(test)]
mod tests {
    use super::super::clips::tests::shipped_clips;
    use super::*;

    /// How far each arm is turned from the rest, in degrees, with `carry` alone over it.
    fn arm(carry: &Carry, clips: &Clips) -> f32 {
        let mut pose = Pose::default();
        pose.rest(&clips.skeleton);
        carry.lay(clips, &mut pose);
        let arm = clips.skeleton.acting_arm().unwrap();
        let rest = clips.skeleton.rests().nth(arm).unwrap();
        pose.bones()[arm]
            .rotation
            .angle_between(rest.rotation)
            .to_degrees()
    }

    /// It comes in, stays, and goes, leaving nothing, without a jump on the way.
    #[test]
    fn a_hold_comes_and_goes_smoothly() {
        let clips = shipped_clips();
        let hold = clips.hold_with(&game_content::items::ItemType {
            name: "mod:thing".to_owned(),
            max_stack: 1,
            durability: None,
            places: None,
            tool: None,
            consumed: None,
            cooldown: None,
            holds: None,
            spares_blocks: false,
            strikes: None,
        });
        assert!(hold.is_some(), "the shipped player holds any item");
        let mut carry = Carry::default();
        let mut last = 0.0_f32;
        let mut most = 0.0_f32;
        for frame in 0..120 {
            carry.advance(1.0 / 60.0, hold.filter(|_| frame < 60), 0.2);
            let turned = arm(&carry, &clips);
            assert!(
                (turned - last).abs() < 6.0,
                "frame {frame}: {last} to {turned}"
            );
            last = turned;
            most = most.max(turned);
        }
        assert!(most > 2.0, "{most}");
        assert!(last < 1e-3 && carry.shown.is_empty(), "{carry:?}");
    }

    /// Items changed faster than they fade: what shows is bounded, and only the last one stays.
    #[test]
    fn a_quick_hand_keeps_only_the_last_item() {
        let mut carry = Carry::default();
        for frame in 0..1000_usize {
            carry.advance(0.01, Some(frame % 3), 0.2);
            assert!(carry.shown.len() <= 3);
        }
        for _ in 0..30 {
            carry.advance(0.01, Some(1), 0.2);
        }
        assert_eq!(carry.shown, [(1, 1.0)]);
    }
}
