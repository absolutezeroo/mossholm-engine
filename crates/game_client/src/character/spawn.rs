//! Gives each [`Character`] its model: a child entity spawning the skeleton glb
//! (`WorldAssetRoot`, which also carries the facing rotation), then, when that instance is
//! ready, the assembly: bones stored by name, animation targets kept on the clip-driven bones
//! only, the body's meshes switched to the one skin material every player shares
//! (`super::skin_material`, ADR 0043: a look is data behind the `MeshTag`, never a material or
//! a mesh), and the shared animation graph started on idle.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::animation::{AnimatedBy, AnimationTargetId};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;

use super::PlayerSkins;
use super::animation::{Anim, Animator};
use super::assets::CharacterKit;
use super::skin_material::SkinMaterial;

/// An entity drawn as a character; its `Transform` is at the feet. Inserted by
/// `net::players` on every replicated player.
#[derive(Component, Default)]
pub struct Character;

/// The character already has its model child.
#[derive(Component)]
struct HasModel;

/// The child of a [`Character`] holding the skeleton instance, turned to face the movement.
#[derive(Component)]
pub struct CharacterModel;

/// The skeleton's nodes (bones, secondary bones, attach points) by name, on the
/// [`CharacterModel`]: where parts, springs and held items attach.
#[derive(Component, Debug)]
pub struct CharacterBones(
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the hair spring and held items, next steps"
        )
    )]
    pub BTreeMap<String, Entity>,
);

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        spawn_models
            .run_if(resource_exists::<CharacterKit>)
            .in_set(crate::schedule::ClientSet::Scene),
    );
}

/// Waits for the kit (the body glb loaded and the skin material built).
fn spawn_models(
    mut commands: Commands<'_, '_>,
    kit: Res<'_, CharacterKit>,
    characters: Query<'_, '_, Entity, (With<Character>, Without<HasModel>)>,
) {
    for character in &characters {
        commands.entity(character).insert(HasModel);
        commands
            .spawn((
                CharacterModel,
                WorldAssetRoot(kit.scene.clone()),
                ChildOf(character),
            ))
            .observe(
                |ready: On<'_, '_, WorldInstanceReady>, mut commands: Commands<'_, '_>| {
                    commands.run_system_cached_with(assemble, ready.entity);
                },
            );
    }
}

/// Assembles the character whose skeleton instance just spawned under `model`.
fn assemble(
    In(model): In<Entity>,
    kit: Res<'_, CharacterKit>,
    skins: Res<'_, PlayerSkins>,
    children: Query<'_, '_, &Children>,
    nodes: Query<'_, '_, (Option<&Name>, Has<AnimationTargetId>, Has<AnimationPlayer>)>,
    imported: Query<'_, '_, (), With<MeshMaterial3d<StandardMaterial>>>,
    mut commands: Commands<'_, '_>,
) {
    let def = &skins.0.def;
    let is_bone = |name: &str| def.bones.iter().any(|bone| bone == name);
    let is_node = |name: &str| {
        is_bone(name)
            || def.secondary_bones.iter().any(|bone| bone == name)
            || def.attach_points.iter().any(|point| point == name)
    };

    let mut bones = BTreeMap::new();
    let mut player = None;
    for entity in children.iter_descendants(model) {
        let Ok((name, animated, has_player)) = nodes.get(entity) else {
            continue;
        };
        if has_player {
            player = Some(entity);
        }
        if let Some(name) = name.map(Name::as_str) {
            if is_node(name) {
                bones.entry(name.to_owned()).or_insert(entity);
            }
            // The loader targets every node under the animation root; only the bones are
            // keyed by clips, and `animate_targets` costs per target.
            if animated && !is_bone(name) {
                commands
                    .entity(entity)
                    .remove::<(AnimationTargetId, AnimatedBy)>();
            }
        }
        // The glTF loader's material becomes the skin material every player shares, so every
        // player's mesh batches with the others'.
        if imported.contains(entity) {
            commands
                .entity(entity)
                .remove::<MeshMaterial3d<StandardMaterial>>()
                .insert(MeshMaterial3d::<SkinMaterial>(kit.material.clone()));
        }
    }

    match (player, kit.anims) {
        (Some(entity), Some(anims)) => {
            // Replaces the loader's empty player, already started on idle.
            let mut animation_player = AnimationPlayer::default();
            let mut transitions = AnimationTransitions::new();
            transitions
                .play(&mut animation_player, anims.get(Anim::Idle), Duration::ZERO)
                .repeat();
            commands.entity(entity).insert((
                animation_player,
                transitions,
                AnimationGraphHandle(kit.graph.clone()),
            ));
            commands.entity(model).insert(Animator {
                player: entity,
                current: Anim::Idle,
            });
        }
        (None, _) => warn!("Character skeleton has no animation player"),
        (Some(_), None) => {}
    }
    debug!("Character model ready: {} skeleton nodes", bones.len());
    commands.entity(model).insert(CharacterBones(bones));
}

