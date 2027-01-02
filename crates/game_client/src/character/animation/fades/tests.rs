use super::super::clips::BonePose;
use super::super::clips::tests::{apart, shipped_clips};
use super::*;
use crate::character::animation::Clips;
use bevy::math::{Isometry3d, Vec3};

const FADE: Duration = Duration::from_millis(200);

fn pose(fades: &Fades, clips: &Clips) -> Vec<BonePose> {
    let mut pose = Pose::default();
    pose.rest(&clips.skeleton);
    fades.lay(&clips.slots, &mut pose);
    pose.bones().to_vec()
}

/// The widest turn of a bone between two poses, in degrees.
fn widest(a: &[BonePose], b: &[BonePose]) -> f32 {
    assert_eq!(a.len(), b.len());
    assert!(!a.is_empty());
    a.iter()
        .zip(b)
        .map(|(a, b)| apart(a.rotation, b.rotation))
        .fold(0.0, f32::max)
}

/// Walk, jump, walk again before the jump is in, at `rate` frames a second for `seconds`.
fn played(rate: u32, clips: &Clips) -> Vec<Vec<BonePose>> {
    let mut fades = Fades::new(BodySlot::Idle);
    let mut poses = Vec::new();
    for frame in 0..rate {
        // At 0 s, 0.3 s and 0.4 s: whole frames at every rate used.
        if frame == 0 {
            fades.start(BodySlot::Walk, FADE, &clips.slots);
        } else if frame * 10 == rate * 3 {
            fades.start(BodySlot::JumpStart, FADE, &clips.slots);
        } else if frame * 10 == rate * 4 {
            fades.start(BodySlot::Run, FADE, &clips.slots);
        }
        let seconds = 1.0 / rate as f32;
        fades.advance(seconds, 4.0 * seconds, &clips.slots);
        if ((frame + 1) * 20).is_multiple_of(rate) {
            poses.push(pose(&fades, clips));
        }
    }
    poses
}

#[test]
fn the_pose_does_not_depend_on_the_frame_rate() {
    let clips = shipped_clips();
    let (slow, fast) = (played(20, &clips), played(240, &clips));
    assert_eq!(slow.len(), 20);
    for (at, (slow, fast)) in slow.iter().zip(&fast).enumerate() {
        let off = widest(slow, fast);
        assert!(off < 0.5, "{at}: {off} degrees apart");
    }
}

/// A clip that starts while the last one is still coming in: the pose goes on from where it was
/// (Bevy's transitions drop the older one there, and the pose jumps).
#[test]
fn a_change_in_the_middle_of_a_change_does_not_jump() {
    let clips = shipped_clips();
    let mut fades = Fades::new(BodySlot::Tread);
    fades.start(BodySlot::Run, FADE, &clips.slots);
    fades.advance(0.05, 0.0, &clips.slots);
    let before = pose(&fades, &clips);
    fades.start(BodySlot::Fall, FADE, &clips.slots);
    assert!(widest(&before, &pose(&fades, &clips)) < 0.1);
    fades.advance(0.001, 0.0, &clips.slots);
    assert!(widest(&before, &pose(&fades, &clips)) < 3.0);
}

#[test]
fn what_is_hidden_is_forgotten_and_a_clip_played_once_ends() {
    let clips = shipped_clips();
    let mut fades = Fades::new(BodySlot::Idle);
    fades.start(BodySlot::JumpStart, FADE, &clips.slots);
    assert!(!fades.done(&clips.slots));
    fades.advance(0.1, 0.0, &clips.slots);
    assert_eq!(fades.under.len(), 1);
    fades.advance(0.15, 0.0, &clips.slots);
    assert!(fades.under.is_empty());
    fades.advance(
        clips.of(BodySlot::JumpStart).clip.length(),
        0.0,
        &clips.slots,
    );
    assert!(fades.done(&clips.slots));
    // No fade: at once.
    fades.start(BodySlot::Walk, Duration::ZERO, &clips.slots);
    fades.advance(0.0, 0.0, &clips.slots);
    assert!(fades.under.is_empty());
    fades.advance(100.0, 0.0, &clips.slots);
    assert!(!fades.done(&clips.slots), "a loop never ends");
}

/// Changing every frame, faster than anything comes in, never piles clips up without end.
#[test]
fn changes_at_every_frame_stay_bounded() {
    let clips = shipped_clips();
    let mut fades = Fades::new(BodySlot::Idle);
    for frame in 0..1000 {
        fades.start(BodySlot::ALL[frame % 12], FADE, &clips.slots);
        fades.advance(1.0 / 60.0, 0.0, &clips.slots);
        assert!(fades.under.len() <= 13, "{}", fades.under.len());
    }
}

/// The corners of each sole, `[right, left]`, from between the feet at rest.
fn soles(clips: &Clips, held: &[BonePose]) -> [[Vec3; 4]; 2] {
    const TEXEL: f32 = 1.0 / 16.0;
    let bone = |name: &str| {
        let bone = held[clips.bones().position(|bone| bone == name).unwrap()];
        Isometry3d::new(bone.translation, bone.rotation)
    };
    ["r", "l"].map(|side| {
        let limb = ["leg", "shin", "foot"].map(|part| bone(&format!("{part}_{side}")));
        let foot = bone("root") * bone("hips") * limb[0] * limb[1] * limb[2];
        let corners = [(-2.0, 2.0), (-2.0, -2.0), (2.0, 2.0), (2.0, -2.0)];
        corners.map(|(x, z)| foot * (Vec3::new(x, -2.0, z) * TEXEL))
    })
}

