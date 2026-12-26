//! Gives each [`Character`] its model: a child entity spawning the skeleton glb
//! (`WorldAssetRoot`, which also carries the facing rotation), then, when that instance is
//! ready, the assembly: bones stored by name, what the loader left to play the clips taken off
//! (ours are posed by `super::animation`), the body's meshes switched to the one skin material every player of its shape shares
//! (`super::skin_material`, ADR 0043: a look is data behind the `MeshTag`, never a material or
//! a mesh), and the character stood still.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;

use super::PlayerSkins;
use super::animation::{Animator, ClipBone, Joint, MID, PlaysOn};
use super::assets::CharacterKit;
use super::looks::LookSlot;
use super::material::{LoaderPlayer, NotShapes};
use super::parts::{Overlays, PartsOn, Worn};
use super::skin_material::SkinMaterial;

/// An entity drawn as a character; its `Transform` is at the feet. Inserted by
/// `net::players` on every replicated player.
#[derive(Component, Default)]
pub struct Character;

/// On a character that has its model child, and on that model: its body shape.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub(super) struct OfShape(String);

/// The child of a [`Character`] holding the skeleton instance, turned to face the movement.
#[derive(Component)]
pub struct CharacterModel;

/// The skeleton's nodes (bones, secondary bones, attach points) by name, on the
/// [`CharacterModel`]: where parts, springs and held items attach.
#[derive(Component, Debug)]
pub struct CharacterBones(pub BTreeMap<String, Entity>);

/// Beside [`CharacterBones`], those the character's file gives a use to (`Anatomy`), if its model has
/// them.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct KeyBones {
    pub head: Option<Entity>,
    /// What an item held hangs from.
    pub hand: Option<Entity>,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        spawn_models
            .run_if(resource_exists::<CharacterKit>)
            .after(super::looks::wear_looks)
            .in_set(crate::schedule::ClientSet::Scene),
    );
}

/// What was built from the character before goes, with the look it wore: each player is built
/// again once the new kit is there.
pub(super) fn drop_models(
    mut commands: Commands<'_, '_>,
    characters: Query<
        '_,
        '_,
        Entity,
        (
            With<Character>,
            Or<(With<OfShape>, With<LookSlot>, With<Worn>)>,
        ),
    >,
    models: Query<'_, '_, Entity, With<CharacterModel>>,
) {
    for character in &characters {
        commands
            .entity(character)
            .remove::<(OfShape, LookSlot, Worn)>();
    }
    for model in &models {
        commands.entity(model).despawn();
    }
}

