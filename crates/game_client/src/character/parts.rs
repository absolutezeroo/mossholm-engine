//! The parts of a player's look (ADR 0082), and those of the items it wears (ADR 0100): models the packs give, each hung from the bone or attach point
//! its file names, so that it follows every layer of the pose. What a look wears is its [`Worn`], written
//! by `looks`; [`wear_parts`] keeps each character's model in step with it.
//!
//! A part's model is loaded when first worn, once for every wearer, and kept until the packs' files or the
//! world's change ([`Shelf`]). One with clips plays them after its wearer's movements
//! ([`super::animation::PartAnimator`]). One that cannot be loaded is told once, and not drawn. Lit as the character
//! is (`super::material`, `super::light`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::gltf::{Gltf, GltfNode};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use game_content::skins::added_by;

use super::PlayerSkins;
use super::animation::{PartAnimator, PartBone, PartClips};
use super::assets::never_loads;
use super::light::tag_again;
use super::material::{LitMaterials, Spawned};
use super::spawn::{CharacterBones, CharacterModel};

/// On a character: what is asked of its model by its look and the items it wears, all known here.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct Worn {
    /// Its body shape, one that can be drawn.
    pub shape: String,
    /// The parts it wears, by id.
    pub parts: BTreeSet<String>,
    /// The overlays of its body they hide.
    pub overlays_hidden: BTreeSet<String>,
}

/// On a character's model: the overlays of its body, by name.
#[derive(Component, Default, Debug)]
pub(super) struct Overlays(pub BTreeMap<String, Entity>);

/// On a character's model: the parts hung from it.
#[derive(Component, Default, Debug)]
pub(super) struct PartsOn {
    drawn: BTreeMap<String, Entity>,
    /// Nothing is left to load of what it wears.
    settled: bool,
}

impl PartsOn {
    /// What each part is spawned under.
    pub fn entities(&self) -> impl Iterator<Item = Entity> {
        self.drawn.values().copied()
    }
}

/// A part's model.
#[derive(Debug)]
enum Kit {
    Loading(Handle<Gltf>),
    /// Its scene, and what it plays, if it moves.
    Ready(Handle<WorldAsset>, Option<Arc<PartClips>>),
    /// Told already.
    Failed,
}

/// The models of the parts worn so far, by the part's id.
#[derive(Resource, Default, Debug)]
struct Shelf {
    kits: HashMap<String, Kit>,
    /// The materials they came with, once spawned.
    imported: HashSet<AssetId<StandardMaterial>>,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Shelf>().add_systems(
        Update,
        (
            forget_parts.run_if(resource_changed::<PlayerSkins>),
            wear_parts,
        )
            .chain()
            .in_set(crate::schedule::ClientSet::Scene)
            .after(super::looks::wear_looks)
            // Both build materials; either could be first.
            .after(super::held::HoldsItems)
            // Through `Commands`, which no test sees: a part never hangs from a bone going away.
            .after(super::spawn::drop_models)
            .after(super::spawn::spawn_models)
            .before(crate::shading::lighting::sync_materials),
    );
}

/// The parts are of other files: each is loaded again when worn. Those drawn go with their models
/// (`spawn::drop_models`).
fn forget_parts(mut shelf: ResMut<'_, Shelf>, mut materials: LitMaterials<'_>) {
    shelf.kits.clear();
    for source in shelf.imported.drain() {
        materials.forget(source);
    }
}

/// Where the parts' models come from.
#[derive(bevy::ecs::system::SystemParam)]
struct Workshop<'w> {
    skins: Res<'w, PlayerSkins>,
    server: Option<Res<'w, AssetServer>>,
    gltfs: Option<Res<'w, Assets<Gltf>>>,
    nodes: Option<Res<'w, Assets<GltfNode>>>,
    animations: Option<Res<'w, Assets<AnimationClip>>>,
}

impl Workshop<'_> {
    /// Starts loading the part `id`.
    fn load(&self, id: &str) -> Kit {
        let skins = &self.skins.0;
        let (Some(part), Some(server)) = (skins.def.parts.get(id), &self.server) else {
            return Kit::Failed;
        };
        let pack = added_by(id).unwrap_or(&skins.pack);
        Kit::Loading(server.load(format!("{pack}/{}", part.model)))
    }

    /// What became of the part `id`, of which `gltf` is loading; `None` while it is.
    fn loaded(&self, id: &str, gltf: &Handle<Gltf>) -> Option<Kit> {
        let server = self.server.as_ref()?;
        if let Some(problem) = never_loads(server, gltf) {
            error!("the part `{id}` is not drawn: {problem}");
            return Some(Kit::Failed);
        }
        if !server.is_loaded_with_dependencies(gltf) {
            return None;
        }
        let model = self.gltfs.as_ref()?.get(gltf)?;
        let scene = (model.default_scene.clone()).or_else(|| model.scenes.first().cloned());
        let Some(scene) = scene else {
            error!("the part `{id}` is not drawn: its model has no scene");
            return Some(Kit::Failed);
        };
        Some(Kit::Ready(scene, self.clips(id, model)))
    }

    /// What the part `id` plays, of its own `model`.
    fn clips(&self, id: &str, model: &Gltf) -> Option<Arc<PartClips>> {
        let part = self.skins.0.def.parts.get(id)?;
        if part.plays.is_empty() {
            return None;
        }
        let (nodes, animations) = (self.nodes.as_ref()?, self.animations.as_ref()?);
        let (clips, problems) = PartClips::read(model, nodes, animations, &part.plays);
        for problem in problems {
            warn!("the part `{id}`: {problem}");
        }
        clips.map(Arc::new)
    }
}

