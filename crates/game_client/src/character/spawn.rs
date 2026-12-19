//! Gives each [`Character`] its model: a child entity spawning the skeleton glb
//! (`WorldAssetRoot`, which also carries the facing rotation), then, when that instance is
//! ready, the assembly the report describes: bones stored by name, animation targets kept on
//! the clip-driven bones only, the skeleton's meshes switched to the shared toon materials
//! (`super::material`), the default parts attached under their bones, the body regions they
//! cover hidden, and the shared animation graph started on idle.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::animation::{AnimatedBy, AnimationTargetId};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;

use super::Humanoid;
use super::animation::{Anim, Animator};
use super::assets::CharacterKit;
use super::material::ToonMaterials;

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
    app.add_systems(Update, spawn_models.run_if(resource_exists::<CharacterKit>));
}

/// Waits for the kit (every glb loaded) so the ready observer finds the part meshes loaded.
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
    humanoid: Res<'_, Humanoid>,
    children: Query<'_, '_, &Children>,
    nodes: Query<'_, '_, (Option<&Name>, Has<AnimationTargetId>, Has<AnimationPlayer>)>,
    meshes: Query<'_, '_, &ChildOf, With<Mesh3d>>,
    imported: Query<'_, '_, &MeshMaterial3d<StandardMaterial>>,
    mut toon: ToonMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    let def = &humanoid.def;
    let is_bone = |name: &str| def.bones.iter().any(|bone| bone == name);
    let is_node = |name: &str| {
        is_bone(name)
            || def.secondary_bones.iter().any(|bone| bone == name)
            || def.attach_points.iter().any(|point| point == name)
    };
    let name_of = |entity| nodes.get(entity).ok().and_then(|(name, ..)| name);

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
        // A body mesh is a child of the node named after its region.
        if let Ok(parent) = meshes.get(entity)
            && name_of(parent.parent()).is_some_and(|region| kit.hidden.contains(region.as_str()))
        {
            commands.entity(entity).insert(Visibility::Hidden);
        }
        // The glTF loader's material becomes its shared toon material (one per source
        // material, so every player's mesh still batches with the others').
        if let Ok(MeshMaterial3d(source)) = imported.get(entity) {
            commands
                .entity(entity)
                .remove::<MeshMaterial3d<StandardMaterial>>()
                .insert(MeshMaterial3d(toon.toon_of(source)));
        }
    }

    let mut attached = 0;
    for piece in &kit.pieces {
        let Some(&bone) = bones.get(&piece.bone) else {
            warn!("Character skeleton has no bone `{}`", piece.bone);
            continue;
        };
        commands.spawn((
            Name::new(piece.region.clone()),
            Mesh3d(piece.mesh.clone()),
            MeshMaterial3d(piece.material.clone()),
            piece.transform,
            ChildOf(bone),
        ));
        attached += 1;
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
    info!(
        "Character model ready: {} skeleton nodes, {attached} part meshes",
        bones.len()
    );
    commands.entity(model).insert(CharacterBones(bones));
}

#[cfg(test)]
mod tests {
    use bevy::asset::uuid::Uuid;
    use bevy::platform::collections::HashSet;
    use game_content::load_character;

    use super::super::animation::AnimNodes;
    use super::super::assets::PartPiece;
    use super::super::material::{CharacterMaterial, CharacterMaterials};
    use super::*;
    use crate::toon::ToonSettings;

    const HUMANOID: &str =
        include_str!("../../../../content/mossholm_survival/characters/humanoid.ron");