#[cfg(test)]
mod tests {
    use bevy::asset::uuid::Uuid;
    use bevy::platform::collections::HashSet;

    use super::super::animation::AnimNodes;
    use super::*;
    use crate::content::{default_content_dir, load_player_characters};

    /// A fake body instance shaped like the glTF loader's: named nodes carrying animation
    /// targets, box meshes under their bones, the player on `root`, every mesh with the
    /// imported `material`. Returns (model, entity by name).
    fn skeleton(
        world: &mut World,
        material: &Handle<StandardMaterial>,
    ) -> (Entity, BTreeMap<&'static str, Entity>) {
        let model = world.spawn(CharacterModel).id();
        let mut by_name = BTreeMap::new();
        let mut node = |world: &mut World, name: &'static str, parent: Entity| {
            let id = world
                .spawn((
                    Name::new(name),
                    AnimationTargetId(Uuid::from_u128(by_name.len() as u128)),
                    AnimatedBy(model),
                    ChildOf(parent),
                ))
                .id();
            by_name.insert(name, id);
            id
        };
        let scene = world.spawn(ChildOf(model)).id();
        let root = node(world, "root", scene);
        world.entity_mut(root).insert(AnimationPlayer::default());
        let body = node(world, "body", root);
        let head = node(world, "head", body);
        node(world, "hair_tail", head);
        node(world, "head_slot", head);
        for (name, bone) in [("torso", body), ("face", head)] {
            let mesh = node(world, name, bone);
            world
                .entity_mut(mesh)
                .insert((Mesh3d::default(), MeshMaterial3d(material.clone())));
        }
        (model, by_name)
    }

    /// A world ready for `assemble`, with one imported material (returned) for the body's
    /// meshes and the skin material the kit gives them.
    fn character_world(index: AnimationNodeIndex) -> (World, Handle<StandardMaterial>) {
        let mut world = World::new();
        world.insert_resource(PlayerSkins(
            load_player_characters(&default_content_dir())
                .unwrap()
                .first,
        ));
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Assets<SkinMaterial>>();
        let source = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        world.insert_resource(CharacterKit {
            scene: Handle::default(),
            graph: Handle::default(),
            anims: Some(AnimNodes([index; 8])),
            material: Handle::default(),
        });
        (world, source)
    }

    #[test]
    fn a_ready_body_gets_its_bones_and_one_animated_player() {
        let index = AnimationNodeIndex::new(1);
        let (mut world, source) = character_world(index);
        let (model, nodes) = skeleton(&mut world, &source);
        world.run_system_cached_with(assemble, model).unwrap();

        // Bones by name, secondary bone and attach point included, boxes not.
        let bones = &world.get::<CharacterBones>(model).unwrap().0;
        let names: HashSet<_> = bones.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            ["root", "body", "head", "hair_tail", "head_slot"].into()
        );
        // Animation targets left on the clip-driven bones only.
        for (name, entity) in &nodes {
            let animated = world.get::<AnimationTargetId>(*entity).is_some();
            let bone = ["root", "body", "head"].contains(name);
            assert_eq!(animated, bone, "{name}");
            assert_eq!(world.get::<AnimatedBy>(*entity).is_some(), bone, "{name}");
        }
        // The player plays idle through the shared graph, and the model knows it.
        let animator = world.get::<Animator>(model).unwrap();
        assert_eq!(animator.player, nodes["root"]);
        assert_eq!(animator.current, Anim::Idle);
        let player = world.get::<AnimationPlayer>(nodes["root"]).unwrap();
        assert!(player.is_playing_animation(index));
        assert!(world.get::<AnimationGraphHandle>(nodes["root"]).is_some());
    }

    /// Every player's meshes end up on the one skin material: the number of materials does not
    /// follow the players, and the imported material is gone.
    #[test]
    fn every_player_shares_the_skin_material() {
        let (mut world, source) = character_world(AnimationNodeIndex::new(1));
        let mut meshes = Vec::new();
        for _ in 0..3 {
            let (model, nodes) = skeleton(&mut world, &source);
            world.run_system_cached_with(assemble, model).unwrap();
            meshes.extend([nodes["torso"], nodes["face"]]);
        }
        let kit = world.resource::<CharacterKit>().material.clone();
        for mesh in meshes {
            assert!(
                world
                    .get::<MeshMaterial3d<StandardMaterial>>(mesh)
                    .is_none()
            );
            assert_eq!(
                world.get::<MeshMaterial3d<SkinMaterial>>(mesh).unwrap().0,
                kit
            );
        }
    }
}
