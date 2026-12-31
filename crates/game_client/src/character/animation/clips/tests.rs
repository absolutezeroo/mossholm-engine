//! The tables against Bevy's own reading of the shipped clips, and how poses are laid.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use bevy::gltf::{GltfPlugin, GltfSkin};
use bevy::image::{CompressedImageFormats, ImageLoader, ImagePlugin};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::world_serialization::WorldSerializationPlugin;

use game_content::animations::{BodySlot, CharacterAnimations, Filled, InHand, Poise};
use game_content::skins::Anatomy;

use super::super::{Animator, BonesOnly, ClipBone, Clips, Joint, MID, Models};
use super::*;
use crate::character::assets::never_loads;
use crate::content::{default_content_dir, load_player_characters};

/// An app that has loaded the shipped player's model, and the model.
pub(in crate::character::animation) fn shipped_model() -> (App, Handle<Gltf>) {
    let content = default_content_dir();
    let character = load_player_characters(&content).unwrap().first;
    let shape = &character.def.shapes[&character.def.defaults.shape];
    loaded(&content, format!("{}/{}", character.pack, shape.model))
}

/// An app that has loaded `model` of the folder `content`, and the model.
pub(in crate::character::animation) fn loaded(
    content: &std::path::Path,
    model: String,
) -> (App, Handle<Gltf>) {
    let (mut app, model) = loading(content, model);
    wait_for(&mut app, &model);
    (app, model)
}

/// Goes on until `app` has loaded `model`, with all it needs.
pub(in crate::character::animation) fn wait_for(app: &mut App, model: &Handle<Gltf>) {
    let server = app.world().resource::<AssetServer>().clone();
    let started = Instant::now();
    while !server.is_loaded_with_dependencies(model) {
        if let Some(problem) = never_loads(&server, model) {
            panic!("{problem}");
        }
        assert!(started.elapsed() < Duration::from_secs(20), "never loaded");
        app.update();
    }
    app.update();
}

/// An app that starts loading `model` of the folder `content`, and the model.
fn loading(content: &std::path::Path, model: String) -> (App, Handle<Gltf>) {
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
    .init_asset::<StandardMaterial>()
    // The renderer's to register: until then, an image is waited for, even one that is not there.
    .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE));
    app.finish();
    app.cleanup();
    let model = app.world().resource::<AssetServer>().load(model);
    (app, model)
}

/// The clips `said` names in `model`, for the shipped player with its anatomy as `edit` leaves it.
fn read_as(
    app: &App,
    model: &Handle<Gltf>,
    said: &CharacterAnimations,
    edit: impl FnOnce(&mut Anatomy),
) -> (Option<Clips>, Vec<String>) {
    let world = app.world();
    let shipped = load_player_characters(&default_content_dir()).unwrap();
    let mut def = shipped.first.def;
    edit(&mut def.anatomy);
    let models = Models {
        body: world.resource::<Assets<Gltf>>().get(model).unwrap(),
        others: &default(),
        nodes: world.resource::<Assets<GltfNode>>(),
        animations: world.resource::<Assets<AnimationClip>>(),
    };
    Clips::read(models, &def, said)
}

fn read(
    app: &App,
    model: &Handle<Gltf>,
    said: &CharacterAnimations,
) -> (Option<Clips>, Vec<String>) {
    read_as(app, model, said, |_| {})
}

/// The shipped player's clips, its anatomy as `edit` leaves it.
pub(in crate::character::animation) fn shipped_as(edit: impl FnOnce(&mut Anatomy)) -> Clips {
    let (app, model) = shipped_model();
    let (clips, _) = read_as(&app, &model, &shipped_animations(), edit);
    clips.unwrap()
}

/// What the game ships says its player plays.
pub(in crate::character::animation) fn shipped_animations() -> CharacterAnimations {
    let content = default_content_dir();
    load_player_characters(&content).unwrap().first.animations
}

/// A character whose one pack says `poise`, as in its file: `head_most: 40, lean: 0`.
pub(in crate::character::animation) fn saying(poise: &str) -> CharacterAnimations {
    let said: BTreeMap<Poise, f32> = ron::from_str(&format!("{{ {poise} }}")).unwrap();
    let filled = |value| Filled {
        clip: value,
        file: "player.ron".to_owned(),
        replaced: Vec::new(),
    };
    CharacterAnimations {
        poise: said
            .into_iter()
            .map(|(at, value)| (at, filled(value)))
            .collect(),
        ..CharacterAnimations::default()
    }
}