/// Gives each character the model of its look's body shape, in the place of another. Waits for the kit
/// (the bodies loaded and their skin materials built), then for the look.
pub(super) fn spawn_models(
    mut commands: Commands<'_, '_>,
    kit: Res<'_, CharacterKit>,
    characters: Query<
        '_,
        '_,
        (Entity, &Worn, Option<&OfShape>),
        (With<Character>, Or<(Changed<Worn>, Without<OfShape>)>),
    >,
    models: Query<'_, '_, (Entity, &ChildOf), With<CharacterModel>>,
) {
    for (character, worn, had) in &characters {
        let shape = OfShape(worn.shape.clone());
        if had == Some(&shape) {
            continue;
        }
        for (model, parent) in &models {
            if parent.parent() == character {
                commands.entity(model).despawn();
            }
        }
        let scene = (kit.others.get(&shape.0)).map_or(&kit.scene, |body| &body.scene);
        commands.entity(character).insert(shape.clone());
        commands
            .spawn((
                CharacterModel,
                shape,
                WorldAssetRoot(scene.clone()),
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
    names: Query<'_, '_, &Name>,
    imported: Query<'_, '_, (), With<MeshMaterial3d<StandardMaterial>>>,
    shapes: Query<'_, '_, &OfShape>,
    mut commands: Commands<'_, '_>,
) {
    let def = &skins.0.def;
    let body = (shapes.get(model).ok()).and_then(|shape| kit.others.get(&shape.0));
    let material = body.map_or(&kit.material, |body| &body.material);
    let is_node = |name: &str| {
        let mut nodes = def
            .bones
            .iter()
            .chain(&def.secondary_bones)
            .chain(&def.attach_points);
        nodes.any(|node| node == name.strip_suffix(MID).unwrap_or(name))
    };

    let is_overlay = |name: &str| {
        let mut shapes = def.shapes.values();
        shapes.any(|shape| shape.overlays.iter().any(|overlay| overlay == name))
    };

    let mut bones = BTreeMap::new();
    let mut overlays = BTreeMap::new();
    for entity in children.iter_descendants(model) {
        commands
            .entity(entity)
            .remove::<LoaderPlayer>()
            .remove::<NotShapes>();
        if let Ok(name) = names.get(entity) {
            // A mesh is a child of its node, and may have its name: the node comes first.
            if is_node(name.as_str()) {
                bones.entry(name.as_str().to_owned()).or_insert(entity);
            } else if is_overlay(name.as_str()) {
                overlays.entry(name.as_str().to_owned()).or_insert(entity);
            }
        }
        // The glTF loader's material becomes the skin material every player shares, so every
        // player's mesh batches with the others'.
        if imported.contains(entity) {
            commands
                .entity(entity)
                .remove::<MeshMaterial3d<StandardMaterial>>()
                .insert(MeshMaterial3d::<SkinMaterial>(material.clone()));
        }
    }

    if let Some(clips) = &kit.clips {
        let joints = clips.bones().map(|bone| Joint {
            bone: bones.get(bone).copied(),
            mid: bones.get(&format!("{bone}{MID}")).copied(),
        });
        let moved: Vec<_> = joints.collect();
        for bone in moved
            .iter()
            .flat_map(|joint| [joint.bone, joint.mid])
            .flatten()
        {
            commands.entity(bone).insert(ClipBone);
        }
        commands.entity(model).insert(Animator::new(moved));
        if let Some(clips) = body.and_then(|body| body.clips.clone()) {
            commands.entity(model).insert(PlaysOn(clips));
        }
    }
    debug!("Character model ready: {} skeleton nodes", bones.len());
    let named = |name: Option<&String>| bones.get(name?).copied();
    let key = KeyBones {
        head: named(def.anatomy.head.as_ref()),
        hand: named(def.anatomy.hand.as_ref()),
    };
    commands.entity(model).insert((
        key,
        CharacterBones(bones),
        Overlays(overlays),
        PartsOn::default(),
    ));
}

#[cfg(test)]
mod tests {
    use bevy::animation::{AnimatedBy, AnimationTargetId};
    use bevy::asset::uuid::Uuid;
    use bevy::platform::collections::HashSet;
    use game_content::animations::BodySlot;

    use super::super::animation::shipped_clips;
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
    fn character_world() -> (World, Handle<StandardMaterial>) {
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
            clips: Some(shipped_clips()),
            material: Handle::default(),
            others: BTreeMap::new(),
        });
        (world, source)
    }

    #[test]
    fn a_ready_body_gets_its_bones_and_stands_still() {
        let (mut world, source) = character_world();
        let (model, nodes) = skeleton(&mut world, &source);
        world.run_system_cached_with(assemble, model).unwrap();

        let key = world.get::<KeyBones>(model).unwrap();
        assert_eq!((key.head, key.hand), (Some(nodes["head"]), None));
        // Bones by name, secondary bone and attach point included, boxes not.
        let bones = &world.get::<CharacterBones>(model).unwrap().0;
        let names: HashSet<_> = bones.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            ["root", "body", "head", "hair_tail", "head_slot"].into()
        );
        // Nothing left for Bevy to play, and the bones the clips move told apart.
        for (name, entity) in &nodes {
            assert!(world.get::<AnimationTargetId>(*entity).is_none(), "{name}");
            assert!(world.get::<AnimatedBy>(*entity).is_none(), "{name}");
            assert!(world.get::<AnimationPlayer>(*entity).is_none(), "{name}");
            let moved = world.get::<ClipBone>(*entity).is_some();
            assert_eq!(moved, ["root", "body", "head"].contains(name), "{name}");
        }
        assert_eq!(
            world.get::<Animator>(model).unwrap().current(),
            BodySlot::Idle
        );
    }

    /// Every player's meshes end up on the one skin material: the number of materials does not
    /// follow the players, and the imported material is gone.
    #[test]
    fn every_player_shares_the_skin_material() {
        let (mut world, source) = character_world();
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

    /// A character has one model, of its look's body shape: another shape takes its place, another look
    /// of the same shape keeps it. The meshes of each shape have its own material.
    #[test]
    fn a_character_has_the_model_of_its_shape() {
        let (mut world, source) = character_world();
        let material = world
            .resource_mut::<Assets<SkinMaterial>>()
            .reserve_handle();
        let broad = super::super::assets::BodyKit {
            scene: Handle::default(),
            clips: Some(std::sync::Arc::new(shipped_clips())),
            material: material.clone(),
        };
        let mut kit = world.resource_mut::<CharacterKit>();
        kit.others.insert("mod:broad".to_owned(), broad);
        let worn = |shape: &str, parts: &[&str]| Worn {
            shape: shape.to_owned(),
            parts: parts.iter().map(|&part| part.to_owned()).collect(),
            ..Worn::default()
        };
        let character = world.spawn((Character, worn("slim", &[]))).id();
        let spawn = world.register_system(spawn_models);
        let models = |world: &mut World| {
            world.run_system(spawn).unwrap();
            let mut models = world.query_filtered::<(Entity, &OfShape), With<CharacterModel>>();
            let models = models.iter(world);
            models
                .map(|(model, shape)| (model, shape.0.clone()))
                .collect::<Vec<_>>()
        };
        let first = models(&mut world);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].1, "slim");
        world
            .entity_mut(character)
            .insert(worn("slim", &["mod:wings"]));
        assert_eq!(models(&mut world), first);
        world.entity_mut(character).insert(worn("mod:broad", &[]));
        let second = models(&mut world);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].1, "mod:broad");

        let (model, nodes) = skeleton(&mut world, &source);
        world
            .entity_mut(model)
            .insert(OfShape("mod:broad".to_owned()));
        world.run_system_cached_with(assemble, model).unwrap();
        assert!(world.entity(model).contains::<PlaysOn>());
        let torso = world.get::<MeshMaterial3d<SkinMaterial>>(nodes["torso"]);
        assert_eq!(torso.unwrap().0, material);
    }
}