    /// A fake skeleton instance shaped like the glTF loader's: named nodes carrying animation
    /// targets, region nodes under their bone holding one mesh child each, the player on
    /// `root`, every mesh with the imported `material`. Returns (model, entity by name).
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
        for region in ["torso", "hips"] {
            let region = node(world, region, body);
            world.spawn((
                Mesh3d::default(),
                MeshMaterial3d(material.clone()),
                ChildOf(region),
            ));
        }
        (model, by_name)
    }

    /// A world ready for `assemble`, with one imported material (returned) for the
    /// skeleton's meshes.
    fn character_world(index: AnimationNodeIndex) -> (World, Handle<StandardMaterial>) {
        let mut world = World::new();
        world.insert_resource(Humanoid {
            pack: game_content::test_support::GAME_PACK_ID.to_owned(),
            def: load_character("humanoid.ron", HUMANOID).unwrap(),
        });
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Assets<CharacterMaterial>>();
        world.init_resource::<CharacterMaterials>();
        world.init_resource::<ToonSettings>();
        let source = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        world.insert_resource(CharacterKit {
            scene: Handle::default(),
            graph: Handle::default(),
            anims: Some(AnimNodes([index; 6])),
            pieces: vec![PartPiece {
                region: "face".into(),
                bone: "head".into(),
                transform: Transform::from_xyz(0.0, 0.1, 0.0),
                mesh: Handle::default(),
                material: Handle::default(),
            }],
            hidden: ["torso".to_owned()].into(),
        });
        (world, source)
    }

    #[test]
    fn ready_skeleton_gets_parts_hides_and_one_animated_player() {
        let index = AnimationNodeIndex::new(1);
        let (mut world, source) = character_world(index);
        let (model, nodes) = skeleton(&mut world, &source);
        world.run_system_cached_with(assemble, model).unwrap();

        // Bones by name, secondary bone and attach point included, regions not.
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
        // The torso mesh is hidden, the hips mesh is not.
        let mesh_of = |region: &str| world.get::<Children>(nodes[region]).unwrap()[0];
        assert_eq!(
            world.get::<Visibility>(mesh_of("torso")),
            Some(&Visibility::Hidden)
        );
        assert_ne!(
            world.get::<Visibility>(mesh_of("hips")),
            Some(&Visibility::Hidden)
        );
        // The face is attached under the head bone, at its node transform.
        let face = world
            .get::<Children>(nodes["head"])
            .unwrap()
            .iter()
            .find(|&child| {
                world
                    .get::<Name>(child)
                    .is_some_and(|n| n.as_str() == "face")
            })
            .unwrap();
        assert!(world.get::<Mesh3d>(face).is_some());
        assert_eq!(world.get::<Transform>(face).unwrap().translation.y, 0.1);
        assert!(world.get::<AnimationTargetId>(face).is_none());
        // The player plays idle through the shared graph, and the model knows it.
        let animator = world.get::<Animator>(model).unwrap();
        assert_eq!(animator.player, nodes["root"]);
        assert_eq!(animator.current, Anim::Idle);
        let player = world.get::<AnimationPlayer>(nodes["root"]).unwrap();
        assert!(player.is_playing_animation(index));
        assert!(world.get::<AnimationGraphHandle>(nodes["root"]).is_some());
    }

    /// Two characters' meshes end up on one shared toon material built from the imported
    /// one: the number of character materials follows the source materials, not the players.
    #[test]
    fn characters_share_the_toon_material_of_their_source() {
        let (mut world, source) = character_world(AnimationNodeIndex::new(1));
        let mut meshes = Vec::new();
        for _ in 0..2 {
            let (model, nodes) = skeleton(&mut world, &source);
            world.run_system_cached_with(assemble, model).unwrap();
            for region in ["torso", "hips"] {
                meshes.push(world.get::<Children>(nodes[region]).unwrap()[0]);
            }
        }
        let toon: Vec<_> = meshes
            .iter()
            .map(|&mesh| {
                assert!(
                    world
                        .get::<MeshMaterial3d<StandardMaterial>>(mesh)
                        .is_none(),
                    "the imported material is replaced"
                );
                world
                    .get::<MeshMaterial3d<CharacterMaterial>>(mesh)
                    .expect("a toon material")
                    .0
                    .clone()
            })
            .collect();
        assert!(toon.iter().all(|handle| *handle == toon[0]), "{toon:?}");
        assert_eq!(world.resource::<Assets<CharacterMaterial>>().len(), 1);
        assert_eq!(
            world.resource::<CharacterMaterials>().materials().count(),
            1
        );
    }
}
