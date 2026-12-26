//! The parts of a player's look (ADR 0082): models the packs give, each hung from the bone or attach point
//! its file names, so that it follows every layer of the pose. What a look wears is its [`Worn`], written
//! by `looks`; [`wear_parts`] keeps each character's model in step with it.
//!
//! A part's model is loaded when first worn, once for every wearer, and kept until the packs' files or the
//! world's change ([`Shelf`]). One that cannot be loaded is told once, and not drawn. Lit as the character
//! is (`super::material`, `super::light`).

use std::collections::{BTreeMap, BTreeSet};

use bevy::asset::LoadState;
use bevy::gltf::Gltf;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use game_content::skins::added_by;

use super::PlayerSkins;
use super::light::tag_again;
use super::material::{LitMaterials, Spawned};
use super::spawn::{CharacterBones, CharacterModel};

/// On a character: the parts its look wears, by id, all known here.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct Worn {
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

/// A part's model.
#[derive(Debug)]
enum Kit {
    Loading(Handle<Gltf>),
    Ready(Handle<WorldAsset>),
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
        if let LoadState::Failed(problem) = server.load_state(gltf) {
            error!("the part `{id}` is not drawn: {problem}");
            return Some(Kit::Failed);
        }
        if !server.is_loaded_with_dependencies(gltf) {
            return None;
        }
        let model = self.gltfs.as_ref()?.get(gltf)?;
        let scene = (model.default_scene.clone()).or_else(|| model.scenes.first().cloned());
        Some(scene.map_or_else(
            || {
                error!("the part `{id}` is not drawn: its model has no scene");
                Kit::Failed
            },
            Kit::Ready,
        ))
    }
}

/// Hangs from each character's model the parts its look wears, when that changed or while one of them is
/// loading, takes off the others, and hides what they hide of the body.
fn wear_parts(
    mut commands: Commands<'_, '_>,
    mut models: Query<
        '_,
        '_,
        (&ChildOf, &CharacterBones, &Overlays, &mut PartsOn),
        With<CharacterModel>,
    >,
    characters: Query<'_, '_, Ref<'_, Worn>>,
    mut shelf: ResMut<'_, Shelf>,
    workshop: Workshop<'_>,
) {
    for (parent, bones, overlays, mut on) in &mut models {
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
                Kit::Ready(scene) => {
                    let part = workshop.skins.0.def.parts.get(id);
                    // A bone its body's model lacks was told when that was loaded.
                    if let Some(bone) = part.and_then(|part| bones.0.get(&part.attach)) {
                        let part = hang(&mut commands, character, *bone, scene.clone());
                        on.drawn.insert(id.clone(), part);
                    }
                }
            }
        }
    }
}

fn hang(
    commands: &mut Commands<'_, '_>,
    character: Entity,
    bone: Entity,
    scene: Handle<WorldAsset>,
) -> Entity {
    commands
        .spawn((
            Transform::default(),
            Visibility::default(),
            WorldAssetRoot(scene),
            ChildOf(bone),
        ))
        .observe(
            move |ready: On<'_, '_, WorldInstanceReady>, mut commands: Commands<'_, '_>| {
                commands.run_system_cached_with(light_part, (ready.entity, character));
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

#[cfg(test)]
mod tests;
