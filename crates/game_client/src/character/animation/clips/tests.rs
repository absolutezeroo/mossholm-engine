//! The tables against Bevy's own reading of the shipped clips, and how poses are laid.

use std::time::{Duration, Instant};

use bevy::asset::LoadState;
use bevy::gltf::{GltfPlugin, GltfSkin};
use bevy::image::ImagePlugin;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::world_serialization::WorldSerializationPlugin;

use super::super::{Anim, Animator, BonesOnly, ClipBone, Clips, Joint, MID};
use super::*;
use crate::content::{default_content_dir, load_player_characters};

/// An app that has loaded the shipped player's model, and the model.
fn shipped_model() -> (App, Handle<Gltf>) {
    let content = default_content_dir();
    let character = load_player_characters(&content).unwrap().first;
    let shape = &character.def.shapes[&character.def.defaults.shape];
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: content.to_str().unwrap().to_owned(),
            ..default()
        },
        ImagePlugin::default_nearest(),
        WorldSerializationPlugin,
        GltfPlugin::default(),
    ))
    .init_asset::<Mesh>()
    .init_asset::<SkinnedMeshInverseBindposes>()
    .init_asset::<AnimationClip>()
    .init_asset::<AnimationGraph>()
    .init_asset::<StandardMaterial>();
    app.finish();
    app.cleanup();
    let server = app.world().resource::<AssetServer>().clone();
    let model = server.load(format!("{}/{}", character.pack, shape.model));
    let started = Instant::now();
    while !server.is_loaded_with_dependencies(&model) {
        if let LoadState::Failed(error) = server.load_state(&model) {
            panic!("{error}");
        }
        assert!(started.elapsed() < Duration::from_secs(20), "never loaded");
        app.update();
    }
    app.update();
    (app, model)
}

fn read(app: &App, model: &Handle<Gltf>) -> Clips {
    let world = app.world();
    let bones = load_player_characters(&default_content_dir())
        .unwrap()
        .first
        .def
        .bones;
    Clips::read(
        world.resource::<Assets<Gltf>>().get(model).unwrap(),
        world.resource::<Assets<GltfNode>>(),
        world.resource::<Assets<AnimationClip>>(),
        &bones,
    )
    .unwrap()
}

/// The limbs of the shipped model bend in one piece: each is held by the bone above the joint, the
/// one below and the one between, which stands where the one below does.
#[test]
fn the_shipped_limbs_are_held_by_a_bone_between_their_two() {
    let (app, model) = shipped_model();
    let world = app.world();
    let gltf = world.resource::<Assets<Gltf>>().get(&model).unwrap();
    let nodes = world.resource::<Assets<GltfNode>>();
    let skins = world.resource::<Assets<GltfSkin>>();
    let named = |name: &str| nodes.get(&gltf.named_nodes[name]).unwrap();
    for (above, below, limb) in [
        ("arm_r", "forearm_r", "arm_limb_r"),
        ("arm_l", "forearm_l", "arm_limb_l"),
        ("leg_r", "shin_r", "leg_limb_r"),
        ("leg_l", "shin_l", "leg_limb_l"),
    ] {
        let mid = format!("{below}{MID}");
        assert_eq!(named(&mid).transform, named(below).transform, "{below}");
        let skin = named(limb).skin.as_ref().expect("a limb is held by bones");
        let skin = skins.get(skin).unwrap();
        let held: Vec<_> = skin
            .joints
            .iter()
            .map(|joint| nodes.get(joint).unwrap().name.as_str())
            .collect();
        assert_eq!(held, [above, &mid, below], "{limb}");
    }
}

/// The bone between turns by half of what the one below turns, whatever way that is.
#[test]
fn the_bone_between_turns_by_half() {
    #[derive(Resource)]
    struct Kit(Clips);
    let clips = shipped_clips();
    let mut world = World::new();
    let joints: Vec<_> = clips
        .bones()
        .map(|_| {
            let [bone, mid] = [(); 2].map(|()| world.spawn((Transform::default(), ClipBone)).id());
            Joint {
                bone: Some(bone),
                mid: Some(mid),
            }
        })
        .collect();
    let mut animator = Animator::new(joints.clone());
    animator.build(&clips);
    let turns = [
        Quat::from_rotation_x(1.5),
        Quat::from_rotation_x(-1.5),
        Quat::from_rotation_z(0.7) * Quat::from_rotation_x(1.0),
    ];
    for (held, turn) in animator.pose.0.iter_mut().zip(turns.iter().cycle()) {
        held.rotation = *turn;
    }
    let held = animator.pose.clone();
    world.insert_resource(Kit(clips));
    world.spawn(animator);
    world
        .run_system_cached(
            |kit: Res<'_, Kit>,
             animators: Query<'_, '_, &Animator>,
             mut bones: Query<'_, '_, &mut Transform, BonesOnly>| {
                animators.single().unwrap().write(&kit.0, &mut bones);
            },
        )
        .unwrap();
    for (joint, held) in joints.iter().zip(held.bones()) {
        let [bone, mid] =
            [joint.bone, joint.mid].map(|entity| *world.get::<Transform>(entity.unwrap()).unwrap());
        assert!(apart(bone.rotation, held.rotation) < 0.01);
        assert!(apart(mid.rotation * mid.rotation, bone.rotation) < 0.01);
        assert_eq!(mid.translation, bone.translation);
    }
}

