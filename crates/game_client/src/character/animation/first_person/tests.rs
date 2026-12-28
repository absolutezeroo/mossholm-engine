use std::f32::consts::{FRAC_PI_2, TAU};

use game_content::animations::Poise;

use super::super::clips::tests::{shipped_as, shipped_clips};
use super::super::slots::{Clips, Does};
use super::super::stance::Bearing;
use super::super::{AnimationSettings, Animator, Arm, Gait, Motion};
use super::*;

const FRAME: f32 = 1.0 / 60.0;
/// Half of what the narrowest usual view shows, up and down.
const HALF_VIEW: f32 = 35.0 * TAU / 360.0;

fn walking(speed: f32) -> Motion {
    Motion {
        speed,
        vertical: 0.0,
        on_ground: true,
        sneaking: false,
        flying: false,
        gliding: false,
        lying: false,
        climbing: false,
        gait: Gait::of(&BodyMotion::DEFAULT),
        fluid: None,
    }
}

fn eyes(yaw: f32, pitch: f32) -> Eyes {
    Eyes {
        at: Vec3::Y * to_blocks_f32(BodyMotion::DEFAULT.eyes),
        look: Look { yaw, pitch },
        ahead: Poise::EyesAhead.usual(),
    }
}

/// What an arm that holds an item (none in particular) does.
fn holding(clips: &Clips) -> Arm {
    Arm {
        hold: clips.hold(0).map(|_| 0),
        ..Arm::default()
    }
}

/// A player and what it looks at, a frame at a time.
struct Player {
    clips: Clips,
    animator: Animator,
    settings: AnimationSettings,
}

impl Player {
    fn new() -> Self {
        Self {
            clips: shipped_clips(),
            animator: Animator::new(Vec::new()),
            settings: AnimationSettings::default(),
        }
    }

    /// A frame of `motion`, seen from `eyes`.
    fn frame(&mut self, motion: Motion, arm: Arm, eyes: Eyes) -> Vec3 {
        let bearing = Bearing {
            heading: None,
            look: Some(eyes.look),
            upright: true,
        };
        (self.animator.stance).follow(FRAME, bearing, 12.0, &self.clips.turns);
        let (clips, settings) = (&self.clips, &self.settings);
        (self.animator).advance(FRAME, motion, (arm, None, &[]), clips, settings);
        self.animator.build(clips);
        let motion = settings.hand_motion;
        self.animator.see(Some(eyes), motion, clips)
    }

    /// Where the end of an arm is seen, `offset` being the model's: in front of the eyes, x to the
    /// right, y up and -z ahead.
    fn hand(&self, side: usize, offset: Vec3, eyes: Eyes) -> Vec3 {
        let skeleton = &self.clips.skeleton;
        let limb = skeleton.arms()[side].unwrap();
        let bones = self.animator.pose.bones();
        let model =
            Affine3A::from_translation(offset) * Affine3A::from_quat(self.animator.stance.facing());
        let size = Affine3A::from_scale(Vec3::splat(self.animator.sizes.unwrap()[side]));
        let [forearm, wrist] = [0, 1].map(|at| bones[limb.below[at]].affine());
        let arm = model * skeleton.place(bones, limb.upper) * size * forearm * wrist;
        let end = arm.transform_point3(Vec3::NEG_Y * 1.5 / 16.0);
        let look = Quat::from_euler(EulerRot::YXZ, eyes.look.yaw, eyes.look.pitch, 0.0);
        look.inverse() * (end - eyes.at)
    }
}

/// Wherever it looks, a player sees the hand that carries something, at the lower right of its view.
#[test]
fn a_hand_that_carries_is_in_view_wherever_one_looks() {
    let mut player = Player::new();
    let arm = holding(&player.clips);
    for (yaw, pitch) in [(0.0, 0.0), (2.0, -0.8), (-3.0, 1.2), (1.0, -1.5)] {
        let eyes = eyes(yaw, pitch);
        let mut offset = Vec3::ZERO;
        for _ in 0..60 {
            offset = player.frame(walking(0.0), arm, eyes);
        }
        let hand = player.hand(0, offset, eyes);
        assert!(hand.z < 0.0 && hand.x > 0.0 && hand.y < 0.0, "{hand}");
        let down = (hand.y / hand.z).atan();
        assert!(down < HALF_VIEW, "{yaw} {pitch}: {hand}");
        // No wall that the eyes can come up to hides it: a body is 0.6 blocks wide.
        assert!(hand.length() < 0.3 && -hand.z > crate::NEAR_PLANE, "{hand}");
    }
}

