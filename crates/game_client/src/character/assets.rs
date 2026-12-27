//! Loads the player's body model through the asset server (its root is the content dir, see
//! `main.rs`), then, once it is loaded, builds what each spawn reuses: the body scene, the
//! tables of its clips, and the one material every player is drawn with
//! (`super::skin_material`: the glTF's `StandardMaterial` extended with the skin layers, the
//! ramps and the looks buffer, ADR 0043).
//!
//! The other body shapes are loaded with it (ADR 0082), each with its scene, its material and the same
//! clips moved to its bones ([`BodyKit`]). One that cannot be drawn is told once, and its wearers have the
//! default shape.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::asset::{LoadState, RecursiveDependencyLoadState};
use bevy::gltf::{Gltf, GltfMaterial, GltfNode};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_content::skins::added_by;

use super::PlayerSkins;
use super::animation::{Clips, Models};
use super::looks::{LookTable, buffer_bytes};
use super::skin::SkinData;
use super::skin_material::{
    SkinExtension, SkinInfo, SkinLooks, SkinMaterial, layers_image, ramps_image,
};
use crate::shading::frame_light::{FrameLightBuffer, frame_light_buffer};
use crate::shading::{ShadingLook, ShadingSettings};

/// The models being loaded.
#[derive(Resource)]
struct Loading {
    body: Handle<Gltf>,
    /// Those that only give clips, by path.
    others: HashMap<String, Handle<Gltf>>,
    /// The body shapes but the default one.
    shapes: BTreeMap<String, Handle<Gltf>>,
}

impl Loading {
    /// Whether every other model is loaded, or never will be.
    fn others_done(&self, server: &AssetServer) -> bool {
        let mut models = self.others.values().chain(self.shapes.values());
        models.all(|model| {
            server.is_loaded_with_dependencies(model) || never_loads(server, model).is_some()
        })
    }
}

/// Why `model` will never be there with all it names (an image of its own file or of another); `None`
/// while it may. A picture by itself is asked the same way.
pub(super) fn never_loads<A: Asset>(server: &AssetServer, model: &Handle<A>) -> Option<String> {
    if let LoadState::Failed(problem) = server.load_state(model) {
        return Some(problem.to_string());
    }
    match server.recursive_dependency_load_state(model) {
        RecursiveDependencyLoadState::Failed(problem) => Some(problem.to_string()),
        _ => None,
    }
}

/// Everything a character spawn needs, ready once the body model is loaded.
#[derive(Resource)]
pub(crate) struct CharacterKit {
    pub scene: Handle<WorldAsset>,
    /// `None` when nothing gives a clip to stand in: characters then keep their rest pose.
    pub clips: Option<Clips>,
    /// The material of the meshes of every player of the default body shape.
    pub material: Handle<SkinMaterial>,
    /// The other body shapes, by name.
    pub others: BTreeMap<String, BodyKit>,
}

/// What a spawn needs of a body shape that is not the default one.
pub(crate) struct BodyKit {
    pub scene: Handle<WorldAsset>,
    /// [`CharacterKit::clips`] on its own bones.
    pub clips: Option<Arc<Clips>>,
    pub material: Handle<SkinMaterial>,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            (super::spawn::drop_models, start_loading)
                .chain()
                .run_if(resource_changed::<PlayerSkins>),
            finish_loading.run_if(resource_exists::<Loading>),
        )
            .chain()
            // Through `Commands`: a look is never given a row of a table going away.
            .before(super::looks::wear_looks)
            .in_set(crate::schedule::ClientSet::Scene),
    );
}

/// A pack-relative model path (validated by `game_content`) as an asset path.
fn asset_path(pack: &str, model: &str) -> String {
    format!("{pack}/{model}")
}

