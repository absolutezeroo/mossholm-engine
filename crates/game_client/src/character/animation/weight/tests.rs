use std::f32::consts::PI;

use super::super::clips::tests::{apart, saying, shipped_clips};
use super::*;

const FRAME: f32 = 1.0 / 60.0;
const WALK: Vec3 = Vec3::new(0.0, 0.0, -4.3);

/// A character whose packs say nothing of it.
fn usual() -> Heft {
    Heft::of(&CharacterAnimations::default())
}

fn go(weight: &mut Weight, velocity: Vec3, on_ground: bool, frames: u32) {
    for _ in 0..frames {
        weight.advance(FRAME, velocity, on_ground, &usual());
    }
}

/// Leans the way it starts, back when it stops, into a turn; straight at a steady speed, however
/// fast.
#[test]
fn a_body_leans_into_a_change_of_speed_only() {
    let mut weight = Weight::default();
    go(&mut weight, WALK, true, 6);
    assert!(weight.lean.z.to_degrees() < -3.0, "{weight:?}");
    go(&mut weight, WALK, true, 120);
    assert!(weight.lean.length().to_degrees() < 0.1, "{weight:?}");
    go(&mut weight, Vec3::ZERO, true, 6);
    assert!(weight.lean.z.to_degrees() > 3.0, "{weight:?}");
    let mut turning = Weight::default();
    go(&mut turning, WALK, true, 120);
    go(&mut turning, Vec3::new(4.3, 0.0, 0.0), true, 6);
    assert!(turning.lean.x.to_degrees() > 3.0, "{turning:?}");
    let mut thrown = Weight::default();
    go(&mut thrown, Vec3::new(500.0, 0.0, 0.0), true, 30);
    assert!(thrown.lean.length() <= usual().lean_most + 1e-5);
}

/// Going down stairs a block at a time, or jumping: calm. From high: it folds, then stands up.
#[test]
fn a_landing_shows_by_the_speed_of_the_fall() {
    let fall = |speed: f32| {
        let mut weight = Weight::default();
        go(&mut weight, Vec3::NEG_Y * speed, false, 10);
        let mut most: f32 = 0.0;
        for _ in 0..20 {
            go(&mut weight, Vec3::ZERO, true, 1);
            most = most.max(weight.folded);
        }
        go(&mut weight, Vec3::ZERO, true, 120);
        assert!(weight.folded < 0.01, "{speed}: {weight:?}");
        most
    };
    assert!(fall(8.0) <= 0.0 && fall(9.0) <= 0.0);
    let (low, high) = (fall(15.0), fall(40.0));
    assert!(low > 0.1 && high > 2.0 * low, "{low} {high}");
    assert!(high <= 1.0);
}

/// Whatever way the model faces, it is the torso that leans, towards the movement; the legs stay.
#[test]
fn the_torso_leans_towards_the_movement() {
    let clips = shipped_clips();
    let mut rest = Pose::default();
    rest.rest(&clips.skeleton);
    let mut weight = Weight::default();
    go(&mut weight, WALK, true, 8);
    for facing in [0.0, 1.0, PI, -2.0].map(Quat::from_rotation_y) {
        let mut pose = rest.clone();
        weight.lay(&clips.skeleton, &usual(), facing, &mut pose);
        for (index, name) in clips.bones().enumerate() {
            let turned = apart(rest.bones()[index].rotation, pose.bones()[index].rotation);
            let leans = matches!(name, "body" | "head");
            assert_eq!(turned > 1.0, leans, "{name}: {turned}");
        }
        let torso = clips.skeleton.torso().unwrap();
        let top = facing * (pose.bones()[torso].rotation * Vec3::Y);
        assert!(top.z < -0.03 && top.x.abs() < 0.01, "{top}");
    }
}

/// A pack makes a body that neither leans nor folds.
#[test]
fn a_pack_takes_the_weight_away() {
    let none = Heft::of(&saying("lean: 0, land_fold: 0"));
    let clips = shipped_clips();
    let mut rest = Pose::default();
    rest.rest(&clips.skeleton);
    let mut weight = Weight::default();
    weight.advance(FRAME, WALK + Vec3::NEG_Y * 40.0, false, &none);
    for _ in 0..6 {
        weight.advance(FRAME, Vec3::ZERO, true, &none);
        let mut pose = rest.clone();
        weight.lay(&clips.skeleton, &none, Quat::IDENTITY, &mut pose);
        for (rest, posed) in rest.bones().iter().zip(pose.bones()) {
            assert!(apart(rest.rotation, posed.rotation) < 0.1);
        }
    }
}