/// Hangs from each character's model the parts its look wears, when that changed or while one of them is
/// loading, takes off the others, and hides what they hide of the body.
fn wear_parts(
    mut commands: Commands<'_, '_>,
    mut models: Query<
        '_,
        '_,
        (Entity, &ChildOf, &CharacterBones, &Overlays, &mut PartsOn),
        With<CharacterModel>,
    >,
    characters: Query<'_, '_, Ref<'_, Worn>>,
    mut shelf: ResMut<'_, Shelf>,
    workshop: Workshop<'_>,
) {
    for (model, parent, bones, overlays, mut on) in &mut models {
        let character = parent.parent();
        let Ok(worn) = characters.get(character) else {
            continue;
        };
        if on.settled && !worn.is_changed() {
            continue;
        }
        on.drawn.retain(|id, part| {
            let kept = worn.parts.contains(id);
            if !kept {
                commands.entity(*part).try_despawn();
            }
            kept
        });
        for (name, overlay) in &overlays.0 {
            let shown = if worn.overlays_hidden.contains(name) {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
            commands.entity(*overlay).try_insert(shown);
        }
        on.settled = true;
        for id in &worn.parts {
            if on.drawn.contains_key(id) {
                continue;
            }
            let kit = (shelf.kits)
                .entry(id.clone())
                .or_insert_with(|| workshop.load(id));
            if let Kit::Loading(gltf) = kit
                && let Some(loaded) = workshop.loaded(id, gltf)
            {
                *kit = loaded;
            }
            match kit {
                Kit::Loading(_) => on.settled = false,
                Kit::Failed => {}
                Kit::Ready(scene, clips) => {
                    let part = workshop.skins.0.def.parts.get(id);
                    // A bone its body's model lacks was told when that was loaded.
                    if let Some(bone) = part.and_then(|part| bones.0.get(&part.attach)) {
                        let wearer = Wearer {
                            character,
                            model,
                            bone: *bone,
                        };
                        let part = hang(&mut commands, wearer, scene.clone(), clips.clone());
                        on.drawn.insert(id.clone(), part);
                    }
                }
            }
        }
    }
}

/// Who a part hangs from.
#[derive(Clone, Copy)]
struct Wearer {
    character: Entity,
    model: Entity,
    bone: Entity,
}

fn hang(
    commands: &mut Commands<'_, '_>,
    wearer: Wearer,
    scene: Handle<WorldAsset>,
    clips: Option<Arc<PartClips>>,
) -> Entity {
    commands
        .spawn((
            Transform::default(),
            Visibility::default(),
            WorldAssetRoot(scene),
            ChildOf(wearer.bone),
        ))
        .observe(
            move |ready: On<'_, '_, WorldInstanceReady>, mut commands: Commands<'_, '_>| {
                let part = ready.entity;
                commands.run_system_cached_with(light_part, (part, wearer.character));
                if let Some(clips) = clips.clone() {
                    commands.run_system_cached_with(move_part, (part, wearer.model, clips));
                }
            },
        )
        .id()
}

/// The model of a part just spawned under `part` is lit as `character` is.
fn light_part(
    In((part, character)): In<(Entity, Entity)>,
    spawned: Spawned<'_, '_>,
    mut shelf: ResMut<'_, Shelf>,
    mut materials: LitMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    let sources = materials.light_model(&mut commands, &spawned, part);
    shelf.imported.extend(sources);
    tag_again(&mut commands, character);
}

/// The model of a part just spawned under `part` plays `clips` as the character's `model` moves.
fn move_part(
    In((part, model, clips)): In<(Entity, Entity, Arc<PartClips>)>,
    children: Query<'_, '_, &Children>,
    names: Query<'_, '_, &Name>,
    mut commands: Commands<'_, '_>,
) {
    let bones = bones_under(part, clips.bones(), (&children, &names), &mut commands);
    let animator = PartAnimator::new(model, clips, bones);
    commands.entity(part).try_insert(animator);
}

/// The nodes of the model spawned under `model` that `clips` move, in their order, marked as moved by them.
pub(super) fn bones_under<'a>(
    model: Entity,
    moved: impl Iterator<Item = &'a str>,
    (children, names): (&Query<'_, '_, &Children>, &Query<'_, '_, &Name>),
    commands: &mut Commands<'_, '_>,
) -> Vec<Option<Entity>> {
    let mut nodes = HashMap::new();
    for node in children.iter_descendants(model) {
        if let Ok(name) = names.get(node) {
            // A mesh is a child of its node, and may have its name: the node comes first.
            nodes.entry(name.as_str()).or_insert(node);
        }
    }
    let bones: Vec<_> = moved.map(|bone| nodes.get(bone).copied()).collect();
    for bone in bones.iter().flatten() {
        commands.entity(*bone).try_insert(PartBone);
    }
    bones
}

#[cfg(test)]
mod tests;