/// At the start, and again when the world entered is of another game: what was built from the
/// character before is dropped, and players wait for the new one.
pub(super) fn start_loading(
    mut commands: Commands<'_, '_>,
    server: Res<'_, AssetServer>,
    skins: Res<'_, PlayerSkins>,
) {
    commands.remove_resource::<CharacterKit>();
    commands.remove_resource::<SkinLooks>();
    commands.remove_resource::<Loading>();
    let def = &skins.0.def;
    let Some(shape) = def.shapes.get(&def.defaults.shape) else {
        error!("the default body shape `{}` is unknown", def.defaults.shape);
        return;
    };
    commands.insert_resource(Loading {
        body: server.load(asset_path(&skins.0.pack, &shape.model)),
        others: (skins.0.animations.models().into_keys())
            .map(|model| (model.to_owned(), server.load(model.to_owned())))
            .collect(),
        shapes: (def
            .shapes
            .iter()
            .filter(|(id, _)| **id != def.defaults.shape))
        .map(|(id, shape)| {
            let pack = added_by(id).unwrap_or(&skins.0.pack);
            (id.clone(), server.load(asset_path(pack, &shape.model)))
        })
        .collect(),
    });
}

#[expect(clippy::too_many_arguments, reason = "a one-shot start-up system")]
fn finish_loading(
    mut commands: Commands<'_, '_>,
    server: Res<'_, AssetServer>,
    loading: Res<'_, Loading>,
    skins: Res<'_, PlayerSkins>,
    gltfs: Res<'_, Assets<Gltf>>,
    sources: Res<'_, Assets<StandardMaterial>>,
    (nodes, animations): (Res<'_, Assets<GltfNode>>, Res<'_, Assets<AnimationClip>>),
    mut gpu: SkinAssets<'_>,
) {
    if let Some(problem) = never_loads(&server, &loading.body) {
        error!("Character model failed to load, players stay invisible: {problem}");
        commands.remove_resource::<Loading>();
        return;
    }
    if !server.is_loaded_with_dependencies(&loading.body) || !loading.others_done(&server) {
        return;
    }
    commands.remove_resource::<Loading>();
    let def = &skins.0.def;
    let shape = &def.defaults.shape;
    let Some(body) = gltfs.get(&loading.body) else {
        return;
    };
    let Some(scene) = scene_of(body) else {
        error!("body shape `{shape}`: no scene, players stay invisible");
        return;
    };

    let others = loading
        .others
        .iter()
        .filter_map(|(path, model)| Some((path.clone(), gltfs.get(model)?)))
        .collect();
    let models = Models {
        body,
        others: &others,
        nodes: &nodes,
        animations: &animations,
    };
    let (clips, problems) = Clips::read(models, def, &skins.0.animations);
    for problem in problems {
        error!("animations: {problem}");
    }
    if clips.is_none() {
        error!("body shape `{shape}`: nothing to play standing, characters are not animated");
    }
    info!("Character body `{shape}` loaded");
    warn_missing(shape, body, def.bones.iter().chain(&def.attach_points));

    let data = match SkinData::build(def, shape, &skins.0.images) {
        Ok(data) => data,
        Err(error) => {
            error!("body shape `{shape}`: {error}, players stay invisible");
            return;
        }
    };
    let row = match data.look_row(def, &def.drawn(&def.defaults)) {
        Ok(row) => row,
        Err(error) => {
            error!("the default look: {error}, players stay invisible");
            return;
        }
    };
    let table = LookTable::new(row);
    let buffer = gpu
        .buffers
        .add(ShaderBuffer::from(buffer_bytes(table.rows())));
    let ramps = gpu.images.add(ramps_image(&data));
    let base = |model: &Gltf| {
        (model.materials.first())
            .map(|material| standard_material(&server, Some(material)))
            .and_then(|handle| sources.get(&handle).cloned())
            .unwrap_or_default()
    };
    let material = gpu.material(base(body), &data, &ramps, &buffer);
    let mut materials = vec![material.clone()];
    let mut bodies = BTreeMap::from([(shape.clone(), data)]);
    let mut kits = BTreeMap::new();
    for (id, model) in &loading.shapes {
        let there = match never_loads(&server, model) {
            Some(problem) => Err(problem),
            None => (gltfs.get(model)).ok_or_else(|| "its model is not loaded".to_owned()),
        };
        let made = there.and_then(|model| {
            let data = SkinData::build(def, id, &skins.0.images);
            let data = data.map_err(|error| error.to_string())?;
            let (scene, clips) = body_of(model, clips.as_ref(), &nodes)?;
            Ok((model, data, scene, clips))
        });
        let (model, data, scene, clips) = match made {
            Ok(made) => made,
            Err(problem) => {
                error!("body shape `{id}`: {problem}, its players have the shape `{shape}`");
                continue;
            }
        };
        warn_missing(id, model, def.attach_points.iter());
        let material = gpu.material(base(model), &data, &ramps, &buffer);
        materials.push(material.clone());
        bodies.insert(id.clone(), data);
        let kit = BodyKit {
            scene,
            clips,
            material,
        };
        kits.insert(id.clone(), kit);
    }
    commands.insert_resource(SkinLooks {
        materials,
        buffer,
        bodies,
        table,
    });
    commands.insert_resource(CharacterKit {
        scene,
        clips,
        material,
        others: kits,
    });
}