/// An empty hand hangs at the side: out of view ahead, in view when looking down.
#[test]
fn an_empty_hand_hangs_at_the_side() {
    let mut player = Player::new();
    for (pitch, seen) in [(0.0, false), (-1.5, true)] {
        let eyes = eyes(0.0, pitch);
        let mut offset = Vec3::ZERO;
        for _ in 0..60 {
            offset = player.frame(walking(0.0), Arm::default(), eyes);
        }
        for side in 0..2 {
            let hand = player.hand(side, offset, eyes);
            let away = hand.angle_between(Vec3::NEG_Z);
            assert_eq!(away < HALF_VIEW * 1.2, seen, "{pitch}: {hand}");
        }
        assert_eq!(player.animator.sizes, Some([1.0; 2]));
    }
}

/// Looking down shows the legs and the feet: the chest stands behind them in the view, and the feet
/// stay on the ground.
#[test]
fn looking_down_shows_ones_feet() {
    let mut player = Player::new();
    for yaw in [0.0, 2.5] {
        let eyes = eyes(yaw, -FRAC_PI_2);
        let mut offset = Vec3::ZERO;
        for _ in 0..90 {
            offset = player.frame(walking(0.0), Arm::default(), eyes);
        }
        assert_eq!(offset.y, 0.0, "the feet are on the ground");
        // From straight down, how far back a point of the body at `height`, `front` before its
        // middle, is seen.
        let ahead = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
        let back = |height: f32, front: f32| {
            let at = offset + ahead * front - eyes.at.with_y(0.0);
            (-at.dot(ahead) / (eyes.at.y - height)).atan()
        };
        let (feet, belt) = (back(0.0, 0.125), back(11.0 / 16.0, 0.125));
        assert!(0.1 < feet && feet + 0.1 < belt, "feet {feet}, belt {belt}");
        assert!(belt < HALF_VIEW, "the legs are in view: {belt}");
    }
}

/// What a hand carries stays still while its player runs if it asked so, and moves otherwise.
#[test]
fn a_hand_moves_with_the_steps_as_much_as_asked() {
    let moved = [0.0_f32, 0.3, 1.0].map(|asked| {
        let mut player = Player::new();
        player.settings.hand_motion = asked;
        let arm = holding(&player.clips);
        let eyes = eyes(0.0, 0.0);
        let mut seen = Vec::new();
        for frame in 0..240 {
            let offset = player.frame(walking(5.0), arm, eyes);
            if frame >= 60 {
                seen.push(player.hand(0, offset, eyes));
            }
        }
        let (_, amount) = player.animator.fades.steps(&player.clips.slots);
        assert!(amount > 0.99, "it steps: {amount}");
        seen.iter()
            .map(|hand| hand.distance(seen[0]))
            .fold(0.0, f32::max)
    });
    assert!(moved[0] < 1e-4, "{moved:?}");
    assert!(moved[1] > 1e-3 && moved[2] > moved[1], "{moved:?}");
}

/// From a hand that hangs to one that strikes and back, it never jumps across the view, and what the
/// strike raised is let go at its own size.
#[test]
fn a_strike_comes_into_view_and_leaves_smoothly() {
    let mut player = Player::new();
    let eyes = eyes(0.0, -0.3);
    let still = walking(0.0);
    for _ in 0..30 {
        player.frame(still, Arm::default(), eyes);
    }
    let strike = Arm {
        struck: true,
        swing: player.clips.swing_with(Does::Mine, None),
        ..Arm::default()
    };
    let mut nearest = f32::MAX;
    let mut last: Option<Vec3> = None;
    for frame in 0..90 {
        let arm = if frame == 0 { strike } else { Arm::default() };
        let offset = player.frame(still, arm, eyes);
        // Its size put aside: what is seen.
        let hand = player.hand(0, offset, eyes).normalize();
        if let Some(last) = last {
            let step = last.angle_between(hand).to_degrees();
            assert!(step < 60.0, "frame {frame}: {step} degrees");
        }
        nearest = nearest.min(hand.angle_between(Vec3::NEG_Z));
        last = Some(hand);
    }
    assert!(nearest < HALF_VIEW * 1.3, "it comes into view: {nearest}");
    assert_eq!(player.animator.sizes, Some([1.0; 2]));
}

/// A strike that has no clip for its own player is not hidden by how the item is carried.
#[test]
fn a_strike_without_its_own_view_still_shows() {
    let mut player = Player::new();
    let place = player.clips.swing_with(Does::Mine, None).unwrap();
    player.clips.forget_first_person(place);
    let eyes = eyes(0.0, 0.0);
    let carries = holding(&player.clips);
    let mut offset = Vec3::ZERO;
    for _ in 0..60 {
        offset = player.frame(walking(0.0), carries, eyes);
    }
    let carried = player.hand(0, offset, eyes);
    let strikes = Arm {
        struck: true,
        swing: Some(place),
        ..carries
    };
    let mut most: f32 = 0.0;
    for frame in 0..60 {
        let arm = if frame == 0 { strikes } else { carries };
        let offset = player.frame(walking(0.0), arm, eyes);
        most = most.max(player.hand(0, offset, eyes).distance(carried));
    }
    assert!(most > 0.05, "the arm stayed still: {most}");
}

