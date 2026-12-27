//! The shipped models, moved by the bodies of their kinds.

use bevy::gltf::{Gltf, GltfNode};
use game_content::creature_looks::CreatureLooks;
use game_sim::BodyMotion;

use super::super::clips::BonePose;
use super::super::clips::tests::{apart, loaded};
use super::*;
use crate::content::{default_content_dir, load_creature_looks};

const FRAME: f32 = 1.0 / 60.0;

fn looks() -> CreatureLooks {
    load_creature_looks(&default_content_dir(), None).unwrap()
}

fn animator(looks: &CreatureLooks, name: &str) -> CreatureAnimator {
    let look = &looks[name];
    let (app, model) = loaded(
        &default_content_dir(),
        format!("{}/{}", look.pack, look.model),
    );
    let world = app.world();
    let (clips, problems) = PartClips::read(
        world.resource::<Assets<Gltf>>().get(&model).unwrap(),
        world.resource::<Assets<GltfNode>>(),
        world.resource::<Assets<AnimationClip>>(),
        &look.plays,
    );
    assert!(problems.is_empty(), "{name}: {problems:?}");
    CreatureAnimator::new(Arc::new(clips.unwrap()), Vec::new())
}

fn motion(speed: f32, on_ground: bool) -> Motion {
    Motion {
        speed,
        vertical: if on_ground { 0.0 } else { -8.0 },
        on_ground,
        sneaking: false,
        flying: false,
        lying: false,
        climbing: false,
        gait: Gait::of(&BodyMotion::DEFAULT),
        fluid: None,
    }
}

fn played(animator: &mut CreatureAnimator, motion: Motion, frames: u32) -> Vec<BonePose> {
    for _ in 0..frames {
        animator.advance(FRAME, motion, &AnimationSettings::default());
    }
    animator.pose.bones().to_vec()
}

fn widest(a: &[BonePose], b: &[BonePose]) -> f32 {
    assert!(a.len() == b.len() && !a.is_empty());
    let turns = a.iter().zip(b).map(|(a, b)| apart(a.rotation, b.rotation));
    turns.fold(0.0, f32::max)
}

/// Every shipped creature has its three clips, and walks and runs without a jump of its legs.
#[test]
fn the_shipped_creatures_move() {
    let looks = looks();
    assert!(!looks.is_empty());
    let gait = Gait::of(&BodyMotion::DEFAULT);
    for name in looks.keys() {
        let mut animator = animator(&looks, name);
        played(&mut animator, motion(0.0, true), 30);
        assert_eq!(animator.fades.current(), BodySlot::Idle, "{name}");
        let still = animator.pose.bones().to_vec();
        for (speed, slot) in [(gait.walk, BodySlot::Walk), (gait.run, BodySlot::Run)] {
            played(&mut animator, motion(speed, true), 1);
            assert_eq!(animator.fades.current(), slot, "{name}");
            let mut stepped: f32 = 0.0;
            for _ in 0..60 {
                let now = played(&mut animator, motion(speed, true), 1);
                stepped = stepped.max(widest(&still, &now));
            }
            assert!(stepped > 10.0, "{name}: {slot:?}: {stepped}");
        }
    }
}

/// One without a clip for a fall goes on standing, and walks again where it lands; one with wings beats them.
#[test]
fn one_falls_with_what_it_has() {
    let looks = looks();
    for (name, falls) in [
        ("mossholm_survival:cow", BodySlot::Idle),
        ("mossholm_survival:hen", BodySlot::Fall),
    ] {
        let mut animator = animator(&looks, name);
        let walk = Gait::of(&BodyMotion::DEFAULT).walk;
        played(&mut animator, motion(walk, true), 20);
        played(&mut animator, motion(walk, false), 20);
        assert_eq!(animator.fades.current(), falls, "{name}");
        played(&mut animator, motion(walk, true), 1);
        assert_eq!(animator.fades.current(), BodySlot::Walk, "{name}");
    }
}
