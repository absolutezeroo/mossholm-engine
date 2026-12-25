use super::super::clips::BonePose;
use super::super::clips::tests::{apart, shipped_clips};
use super::*;

const FADE: Duration = Duration::from_millis(200);

fn pose(fades: &Fades, clips: &Clips) -> Vec<BonePose> {
    let mut pose = Pose::default();
    pose.rest(&clips.skeleton);
    fades.lay(clips, &mut pose);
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
    let mut fades = Fades::new(Anim::Idle);
    let mut poses = Vec::new();
    for frame in 0..rate {
        // At 0 s, 0.3 s and 0.4 s: whole frames at every rate used.
        if frame == 0 {
            fades.start(Anim::Walk, FADE);
            fades.set_speed(1.3);
        } else if frame * 10 == rate * 3 {
            fades.start(Anim::JumpStart, FADE);
        } else if frame * 10 == rate * 4 {
            fades.start(Anim::Run, FADE);
        }
        fades.advance(1.0 / rate as f32, clips);
        if (frame + 1) * 20 % rate == 0 {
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
    let mut fades = Fades::new(Anim::Tread);
    fades.start(Anim::Run, FADE);
    fades.advance(0.05, &clips);
    let before = pose(&fades, &clips);
    fades.start(Anim::Fall, FADE);
    assert!(widest(&before, &pose(&fades, &clips)) < 0.1);
    fades.advance(0.001, &clips);
    assert!(widest(&before, &pose(&fades, &clips)) < 3.0);
}

#[test]
fn what_is_hidden_is_forgotten_and_a_clip_played_once_ends() {
    let clips = shipped_clips();
    let mut fades = Fades::new(Anim::Idle);
    fades.start(Anim::JumpStart, FADE);
    assert!(!fades.done(&clips));
    fades.advance(0.1, &clips);
    assert_eq!(fades.under.len(), 1);
    fades.advance(0.15, &clips);
    assert!(fades.under.is_empty());
    assert!(fades.done(&clips));
    // No fade: at once.
    fades.start(Anim::Walk, Duration::ZERO);
    fades.advance(0.0, &clips);
    assert!(fades.under.is_empty());
    fades.advance(100.0, &clips);
    assert!(!fades.done(&clips), "a loop never ends");
}

/// Changing every frame, faster than anything comes in, never piles clips up without end.
#[test]
fn changes_at_every_frame_stay_bounded() {
    let clips = shipped_clips();
    let mut fades = Fades::new(Anim::Idle);
    for frame in 0..1000 {
        fades.start(Anim::ALL[frame % 8], FADE);
        fades.advance(1.0 / 60.0, &clips);
        assert!(fades.under.len() <= 13, "{}", fades.under.len());
    }
}