/// The clips `said` names in the shipped player's model.
pub(in crate::character::animation) fn shipped_with(
    said: &CharacterAnimations,
) -> (Option<Clips>, Vec<String>) {
    let (app, model) = shipped_model();
    read(&app, &model, said)
}

/// What bends in the shipped model is in one piece: held at its ends by a bone each and at every joint
/// by a bone between two, which stands where the one below the joint does.
#[test]
fn the_shipped_limbs_are_held_by_a_bone_at_each_joint() {
    let (app, model) = shipped_model();
    let world = app.world();
    let gltf = world.resource::<Assets<Gltf>>().get(&model).unwrap();
    let nodes = world.resource::<Assets<GltfNode>>();
    let skins = world.resource::<Assets<GltfSkin>>();
    let named = |name: &str| nodes.get(&gltf.named_nodes[name]).unwrap();
    let chains: [(&str, &[&str], &str, &str); 5] = [
        ("chest", &["chest"], "hips", "torso"),
        ("arm_r", &["forearm_r", "hand_r"], "hand_r", "arm_limb_r"),
        ("arm_l", &["forearm_l", "hand_l"], "hand_l", "arm_limb_l"),
        ("leg_r", &["shin_r", "foot_r"], "foot_r", "leg_limb_r"),
        ("leg_l", &["shin_l", "foot_l"], "foot_l", "leg_limb_l"),
    ];
    for (top, joints, bottom, limb) in chains {
        let mids: Vec<_> = joints.iter().map(|joint| format!("{joint}{MID}")).collect();
        for (mid, joint) in mids.iter().zip(joints) {
            assert_eq!(named(mid).transform, named(joint).transform, "{joint}");
        }
        let skin = named(limb).skin.as_ref().expect("a limb is held by bones");
        let skin = skins.get(skin).unwrap();
        let held: Vec<_> = skin
            .joints
            .iter()
            .map(|joint| nodes.get(joint).unwrap().name.as_str())
            .collect();
        let mids = mids.iter().map(String::as_str);
        let expected: Vec<_> = [top].into_iter().chain(mids).chain([bottom]).collect();
        assert_eq!(held, expected, "{limb}");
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
pub(crate) fn shipped_clips() -> Clips {
    shipped_with(&shipped_animations()).0.unwrap()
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
    let said = shipped_animations();
    let clips = read(&app, &model, &said).0.unwrap();
    let world = app.world();
    let gltf = world.resource::<Assets<Gltf>>().get(&model).unwrap();
    assert_eq!(clips.bones().count(), 19);
    let swing = &clips.swing(0).unwrap().clip;
    let swung = said.mine[&InHand::Anything].clip.clip.as_str();
    let named = said
        .body
        .iter()
        .map(|(slot, said)| (said.clip.clip.as_str(), &clips.of(*slot).clip));
    assert_eq!(said.body.len(), 12);
    for (name, clip) in named.chain([(swung, swing)]) {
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
            for (bone, held) in clips.skeleton.bones.iter().zip(pose.bones()) {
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
    for anim in BodySlot::ALL {
        assert_eq!(keyed(&clips.of(anim).clip).len(), 19, "{anim:?}");
    }
    let swing = &clips.swing(0).unwrap().clip;
    let struck = [
        "arm_r",
        "body",
        "chest",
        "forearm_r",
        "hand_r",
        "head",
        "shoulder_r",
    ];
    assert_eq!(keyed(swing), struck);
}

/// An action takes the arm over, turns the trunk from where the walk holds it, and leaves the
/// legs and the other arm alone; at no weight it changes nothing.
#[test]
fn an_action_lies_over_the_walk() {
    let clips = shipped_clips();
    let swing = &clips.swing(0).unwrap().clip;
    let walk = &clips.of(BodySlot::Walk).clip;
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
            "shoulder_r" | "arm_r" | "forearm_r" | "hand_r" => {
                assert!(apart(whole, alone) < 0.1, "{name}");
            }
            "body" | "chest" | "head" => {
                assert!(apart(whole, walking * alone) < 0.1, "{name}");
                assert!(apart(whole, walking) > 3.0, "{name} does not turn");
            }
            _ => assert!(apart(whole, walking) < 0.1, "{name}"),
        }
    }
}

/// The shipped model with every node of its scene under one more, as an editor may export it.
fn wrapped_model() -> Vec<u8> {
    rewritten_model(|json| {
        let (before, rest) = json.split_once(r#""scenes":[{"nodes":["#).unwrap();
        let (roots, rest) = rest.split_once("]}]").unwrap();
        let (nodes, after) = rest.split_once(r#"],"meshes""#).unwrap();
        let count = nodes.matches(r#"{"name":"#).count();
        format!(
            r#"{before}"scenes":[{{"nodes":[{count}]}}]{nodes},{{"name":"editor","children":[{roots}]}}],"meshes"{after}"#
        )
    })
}

/// The shipped model, what describes it as `edit` makes it.
fn rewritten_model(edit: impl FnOnce(&str) -> String) -> Vec<u8> {
    let content = default_content_dir();
    let character = load_player_characters(&content).unwrap().first;
    let shape = &character.def.shapes[&character.def.defaults.shape];
    let bytes = std::fs::read(content.join(&character.pack).join(&shape.model)).unwrap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let (json, binary) = bytes[20..].split_at(word(12));
    let mut json = edit(std::str::from_utf8(json).unwrap().trim_end());
    while !json.len().is_multiple_of(4) {
        json.push(' ');
    }
    let mut wrapped = bytes[..8].to_vec();
    let length = |length: usize| u32::try_from(length).unwrap().to_le_bytes();
    wrapped.extend(length(20 + json.len() + binary.len()));
    wrapped.extend(length(json.len()));
    wrapped.extend(&bytes[16..20]);
    wrapped.extend(json.as_bytes());
    wrapped.extend(binary);
    wrapped
}

/// A clip from a model whose bones are under a node of the editor's moves the same bones alike.
#[test]
fn a_clip_of_another_model_finds_the_bones_by_name() {
    let folder = std::env::temp_dir().join(format!("game_client_clips_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("wrapped.glb"), wrapped_model()).unwrap();
    let (app, model) = loaded(&folder, "wrapped.glb".to_owned());
    let world = app.world();
    let gltf = world.resource::<Assets<Gltf>>().get(&model).unwrap();
    let source = world.resource::<Assets<AnimationClip>>();
    let source = source.get(&gltf.named_animations["walk"]).unwrap();

    let clips = shipped_clips();
    assert!(
        Clip::read(source, &clips.skeleton).is_err(),
        "the paths differ"
    );
    let bones = clips
        .skeleton
        .in_model(gltf, world.resource::<Assets<GltfNode>>());
    let walk = Clip::read(source, &bones).unwrap();
    let pose = |clip: &Clip| {
        let mut pose = Pose::default();
        pose.rest(&clips.skeleton);
        pose.lay(clip, 0.1, 1.0);
        pose
    };
    assert_eq!(
        pose(&walk).bones(),
        pose(&clips.of(BodySlot::Walk).clip).bones()
    );
    std::fs::remove_dir_all(&folder).ok();
}

/// On another body, a bone moves as far from its own place as it does on the character's, and turns the same.
#[test]
fn a_clip_plays_on_a_body_of_other_proportions() {
    let clips = shipped_clips();
    let mut body = clips.skeleton.clone();
    let longer = Vec3::new(0.0, 0.25, 0.0);
    for bone in &mut body.bones {
        bone.rest.translation += longer;
    }
    // As an editor may write them, in any order.
    let mut shuffled = body.clone();
    shuffled.bones.reverse();
    let last = shuffled.bones.len() - 1;
    for bone in &mut shuffled.bones {
        bone.parent = bone.parent.map(|parent| last - parent);
    }
    let skeleton = clips.skeleton.held_as(&shuffled).unwrap();
    assert!(skeleton.names().eq(clips.skeleton.names()));
    let there = clips.on(skeleton);
    for slot in BodySlot::ALL {
        let held = |clips: &Clips| {
            let (mut pose, clip) = (Pose::default(), &clips.of(slot).clip);
            pose.rest(&clips.skeleton);
            pose.lay(clip, clip.length() / 3.0, 1.0);
            pose.bones().to_vec()
        };
        for (own, other) in held(&clips).iter().zip(held(&there)) {
            assert!(own.rotation == other.rotation, "{slot:?}");
            let off = other.translation - own.translation - longer;
            assert!(off.length() < 1e-5, "{slot:?}: {off}");
        }
    }
}

#[test]
fn a_body_with_other_bones_is_refused() {
    let own = shipped_clips().skeleton;
    let place = own.head().unwrap();
    let told = |edit: &dyn Fn(&mut Skeleton)| {
        let mut body = own.clone();
        edit(&mut body);
        own.held_as(&body).unwrap_err()
    };
    let lost = told(&|body| body.bones[place].name = "crest".to_owned());
    assert!(lost.contains("no bone `head`"), "{lost}");
    let moved = told(&|body| body.bones[place].parent = None);
    assert!(moved.contains("`head` hangs from None"), "{moved}");
    let turned = told(&|body| body.bones[place].rest.rotation *= Quat::from_rotation_x(0.5));
    assert!(
        turned.contains("`head` is turned by 29 degrees"),
        "{turned}"
    );
}

/// The bones the engine turns are those the character's file says, whatever they are called; on another
/// body they are the same ones.
#[test]
fn the_character_s_file_says_what_its_bones_are_for() {
    let named = |skeleton: &Skeleton, place: Option<usize>| {
        place.map(|place| skeleton.bones[place].name.clone())
    };
    let clips = shipped_as(|anatomy| {
        *anatomy = Anatomy {
            core: vec!["hips".to_owned()],
            head: Some("chest".to_owned()),
            left_arm: ["leg_l", "shin_l", "foot_l"].map(str::to_owned).into(),
            ..Anatomy::default()
        };
    });
    let own = &clips.skeleton;
    let body = own.held_as(own).unwrap();
    for skeleton in [own, &body] {
        assert_eq!(named(skeleton, skeleton.head()).as_deref(), Some("chest"));
        assert_eq!((skeleton.torso(), skeleton.acting_arm()), (None, None));
        let [None, Some(left)] = skeleton.arms() else {
            panic!("only a left arm is said: {:?}", skeleton.arms());
        };
        let below: Vec<_> = (left.below.iter())
            .filter_map(|&bone| named(skeleton, Some(bone)))
            .collect();
        assert_eq!(named(skeleton, Some(left.upper)).as_deref(), Some("leg_l"));
        assert_eq!(below, ["shin_l", "foot_l"]);
        let core = skeleton.bones.iter().filter(|bone| bone.core);
        assert!(core.map(|bone| &bone.name).eq(["hips"]));
    }
}

/// The model of another body needs no clip: its bones are found all the same.
#[test]
fn a_body_without_clips_has_its_bones() {
    let folder = std::env::temp_dir().join(format!("game_client_body_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let still = rewritten_model(|json| {
        assert_eq!(json.matches(r#""animations":"#).count(), 1);
        json.replace(r#""animations":"#, r#""extras":"#)
    });
    std::fs::write(folder.join("still.glb"), still).unwrap();
    let (app, model) = loaded(&folder, "still.glb".to_owned());
    let world = app.world();
    let gltf = world.resource::<Assets<Gltf>>().get(&model).unwrap();
    assert!(gltf.animations.is_empty());
    let nodes = world.resource::<Assets<GltfNode>>();
    let own = shipped_clips().skeleton;
    let body = own.of_body(gltf, nodes).unwrap();
    assert!(body.names().eq(own.names()));
    assert!(body.rests().eq(own.rests()));
    std::fs::remove_dir_all(&folder).ok();
}

/// A model whose image is not there is itself loaded, and never will be whole: nobody waits for it.
#[test]
fn a_model_that_lacks_an_image_is_given_up() {
    let folder = std::env::temp_dir().join(format!("game_client_image_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let model = r#"{"asset": {"version": "2.0"}, "images": [{"uri": "absent.png"}],
        "textures": [{"source": 0}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}]}"#;
    std::fs::write(folder.join("lacks.gltf"), model).unwrap();
    let (mut app, model) = loading(&folder, "lacks.gltf".to_owned());
    let server = app.world().resource::<AssetServer>().clone();
    let started = Instant::now();
    while never_loads(&server, &model).is_none() {
        assert!(!server.is_loaded_with_dependencies(&model));
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "still waited for"
        );
        app.update();
    }
    std::fs::remove_dir_all(&folder).ok();
}

/// Two bones, `body` and the `neck` on it, each with its rest and where the nodes above it put it.
fn two_bones(body: BonePose, neck: BonePose, from: Affine3A) -> Skeleton {
    let bone = |name: &str, rest, parent, from| Bone {
        name: name.to_owned(),
        target: AnimationTargetId::from_names([&Name::new(name.to_owned())].into_iter()),
        rest,
        core: false,
        parent,
        from,
    };
    Skeleton {
        bones: vec![
            bone("body", body, None, from),
            bone("neck", neck, Some(0), Affine3A::IDENTITY),
        ],
        roles: Roles::default(),
    }
}

fn held(rotation: Quat, translation: Vec3) -> BonePose {
    BonePose {
        rotation,
        translation,
    }
}

/// A clip of one sample at each end, that holds the two bones as `poses` say.
fn holding(poses: [BonePose; 2]) -> Clip {
    let track = |pose: BonePose| Track {
        rotation: Some([pose.rotation; 2].into()),
        translation: Some([pose.translation; 2].into()),
    };
    Clip {
        length: 1.0,
        steps: 1.0,
        tracks: poses.map(track).into(),
    }
}

/// Where each bone of `skeleton` is turned to from its rest, seen from the whole model, and how far it went.
fn seen(skeleton: &Skeleton, clip: &Clip) -> Vec<(Quat, Vec3)> {
    let rests: Vec<BonePose> = skeleton.rests().copied().collect();
    let mut pose = Pose::default();
    pose.rest(skeleton);
    pose.lay(clip, 0.0, 1.0);
    let bones = 0..skeleton.bones.len();
    bones
        .map(|bone| {
            let (is, was) = (
                skeleton.place(pose.bones(), bone),
                skeleton.place(&rests, bone),
            );
            let turned = |place: Affine3A| place.to_scale_rotation_translation().1;
            let went = Vec3::from(is.translation - was.translation);
            (turned(is) * turned(was).inverse(), went)
        })
        .collect()
}

/// A model made in another tool: the same animal, whose bones point another way, under a node that stands it up and has another
/// scale. A clip of it turns and moves the bones by as much, seen from the whole model.
#[test]
fn a_borrowed_clip_moves_the_bones_the_same_way_whatever_their_axes() {
    let here = two_bones(
        held(Quat::IDENTITY, Vec3::Y),
        held(Quat::IDENTITY, Vec3::new(0.0, 0.5, -0.5)),
        Affine3A::IDENTITY,
    );
    // Stood up by the node above them, and half the size: the body rests where the other's does.
    let up = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let node = Affine3A::from_scale_rotation_translation(Vec3::splat(0.5), up, Vec3::ZERO);
    let body = Quat::from_euler(EulerRot::YXZ, 0.7, -0.4, 1.1);
    let neck = Quat::from_euler(EulerRot::YXZ, -1.2, 0.3, 0.2);
    let place = node.inverse().transform_point3(Vec3::Y);
    let under = node * Affine3A::from_rotation_translation(body, place);
    let there = two_bones(
        held(body, place),
        held(
            neck,
            under.inverse().transform_point3(Vec3::new(0.0, 1.5, -0.5)),
        ),
        node,
    );
    let clip = holding([
        held(
            body * Quat::from_euler(EulerRot::YXZ, 0.3, 0.2, -0.1),
            place + Vec3::new(0.1, -0.2, 0.3),
        ),
        held(
            Quat::from_euler(EulerRot::YXZ, 0.5, -0.6, 0.4) * neck,
            there.bones[1].rest.translation,
        ),
    ]);
    let carried = clip.carried(&there, &here).unwrap();
    let (expected, made) = (seen(&there, &clip), seen(&here, &carried));
    for ((turn, way), (made_turn, made_way)) in expected.into_iter().zip(made) {
        assert!(turn.angle_between(Quat::IDENTITY) > 0.2, "it moves");
        let apart = turn.angle_between(made_turn).to_degrees();
        assert!(apart < 0.1, "{apart}");
        assert!(way.distance(made_way) < 1e-3, "{way} and {made_way}");
    }
    // Held at rest there, it is at rest here.
    let still = holding([there.bones[0].rest, there.bones[1].rest]);
    for (turn, way) in seen(&here, &still.carried(&there, &here).unwrap()) {
        assert!(turn.angle_between(Quat::IDENTITY).to_degrees() < 0.1);
        assert!(way.length() < 1e-3);
    }
}

/// A bone that hangs from another there would go another way: the clip is refused if it moves it, and only then.
#[test]
fn a_borrowed_clip_of_bones_that_hang_otherwise_is_refused() {
    let rest = held(Quat::IDENTITY, Vec3::Y);
    let here = two_bones(rest, rest, Affine3A::IDENTITY);
    let mut there = two_bones(rest, rest, Affine3A::IDENTITY);
    there.bones[1].parent = None;
    let mut clip = holding([rest, rest]);
    let error = clip.carried(&there, &here).unwrap_err();
    assert_eq!(
        error,
        "its bone `neck` hangs from None, expected Some(\"body\")"
    );
    clip.tracks[1] = Track::default();
    let carried = clip.carried(&there, &here).unwrap();
    assert!(carried.keys(0) && !carried.keys(1));

    // Nothing comes back from what is flat.
    let flat = Affine3A::from_scale(Vec3::new(1.0, 0.0, 1.0));
    let error = clip
        .carried(&two_bones(rest, rest, flat), &here)
        .unwrap_err();
    assert!(error.contains("no size"), "{error}");
}
