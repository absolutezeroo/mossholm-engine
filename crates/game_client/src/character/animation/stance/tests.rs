use super::super::clips::tests::{apart, saying, shipped_clips};
use super::*;

const RATE: f32 = 12.0;
const FRAME: f32 = 1.0 / 60.0;

/// A character whose packs say nothing of it.
fn usual() -> Turns {
    Turns::of(&CharacterAnimations::default())
}

fn degrees(angle: f32) -> f32 {
    wrapped(angle).to_degrees()
}

/// A character that has looked to `look` (degrees), moving to `heading`, long enough to settle.
fn settled(stance: &mut Stance, look: f32, heading: Option<f32>) {
    for _ in 0..120 {
        frame(stance, look, heading);
    }
}

fn frame(stance: &mut Stance, look: f32, heading: Option<f32>) {
    let bearing = Bearing {
        heading: heading.map(f32::to_radians),
        look: Some(Look {
            yaw: look.to_radians(),
            pitch: 0.0,
        }),
        upright: true,
    };
    stance.follow(FRAME, bearing, RATE, &usual());
}

#[track_caller]
fn assert_near(actual: f32, expected: f32) {
    let off = degrees((actual - expected).to_radians()).abs();
    assert!(off < 1.0, "{actual} is not {expected}");
}

/// Every way to move around the look: never more than the hips can turn from it, the legs forward
/// in front and backward behind, and the whole look reached by the torso and the head.
#[test]
fn the_hips_follow_the_movement_and_the_head_the_look() {
    for look in [-170.0, 0.0, 90.0, 180.0] {
        for (aside, hips, backward) in [
            (0.0, 0.0, false),
            (45.0, 45.0, false),
            (-90.0, -50.0, false),
            (90.0, 50.0, false),
            (135.0, -45.0, true),
            (180.0, 0.0, true),
            (-135.0, 45.0, true),
        ] {
            let mut stance = Stance::default();
            settled(&mut stance, look, Some(look + aside));
            assert_near(degrees(stance.hips), look + hips);
            assert_eq!(stance.backward(), backward, "{aside}");
            let (torso, head) = stance.shares(&usual());
            assert_near(degrees(stance.hips + torso + head), look);
        }
    }
}

/// Walking to the side, the movement a little before then a little past it: the legs keep to one
/// way.
#[test]
fn walking_to_the_side_does_not_flicker() {
    for start in [60.0, 120.0] {
        let mut stance = Stance::default();
        settled(&mut stance, 0.0, Some(start));
        let backward = stance.backward();
        for frame_number in 0..120 {
            let wobble = if frame_number % 2 == 0 { 5.0 } else { -5.0 };
            frame(&mut stance, 0.0, Some(90.0 + wobble));
            assert_eq!(stance.backward(), backward);
        }
    }
}

/// Standing, the feet stay until the look goes too far, then come all the way round.
#[test]
fn the_feet_stay_planted_until_the_look_goes_too_far() {
    let mut stance = Stance::default();
    settled(&mut stance, 0.0, None);
    settled(&mut stance, 50.0, None);
    assert_near(degrees(stance.hips), 0.0);
    let (torso, head) = stance.shares(&usual());
    assert_near(degrees(torso + head), 50.0);
    settled(&mut stance, 60.0, None);
    assert!((degrees(stance.hips) - 60.0).abs() <= 2.5, "{stance:?}");
}

/// A camera thrown round, past the back and up and down: the neck never turns further than it
/// can, and nothing turns faster than it should from one frame to the next.
#[test]
fn a_fast_camera_never_breaks_the_neck() {
    let mut stance = Stance::default();
    settled(&mut stance, 0.0, None);
    let mut before = stance.shares(&usual());
    for number in 0..600 {
        let look = number as f32 * 37.0;
        let bearing = Bearing {
            heading: (number / 100 % 2 == 1).then_some(1.0),
            look: Some(Look {
                yaw: look.to_radians(),
                pitch: if number % 2 == 0 { 1.5 } else { -1.5 },
            }),
            upright: true,
        };
        stance.follow(FRAME, bearing, RATE, &usual());
        let (torso, head) = stance.shares(&usual());
        let most = usual();
        assert!(torso.abs() <= most.torso_most + 1e-4 && head.abs() <= most.head_most + 1e-4);
        assert!(stance.pitch.abs() <= most.pitch_most + 1e-4);
        assert!(stance.hips.is_finite() && stance.hips.abs() <= PI + 1e-4);
        let turned = (torso + head - before.0 - before.1).abs();
        assert!(turned.to_degrees() < 80.0, "{number}: {turned}");
        before = (torso, head);
    }
}