/// ADR 0074's condition for the gaits: a foot that carries the body is on the ground, and what of it
/// touches stays where it is, within a tenth of the ground's speed, forward and backward, at the speeds
/// of the shipped bodies and at any frame rate.
#[test]
fn a_foot_that_carries_the_body_does_not_slide() {
    let clips = shipped_clips();
    // When each foot starts to carry, in the cycle, and for how long (`tools/character_models`).
    for (gait, landed, carries, speeds) in [
        (BodySlot::Walk, [0.03, 0.565], 0.15, [3.0, 4.31, 5.0]),
        (BodySlot::Run, [0.135, 0.59], 0.125, [3.9, 5.59, 6.5]),
        (BodySlot::Sneak, [0.0, 0.5], 0.625, [0.9, 1.3, 1.5]),
    ] {
        for (speed, rate) in speeds
            .into_iter()
            .flat_map(|speed| [(speed, 60.0), (-speed, 144.0)])
        {
            let mut fades = Fades::new(BodySlot::Idle);
            fades.start(gait, Duration::ZERO, &clips.slots);
            fades.advance(0.0, 0.0, &clips.slots);
            let mut carried = 0;
            let mut before = (fades.step, soles(&clips, &pose(&fades, &clips)));
            for _ in 0..600 {
                fades.advance(1.0 / rate, speed / rate, &clips.slots);
                let now = (fades.step, soles(&clips, &pose(&fades, &clips)));
                for (side, landed) in landed.into_iter().enumerate() {
                    let on_ground = |step: f32| {
                        let since = (step - landed).rem_euclid(1.0);
                        (0.0..carries).contains(&since)
                    };
                    if !on_ground(before.0) || !on_ground(now.0) {
                        continue;
                    }
                    carried += 1;
                    // A foot rolls: its heel touches first, its toes last, one side before the other.
                    let corners = before.1[side].into_iter().zip(now.1[side]);
                    let (was, is) = corners
                        .min_by(|a, b| (a.0.y + a.1.y).total_cmp(&(b.0.y + b.1.y)))
                        .unwrap();
                    // The body goes to -Z: a foot that stays goes back under it.
                    let slid = (is.z - was.z) * rate - speed;
                    assert!(
                        slid.abs() < 0.1 * speed.abs(),
                        "{gait:?} at {speed}: slides at {slid} at {}",
                        now.0
                    );
                    let lowest = now.1[side]
                        .map(|at| at.y)
                        .into_iter()
                        .fold(f32::MAX, f32::min);
                    assert!(
                        lowest.abs() < 0.3 / 16.0,
                        "{gait:?} at {speed}: {lowest} off the ground at {}",
                        now.0
                    );
                }
                before = now;
            }
            assert!(carried > 100, "{gait:?}: {carried}");
        }
    }
}

/// From a walk to a run and to a sneak, the same foot stays in front; from standing, the right
/// foot leaves first.
#[test]
fn the_gaits_share_their_steps() {
    let clips = shipped_clips();
    let mut fades = Fades::new(BodySlot::Idle);
    fades.start(BodySlot::Walk, FADE, &clips.slots);
    fades.advance(0.1, 0.5, &clips.slots);
    assert!((fades.step - 0.5 / clips.of(BodySlot::Walk).stride.unwrap()).abs() < 1e-6);
    let step = fades.step;
    fades.start(BodySlot::Run, FADE, &clips.slots);
    assert_eq!(fades.step, step);
    fades.advance(1.0, 0.0, &clips.slots);
    assert_eq!(fades.step, step, "still: the feet too");
    fades.start(BodySlot::Idle, FADE, &clips.slots);
    fades.advance(1.0, 0.0, &clips.slots);
    fades.start(BodySlot::Walk, FADE, &clips.slots);
    assert_eq!(fades.step, 0.0);
}

/// From a walk to a run, the cycle goes on by the stride of each as much as it shows: by that of the walk as the run starts, by
/// that of the run once it is in, and never by more nor less than the two.
#[test]
fn the_step_goes_on_by_the_gaits_that_show() {
    let clips = shipped_clips();
    let of = |slot| clips.of(slot).stride.unwrap();
    let (walk, run) = (of(BodySlot::Walk), of(BodySlot::Run));
    assert!(run > walk);
    let mut fades = Fades::new(BodySlot::Walk);
    let goes = |fades: &Fades| fades.stride(0.0, &clips.slots).unwrap();
    assert!((goes(&fades) - walk).abs() < 1e-4);
    fades.start(BodySlot::Run, FADE, &clips.slots);
    assert!((goes(&fades) - walk).abs() < 1e-4);
    let mut last = walk;
    for _ in 0..20 {
        fades.advance(0.01, 0.0, &clips.slots);
        let now = goes(&fades);
        assert!(now > last - 1e-4 && now < run + 1e-4, "{now} after {last}");
        last = now;
    }
    fades.advance(0.01, 0.0, &clips.slots);
    assert!((goes(&fades) - run).abs() < 1e-4);
    // What stands has no stride of its own: the gait that leaves goes on by its own.
    fades.start(BodySlot::Idle, FADE, &clips.slots);
    fades.advance(0.1, 0.0, &clips.slots);
    assert!((goes(&fades) - run).abs() < 1e-4);
}