/// What `model`, a body shape that is not the default one, spawns, and `clips` on its own bones.
fn body_of(
    model: &Gltf,
    clips: Option<&Clips>,
    nodes: &Assets<GltfNode>,
) -> Result<(Handle<WorldAsset>, Option<Arc<Clips>>), String> {
    let scene = scene_of(model).ok_or("its model has no scene")?;
    let Some(clips) = clips else {
        return Ok((scene, None));
    };
    let skeleton = clips.skeleton.of_body(model, nodes)?;
    Ok((scene, Some(Arc::new(clips.on(skeleton)))))
}

fn scene_of(model: &Gltf) -> Option<Handle<WorldAsset>> {
    (model.default_scene.clone()).or_else(|| model.scenes.first().cloned())
}

fn warn_missing<'a>(shape: &str, model: &Gltf, nodes: impl Iterator<Item = &'a String>) {
    for node in nodes.filter(|node| !model.named_nodes.contains_key(node.as_str())) {
        warn!("body shape `{shape}`: its model has no `{node}`, nothing moves nor hangs from it");
    }
}

/// Creates the skin materials and their GPU data.
#[derive(bevy::ecs::system::SystemParam)]
struct SkinAssets<'w> {
    images: ResMut<'w, Assets<Image>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    materials: ResMut<'w, Assets<SkinMaterial>>,
    settings: Res<'w, ShadingSettings>,
    frame_light: Option<Res<'w, FrameLightBuffer>>,
}

impl SkinAssets<'_> {
    /// The material of the players of one body shape over `base` (the glTF material), whose looks are in
    /// `looks` and colours in `ramps`, as every shape's.
    fn material(
        &mut self,
        base: StandardMaterial,
        data: &SkinData,
        ramps: &Handle<Image>,
        looks: &Handle<ShaderBuffer>,
    ) -> Handle<SkinMaterial> {
        info!(
            "Character skin: {} layers, {} ramps",
            data.layer_ids.len(),
            data.ramps.len()
        );
        self.materials.add(SkinMaterial {
            base,
            extension: SkinExtension {
                shading: ShadingLook::new(&self.settings),
                frame_light: frame_light_buffer(self.frame_light.as_deref()),
                layers: self.images.add(layers_image(data)),
                ramps: ramps.clone(),
                looks: looks.clone(),
                info: SkinInfo {
                    layout_size: UVec2::new(u32::from(data.layout.0), u32::from(data.layout.1)),
                    channels: data.channels,
                    fixed_base: data.fixed_base,
                },
            },
        })
    }
}

/// The `StandardMaterial` the glTF loader derives from a glTF material: the labelled asset
/// `<material label>/std` (bevy_pbr 0.20 `GltfExtensionHandlerPbr`). Already loaded with the
/// glb, so `load` only returns its handle.
fn standard_material(
    server: &AssetServer,
    material: Option<&Handle<GltfMaterial>>,
) -> Handle<StandardMaterial> {
    let path = material.and_then(Handle::path).and_then(|path| {
        let label = format!("{}/std", path.label()?);
        Some(path.clone().with_label(label))
    });
    path.map(|path| server.load(path)).unwrap_or_default()
}
