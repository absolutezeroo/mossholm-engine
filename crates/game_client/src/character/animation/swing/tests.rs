use super::super::Clips;
use super::super::clips::tests::shipped_clips;
use super::*;

const FADES: (f32, f32) = (0.08, 0.2);
const FRAME: f32 = 1.0 / 60.0;

fn clip(clips: &Clips) -> &SwingClip {
    clips.swing.as_ref().unwrap()
}

/// Mines for `needed` seconds then breaks, at 60 frames a second from where `swing` is: the
/// cycles at each frame, the last one that of the break.
fn mine(swing: &mut Swing, start: u32, needed: f32, clip: &SwingClip) -> Vec<f32> {
    let mut cycles = Vec::new();
    let mut elapsed = 0.0;
    while elapsed < needed {
        let mined = Mined {
            start,
            elapsed,
            needed,
        };
        swing.advance(FRAME, Some(mined), false, clip, FADES);
        cycles.push(swing.cycle);
        elapsed += FRAME;
    }
    swing.advance(FRAME, None, true, clip, FADES);
    cycles.push(swing.cycle);
    cycles
}

/// Whatever a block takes, and wherever the arm is when it starts: a contact falls on the frame
/// it goes, at a pace near the clip's own once there is the time for it, and the arm never goes
/// back.
#[test]
fn the_last_contact_falls_on_the_break() {
    let clips = shipped_clips();
    let clip = clip(&clips);
    let contact = clip.contact_share();
    // Under 6 ticks the arm may be too far round to be on time at its fastest: the next test.
    for ticks in 6..=300 {
        let needed = ticks as f32 / 30.0;
        let mut swing = Swing::default();
        for start in 0..3 {
            let from = swing.cycle.fract();
            let cycles = mine(&mut swing, start, needed, clip);
            let at = cycles.last().unwrap().fract();
            assert!(
                (at - contact).abs() < 0.06,
                "{ticks} ticks, start {start}: broke at {at}, contact at {contact}"
            );
            assert!(cycles.windows(2).all(|pair| pair[1] >= pair[0]));
            let pace = (cycles.last().unwrap() - from) / needed * clip.clip.length();
            assert!(pace <= FASTEST + 0.2, "{ticks} ticks: pace {pace}");
            if needed > 1.0 {
                assert!((0.7..1.4).contains(&pace), "{ticks} ticks: pace {pace}");
            }
            // Until the next block.
            for _ in 0..3 {
                swing.advance(FRAME, None, false, clip, FADES);
            }
        }
    }
}

/// A block that goes faster than an arm: it still strikes, once, a little late.
#[test]
fn an_arm_too_slow_for_the_block_lands_late() {
    let clips = shipped_clips();
    let clip = clip(&clips);
    let mut swing = Swing::default();
    mine(&mut swing, 0, 1.0 / 30.0, clip);
    assert!(swing.owed.is_some());
    let mut frames = 0;
    while swing.owed.is_some() {
        swing.advance(FRAME, None, false, clip, FADES);
        frames += 1;
    }
    assert!((1..8).contains(&frames), "{frames}");
    assert!((swing.cycle - clip.contact_share()).abs() < 1e-4);
}

/// A block that takes no time: the arm comes in and strikes at once, then goes back to rest.
#[test]
fn a_block_gone_at_once_is_struck() {
    let clips = shipped_clips();
    let clip = clip(&clips);
    let mut swing = Swing::default();
    swing.advance(FRAME, None, true, clip, FADES);
    let mut shown: f32 = 0.0;
    for _ in 0..6 {
        swing.advance(FRAME, None, false, clip, FADES);
        shown = shown.max(swing.shown);
    }
    assert!(swing.owed.is_none(), "{swing:?}");
    assert!(shown > 0.9, "{shown}");
    for _ in 0..30 {
        swing.advance(FRAME, None, false, clip, FADES);
    }
    assert!(swing.shown <= 0.0);
}

/// Let go before the contact, the arm comes down where it is: nothing is struck.
#[test]
fn an_arm_let_go_strikes_nothing_and_leaves_no_trace() {
    let clips = shipped_clips();
    let clip = clip(&clips);
    let mut swing = Swing::default();
    let mined = |elapsed| {
        Some(Mined {
            start: 1,
            elapsed,
            needed: 3.0,
        })
    };
    for frame in 0..8 {
        swing.advance(FRAME, mined(frame as f32 * FRAME), false, clip, FADES);
    }
    let held = swing.cycle;
    assert!(held < clip.contact_share());
    for _ in 0..30 {
        swing.advance(FRAME, None, false, clip, FADES);
        assert!(swing.shown <= 0.0 || (swing.cycle - held).abs() < 1e-6);
    }
    let mut pose = Pose::default();
    pose.rest(&clips.skeleton);
    let rest = pose.bones().to_vec();
    swing.lay(&clips.skeleton, clip, &mut pose);
    assert_eq!(pose.bones(), rest);
}