/// The clips of the player the game ships.
pub(in crate::character) fn shipped_clips() -> Clips {
    let (app, model) = shipped_model();
    read(&app, &model)
}

/// Degrees between two rotations.
pub(in crate::character::animation) fn apart(a: Quat, b: Quat) -> f32 {
    a.normalize().angle_between(b.normalize()).to_degrees()
}

/// ADR 0074's condition for posing our own way: every clip, all along, holds each bone as Bevy's
/// own curves do; between two of our samples a sharp key is cut by two degrees at most.
#[test]
fn every_clip_poses_the_bones_as_bevy_does() {
    let (app, model) = shipped_model();
    let clips = read(&app, &model);
    let world = app.world();
    let gltf = world.resource::<Assets<Gltf>>().get(&model).unwrap();
    assert_eq!(clips.bones().count(), 11);
    let swing = &clips.swing.as_ref().unwrap().clip;
    let named = Anim::ALL.map(|anim| (anim.clip(), clips.of(anim)));
    for (name, clip) in named.into_iter().chain([("break", swing)]) {
        let source = world
            .resource::<Assets<AnimationClip>>()
            .get(&gltf.named_animations[name])
            .unwrap();
        let mut keyed = 0;
        for quarter in 0..=(clip.steps as u32 * 4) {
            let time = quarter as f32 / 4.0 / clip.steps * clip.length;
            let mut pose = Pose::default();
            pose.rest(&clips.skeleton);
            pose.lay(clip, time, 1.0);
            for (bone, held) in clips.skeleton.0.iter().zip(pose.bones()) {
                let turn = animated_field!(Transform::rotation);
                let turn = source.sample_clamped(turn, bone.target, time);
                keyed += u32::from(turn.is_some());
                let off = apart(held.rotation, turn.unwrap_or(bone.rest.rotation));
                let most = if quarter % 4 == 0 { 0.1 } else { 2.0 };
                assert!(off < most, "{name} {} at {time}: {off} degrees", bone.name);
                let place = animated_field!(Transform::translation);
                let place = source.sample_clamped(place, bone.target, time);
                let off = held
                    .translation
                    .distance(place.unwrap_or(bone.rest.translation));
                assert!(off < 0.01, "{name} {} at {time}: {off} blocks", bone.name);
            }
        }
        assert!(
            keyed > 0,
            "{name} moves nothing: the check compared nothing"
        );
    }
}

/// Every full-body clip keys every bone, so that none shows through from the clip under it.
#[test]
fn a_swing_keys_the_acting_arm_and_the_trunk_alone() {
    let clips = shipped_clips();
    let keyed = |clip: &Clip| -> Vec<String> {
        let bones = clips.bones().zip(&clip.tracks);
        let mut keyed: Vec<_> = bones
            .filter(|(_, track)| track.rotation.is_some() || track.translation.is_some())
            .map(|(name, _)| name.to_owned())
            .collect();
        keyed.sort();
        keyed
    };
    for anim in Anim::ALL {
        assert_eq!(keyed(clips.of(anim)).len(), 11, "{anim:?}");
    }
    let swing = &clips.swing.as_ref().unwrap().clip;
    assert_eq!(keyed(swing), ["arm_r", "body", "forearm_r", "head"]);
}

/// An action takes the arm over, turns the trunk from where the walk holds it, and leaves the
/// legs and the other arm alone; at no weight it changes nothing.
#[test]
fn an_action_lies_over_the_walk() {
    let clips = shipped_clips();
    let swing = &clips.swing.as_ref().unwrap().clip;
    let walk = clips.of(Anim::Walk);
    let pose = |weight: f32| {
        let mut pose = Pose::default();
        pose.rest(&clips.skeleton);
        pose.lay(walk, 0.1, 1.0);
        pose.act(&clips.skeleton, swing, 0.16, weight);
        pose
    };
    let (walking, none, whole) = (
        {
            let mut pose = Pose::default();
            pose.rest(&clips.skeleton);
            pose.lay(walk, 0.1, 1.0);
            pose
        },
        pose(0.0),
        pose(1.0),
    );
    let mut alone = Pose::default();
    alone.rest(&clips.skeleton);
    alone.lay(swing, 0.16, 1.0);
    for (index, name) in clips.bones().enumerate() {
        let [walking, none, whole, alone] =
            [&walking, &none, &whole, &alone].map(|pose| pose.bones()[index].rotation);
        assert!(apart(walking, none) < 0.1, "{name}");
        match name {
            "arm_r" | "forearm_r" => assert!(apart(whole, alone) < 0.1, "{name}"),
            "body" | "head" => {
                assert!(apart(whole, walking * alone) < 0.1, "{name}");
                assert!(apart(whole, walking) > 3.0, "{name} does not turn");
            }
            _ => assert!(apart(whole, walking) < 0.1, "{name}"),
        }
    }
}
