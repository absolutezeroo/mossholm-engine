//! The shipped player's model stands in for a part that moves: it has the clips.

use super::super::clips::BonePose;
use super::super::clips::tests::{apart, shipped_model};
use super::*;

/// The clips `plays` names, each `(slot, clip, stride)`, read from the shipped model.
fn read(plays: &[(BodySlot, &str, Option<f32>)]) -> (Option<PartClips>, Vec<String>) {
    let (app, model) = shipped_model();
    let world = app.world();
    let plays = plays.iter().map(|&(slot, clip, stride)| {
        let clip = PartClip {
            clip: clip.to_owned(),
            stride,
            fade_ms: Some(200),
        };
        (slot, clip)
    });
    PartClips::read(
        world.resource::<Assets<Gltf>>().get(&model).unwrap(),
        world.resource::<Assets<GltfNode>>(),
        world.resource::<Assets<AnimationClip>>(),
        &plays.collect(),
    )
}

fn part(plays: &[(BodySlot, &str, Option<f32>)]) -> PartAnimator {
    let (clips, problems) = read(plays);
    assert!(problems.is_empty(), "{problems:?}");
    PartAnimator::new(Entity::PLACEHOLDER, Arc::new(clips.unwrap()), Vec::new())
}

/// The part after `frames` of a sixtieth of a second in `body`, `travelled` blocks each.
fn played(part: &mut PartAnimator, body: BodySlot, travelled: f32, frames: u32) -> Vec<BonePose> {
    for _ in 0..frames {
        part.advance(1.0 / 60.0, (body, travelled), &AnimationSettings::default());
    }
    part.pose.bones().to_vec()
}

/// The widest turn of a bone between two poses, in degrees.
fn widest(a: &[BonePose], b: &[BonePose]) -> f32 {
    assert!(a.len() == b.len() && !a.is_empty());
    let turns = a.iter().zip(b).map(|(a, b)| apart(a.rotation, b.rotation));
    turns.fold(0.0, f32::max)
}

/// Each movement of the body plays its clip, one that has none its neighbour's, coming in without a jump.
#[test]
fn a_part_follows_the_movements_of_the_body() {
    let mut part = part(&[
        (BodySlot::Idle, "idle", None),
        (BodySlot::Walk, "walk", Some(2.0)),
    ]);
    let still = played(&mut part, BodySlot::Idle, 0.0, 1);
    let coming = played(&mut part, BodySlot::Walk, 0.05, 1);
    assert!(widest(&still, &coming) < 10.0);
    let walking = played(&mut part, BodySlot::Walk, 0.05, 14);
    assert!(widest(&still, &walking) > 10.0);
    // A run has no clip of its own: the walk's goes on, on the same foot.
    let before = part.fades.as_ref().unwrap().steps(&part.clips.slots);
    let running = played(&mut part, BodySlot::Run, 0.0, 1);
    assert_eq!(part.fades.as_ref().unwrap().current(), BodySlot::Walk);
    let after = part.fades.as_ref().unwrap().steps(&part.clips.slots);
    assert!((before.0 - after.0).abs() < 1e-6);
    assert!(widest(&walking, &running) < 1.0);
}

/// Without a clip for a body at rest, the part goes back to how its model is.
#[test]
fn a_part_without_an_idle_clip_rests_as_its_model() {
    let mut part = part(&[(BodySlot::Walk, "walk", Some(2.0))]);
    let rest: Vec<_> = part.clips.skeleton.rests().copied().collect();
    played(&mut part, BodySlot::Walk, 0.05, 20);
    let back = played(&mut part, BodySlot::Idle, 0.0, 30);
    assert!(widest(&rest, &back) < 0.1);
}

/// What cannot be played is told, and leaves its movement to the others.
#[test]
fn a_clip_that_is_not_there_is_told() {
    let (clips, problems) = read(&[
        (BodySlot::Idle, "idle", None),
        (BodySlot::Fly, "soar", None),
    ]);
    assert_eq!(clips.unwrap().slots.owner(BodySlot::Fly), BodySlot::Idle);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("fly: `soar`"), "{problems:?}");
    let (clips, problems) = read(&[(BodySlot::Fly, "soar", None)]);
    assert!(clips.is_none());
    assert_eq!(problems.len(), 1);
}

/// The nodes of a part go where its wearer's body takes them; one whose wearer is gone is left as it is.
#[test]
fn the_nodes_of_a_part_are_written() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<AnimationSettings>()
        .add_systems(Update, follow_bodies);
    let clips = Arc::new(read(&[(BodySlot::Idle, "idle", None)]).0.unwrap());
    let world = app.world_mut();
    let wearer = world.spawn(Animator::new(Vec::new())).id();
    let far = Transform::from_xyz(9.0, 9.0, 9.0);
    let mut hang = |wearer: Entity| {
        let bones: Vec<_> = clips
            .bones()
            .map(|_| Some(world.spawn((PartBone, far)).id()))
            .collect();
        world.spawn(PartAnimator::new(wearer, clips.clone(), bones.clone()));
        bones
    };
    let (worn, left) = (hang(wearer), hang(Entity::PLACEHOLDER));
    app.update();
    let at = |bone: &Option<Entity>| *app.world().get::<Transform>(bone.unwrap()).unwrap();
    assert!(
        worn.iter()
            .all(|bone| at(bone).translation != far.translation)
    );
    assert!(left.iter().all(|bone| at(bone) == far));
}

/// What borrowed clips move is counted after the model's own: one that would be too many is left out, and another still fits.
#[test]
fn a_borrowed_clip_that_moves_too_much_is_left_out_alone() {
    let many: Vec<String> = (0..MOST_BONES).map(|at| format!("bone_{at}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let mut names: HashSet<&str> = ["body", "bone_0"].into_iter().collect();
    let why = make_room(&mut names, &many).unwrap();
    assert!(why.contains("33 nodes, at most 32"), "{why}");
    assert_eq!(names.len(), 2);
    assert_eq!(make_room(&mut names, &many[..MOST_BONES - 1]), None);
    assert_eq!(names.len(), MOST_BONES);
}
