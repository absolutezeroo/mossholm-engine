//! What posing characters costs, ours against Bevy's graph (ADR 0074's condition): a frame of
//! each on the same bones, every character changing clip. By hand, with our crate optimised as Bevy
//! is: the command and the last times are in `docs/specs/animations.md`.

use std::time::Instant;

use bevy::animation::{AnimatedBy, AnimationPlugin, AnimationTargetId, animated_field};
use bevy::time::TimeUpdateStrategy;

use super::clips::tests::shipped_clips;
use super::*;

const FRAMES: usize = 300;

/// An app of `characters` skeletons, `spawn` given each one's bones.
fn app(
    characters: usize,
    clips: &Clips,
    mut spawn: impl FnMut(&mut World, Vec<(String, Entity)>),
) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TransformPlugin,
        AnimationPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.finish();
    app.cleanup();
    for _ in 0..characters {
        let bones: Vec<_> = clips
            .bones()
            .map(str::to_owned)
            .map(|name| (name, app.world_mut().spawn(Transform::default()).id()))
            .collect();
        spawn(app.world_mut(), bones);
    }
    app
}

/// The middle frame, in microseconds.
fn frame(mut app: App) -> f64 {
    let mut frames: Vec<f64> = (0..FRAMES)
        .map(|_| {
            let started = Instant::now();
            app.update();
            started.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    frames.sort_by(f64::total_cmp);
    frames[FRAMES / 2]
}

fn bevys(characters: usize, clip_count: usize, clips: &Clips) -> f64 {
    let mut graph = AnimationGraph::new();
    let nodes: Vec<_> = (0..clip_count)
        .map(|_| {
            let mut clip = AnimationClip::default();
            for bone in clips.bones() {
                let turns = (0..10).map(|key| {
                    let at = key as f32 * 0.05;
                    (at, Quat::from_rotation_x(at.sin()))
                });
                clip.add_curve_to_target(
                    AnimationTargetId::from_iter([bone]),
                    AnimatableCurve::new(
                        animated_field!(Transform::rotation),
                        AnimatableKeyframeCurve::new(turns).unwrap(),
                    ),
                );
            }
            clip
        })
        .collect();
    let mut played = Vec::new();
    let mut app = app(0, clips, |_, _| {});
    for clip in nodes {
        let clip = app
            .world_mut()
            .resource_mut::<Assets<AnimationClip>>()
            .add(clip);
        played.push(graph.add_clip(clip, 1.0, graph.root));
    }
    let graph = app
        .world_mut()
        .resource_mut::<Assets<AnimationGraph>>()
        .add(graph);
    for _ in 0..characters {
        let mut player = AnimationPlayer::default();
        let mut transitions = AnimationTransitions::new();
        for clip in &played[..2] {
            transitions
                .play(&mut player, *clip, Duration::from_secs(3600))
                .repeat();
        }
        let root = app
            .world_mut()
            .spawn((player, transitions, AnimationGraphHandle(graph.clone())))
            .id();
        for bone in clips.bones() {
            app.world_mut().spawn((
                Transform::default(),
                AnimationTargetId::from_iter([bone]),
                AnimatedBy(root),
            ));
        }
    }
    frame(app)
}

fn ours(characters: usize, clips: &Clips) -> f64 {
    #[derive(Resource)]
    struct Kit(Clips);
    fn pose(
        kit: Res<'_, Kit>,
        mut animators: Query<'_, '_, &mut Animator>,
        mut bones: Query<'_, '_, &mut Transform, BonesOnly>,
    ) {
        for mut animator in &mut animators {
            animator.fades.advance(0.0001, 0.0001, &kit.0.slots);
            animator.build(&kit.0);
            animator.write(&kit.0, &mut bones);
        }
    }
    let mut app = app(characters, clips, |world, bones| {
        let bones = bones.into_iter().map(|(_, bone)| {
            world.entity_mut(bone).insert(ClipBone);
            Joint {
                bone: Some(bone),
                mid: None,
            }
        });
        let mut animator = Animator::new(bones.collect());
        animator
            .fades
            .start(BodySlot::Walk, Duration::from_secs(3600), &clips.slots);
        world.spawn(animator);
    });
    app.insert_resource(Kit(clips.clone()))
        .add_systems(Update, pose);
    frame(app)
}

#[test]
#[ignore = "measurement: run it by hand"]
fn posing_costs() {
    let clips = shipped_clips();
    println!("characters | nothing | Bevy, 8 clips | Bevy, 60 clips | ours (us a frame, middle)");
    for characters in [100, 300, 1000] {
        let nothing = frame(app(characters, &clips, |_, _| {}));
        let [few, many] = [8, 60].map(|count| bevys(characters, count, &clips));
        let ours = ours(characters, &clips);
        println!("{characters} | {nothing:.0} | {few:.0} | {many:.0} | {ours:.0}");
    }
}
