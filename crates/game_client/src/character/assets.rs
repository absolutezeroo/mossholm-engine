//! Loads the player's body model through the asset server (its root is the content dir, see
//! `main.rs`), then, once it is loaded, builds what each spawn reuses: the body scene, the
//! tables of its clips, and the one material every player is drawn with
//! (`super::skin_material`: the glTF's `StandardMaterial` extended with the skin layers, the
//! ramps and the looks buffer, ADR 0043).

use bevy::asset::LoadState;
use bevy::gltf::{Gltf, GltfMaterial, GltfNode};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::PlayerSkins;
use super::animation::{Clips, Models};
use super::looks::{LookTable, buffer_bytes};
use super::skin::SkinData;
use super::skin_material::{
    SkinExtension, SkinInfo, SkinLooks, SkinMaterial, layers_image, ramps_image,
};
use crate::shading::held_light::{HeldLightBuffer, held_light_buffer};
use crate::shading::{ShadingLook, ShadingSettings};

/// The models being loaded.
#[derive(Resource)]
struct Loading {
    body: Handle<Gltf>,
    /// Those that only give clips, by path.
    others: HashMap<String, Handle<Gltf>>,
}

impl Loading {
    /// Whether every other model is loaded, or never will be.
    fn others_done(&self, server: &AssetServer) -> bool {
        self.others.values().all(|model| {
            server.is_loaded_with_dependencies(model)
                || matches!(server.load_state(model), LoadState::Failed(_))
        })
    }
}

/// Everything a character spawn needs, ready once the body model is loaded.
#[derive(Resource)]
pub(crate) struct CharacterKit {
    pub scene: Handle<WorldAsset>,
    /// `None` when nothing gives a clip to stand in: characters then keep their rest pose.
    pub clips: Option<Clips>,
    /// The material of every player's meshes.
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
    mut gpu: SkinAssets<'_, '_>,
) {
    if let LoadState::Failed(err) = server.load_state(&loading.body) {
        error!("Character model failed to load, players stay invisible: {err}");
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
    let Some(scene) = (body.default_scene.clone()).or_else(|| body.scenes.first().cloned()) else {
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
    let (clips, problems) = Clips::read(models, &def.bones, &skins.0.animations);
    for problem in problems {
        error!("animations: {problem}");
    }
    if clips.is_none() {
        error!("body shape `{shape}`: nothing to play standing, characters are not animated");
    }
    info!("Character body `{shape}` loaded");
    let nodes = (def.bones.iter()).chain(&def.attach_points);
    for node in nodes.filter(|node| !body.named_nodes.contains_key(node.as_str())) {
        warn!("body shape `{shape}`: its model has no `{node}`, nothing moves nor hangs from it");
    }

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
    let base = body
        .materials
        .first()
        .map(|material| standard_material(&server, Some(material)))
        .and_then(|handle| sources.get(&handle).cloned())
        .unwrap_or_default();
    let material = gpu.material(base, data, row);
    commands.insert_resource(CharacterKit {
        scene,
        clips,
        material,
    });
}

/// Creates the skin material and its GPU data.
#[derive(bevy::ecs::system::SystemParam)]
struct SkinAssets<'w, 's> {
    commands: Commands<'w, 's>,
    images: ResMut<'w, Assets<Image>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    materials: ResMut<'w, Assets<SkinMaterial>>,
    settings: Res<'w, ShadingSettings>,
    held_light: Option<Res<'w, HeldLightBuffer>>,
}

impl SkinAssets<'_, '_> {
    /// The players' material over `base` (the glTF material), `default` the looks' row 0.
    fn material(
        &mut self,
        base: StandardMaterial,
        data: SkinData,
        default: super::skin::LookRow,
    ) -> Handle<SkinMaterial> {
        let table = LookTable::new(default);
        let buffer = self
            .buffers
            .add(ShaderBuffer::from(buffer_bytes(table.rows())));
        let data = &data;
        let material = self.materials.add(SkinMaterial {
            base,
            extension: SkinExtension {
                shading: ShadingLook::new(&self.settings),
                held_light: held_light_buffer(self.held_light.as_deref()),
                layers: self.images.add(layers_image(data)),
                ramps: self.images.add(ramps_image(data)),
                looks: buffer.clone(),
                info: SkinInfo {
                    layout_size: UVec2::new(u32::from(data.layout.0), u32::from(data.layout.1)),
                    channels: data.channels,
                    fixed_base: data.fixed_base,
                },
            },
        });
        info!(
            "Character skin: {} layers, {} ramps",
            data.layer_ids.len(),
            data.ramps.len()
        );
        self.commands.insert_resource(SkinLooks {
            material: material.clone(),
            buffer,
            data: data.clone(),
            table,
        });
        material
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