/// The wrist of a raised arm is as its own clip holds it, not as the others see it strike.
#[test]
fn a_raised_wrist_does_not_follow_what_the_others_see() {
    let mut player = Player::new();
    let limb = player.clips.skeleton.arms()[0].unwrap();
    let wrist = limb.below[1];
    let mine = player.clips.swing_with(Does::Mine, None);
    let own = player.clips.swing(mine.unwrap()).unwrap();
    assert!(own.clip.keys(wrist), "the others see it bend");
    assert!(!own.first_person.as_ref().unwrap().keys(wrist));
    let carries = holding(&player.clips);
    let strikes = Arm {
        struck: true,
        swing: mine,
        ..carries
    };
    let rest = player.clips.skeleton.rests().nth(wrist).unwrap().rotation;
    for frame in 0..60 {
        let arm = if frame == 30 { strikes } else { carries };
        player.frame(walking(0.0), arm, eyes(0.0, 0.0));
        if frame >= 30 {
            let held = player.animator.pose.bones()[wrist].rotation;
            let bent = held.angle_between(rest).to_degrees();
            assert!(bent < 1.0, "frame {frame}: {bent} degrees");
        }
    }
}

/// Out of first person, nothing is left of it.
#[test]
fn from_outside_the_body_is_as_the_others_see_it() {
    let mut player = Player::new();
    let arm = holding(&player.clips);
    for _ in 0..30 {
        player.frame(walking(0.0), arm, eyes(0.0, 0.0));
    }
    assert_eq!(player.animator.sizes, Some([NEARER, 1.0]));
    player.animator.build(&player.clips);
    let as_built = player.animator.pose.bones().to_vec();
    assert_eq!(player.animator.see(None, 0.3, &player.clips), Vec3::ZERO);
    assert_eq!(player.animator.pose.bones(), as_built);
    assert_eq!(player.animator.sizes, Some([1.0; 2]));
}

/// What the shipped arm does has a clip for its own player: read, and as long as the other.
#[test]
fn the_shipped_arm_has_its_own_view_of_all_it_does() {
    let clips = shipped_clips();
    for does in [Does::Mine, Does::Use] {
        let swing = clips.swing(clips.swing_with(does, None).unwrap()).unwrap();
        assert!(swing.first_person.is_some(), "{does:?}");
    }
    assert!(clips.hold(0).unwrap().first_person.is_some());
}

/// A character without arms or a head, or whose arm is a single bone, is posed like any other: only
/// what it has is raised.
#[test]
fn a_body_of_another_anatomy_is_seen_too() {
    let mut player = Player::new();
    player.clips = shipped_as(|anatomy| *anatomy = Default::default());
    assert!(player.clips.skeleton.arms().iter().all(Option::is_none));
    let arm = holding(&player.clips);
    let offset = player.frame(walking(0.0), arm, eyes(1.0, 0.5));
    assert!(offset.is_finite());
    assert_eq!(player.animator.sizes, Some([1.0; 2]));

    let mut player = Player::new();
    player.clips = shipped_as(|anatomy| {
        anatomy.right_arm.truncate(1);
        anatomy.left_arm.clear();
    });
    let arm = holding(&player.clips);
    for _ in 0..60 {
        player.frame(walking(0.0), arm, eyes(1.0, 0.5));
    }
    let [right, left] = player.animator.sizes.unwrap();
    assert!(right < 1.0, "raised, so drawn nearer: {right}");
    assert_eq!(left, 1.0);
}

/// How the right hand is turned before the eyes while its player stands and carries something, x to
/// their right, y up and -z ahead: what an item in it is turned by (`held`).
pub(crate) fn carrying_hand() -> Quat {
    let mut player = Player::new();
    let (arm, eyes) = (holding(&player.clips), eyes(0.0, 0.0));
    for _ in 0..60 {
        player.frame(walking(0.0), arm, eyes);
    }
    let skeleton = &player.clips.skeleton;
    let bones = player.animator.pose.bones();
    let limb = skeleton.arms()[0].unwrap();
    let last = limb.below.last().copied().unwrap_or(limb.upper);
    let hand = Affine3A::from_quat(player.animator.stance.facing()) * skeleton.place(bones, last);
    hand.to_scale_rotation_translation().1
}