/// From 170 to 190 degrees (-170): through 180, not back through 0.
#[test]
fn the_hips_turn_the_short_way_round() {
    let mut stance = Stance::default();
    let to = |stance: &mut Stance, heading: f32, frames: u32| {
        for _ in 0..frames {
            let bearing = Bearing {
                heading: Some(heading.to_radians()),
                look: None,
                upright: true,
            };
            stance.follow(FRAME, bearing, RATE, &usual());
        }
    };
    to(&mut stance, 170.0, 1);
    assert_near(degrees(stance.hips), 170.0);
    to(&mut stance, 190.0, 2);
    assert!(degrees(stance.hips).abs() > 170.0, "{stance:?}");
    to(&mut stance, 190.0, 120);
    assert_near(degrees(stance.hips), 190.0);
    assert_near(degrees(stance.twist), 0.0);
}

/// Lying in a fluid, a body turns whole to where it goes: no twist, whatever the look.
#[test]
fn a_lying_body_does_not_twist() {
    let mut stance = Stance::default();
    settled(&mut stance, 40.0, None);
    for _ in 0..240 {
        let bearing = Bearing {
            heading: Some(PI),
            look: Some(Look {
                yaw: 0.7,
                pitch: 1.0,
            }),
            upright: false,
        };
        stance.follow(FRAME, bearing, RATE, &usual());
    }
    assert_near(degrees(stance.hips), 180.0);
    assert!(stance.twist.abs() < 1e-3 && stance.pitch.abs() < 1e-3);
}

/// Looking straight up or down and to the side turns the head, leaves the legs and the arm at
/// rest alone, and takes the acting arm along.
#[test]
fn the_look_turns_the_head_and_the_acting_arm() {
    let clips = shipped_clips();
    let mut rest = Pose::default();
    rest.rest(&clips.skeleton);
    for pitch in [-1.5, 1.5] {
        let mut stance = Stance::default();
        let bearing = Bearing {
            heading: None,
            look: Some(Look { yaw: 0.0, pitch }),
            upright: true,
        };
        stance.follow(FRAME, bearing, RATE, &usual());
        for acting in [0.0, 1.0] {
            let mut pose = rest.clone();
            stance.lay(&clips.skeleton, &usual(), acting, &mut pose);
            for (index, name) in clips.bones().enumerate() {
                let turned = apart(rest.bones()[index].rotation, pose.bones()[index].rotation);
                let expected = match name {
                    "head" => 75.0,
                    "arm_r" => 75.0 * acting,
                    _ => 0.0,
                };
                assert!((turned - expected).abs() < 1.0, "{name}: {turned}");
            }
            let head = clips.skeleton.head().unwrap();
            // Up is up: the front of the head (-Z) goes the way of the pitch.
            let front = pose.bones()[head].rotation * Vec3::NEG_Z;
            assert!(front.y * pitch > 0.0);
        }
    }
}

/// A pack says how far its character turns: one that never moves its hips aside nor its head, and one
/// whose head alone looks.
#[test]
fn a_pack_says_how_far_it_turns() {
    let stiff = turns("hips_most: 0, torso_most: 0, head_most: 0, head_up_most: 0");
    let owl = turns("hips_most: 0, torso_share: 0, head_most: 90");
    for (turns, expected) in [(stiff, (0.0, 0.0)), (owl, (0.0, 50.0))] {
        let mut stance = Stance::default();
        let look = |yaw: f32| Bearing {
            heading: None,
            look: Some(Look {
                yaw: yaw.to_radians(),
                pitch: 1.0,
            }),
            upright: true,
        };
        stance.follow(FRAME, look(0.0), RATE, &turns);
        for _ in 0..240 {
            stance.follow(FRAME, look(50.0), RATE, &turns);
        }
        let (torso, head) = stance.shares(&turns);
        assert_near(degrees(torso), expected.0);
        assert_near(degrees(head), expected.1);
        assert!(stance.pitch <= turns.pitch_most + 1e-4);
    }
}

/// Those of a character whose pack says `poise`.
fn turns(poise: &str) -> Turns {
    Turns::of(&saying(poise))
}
