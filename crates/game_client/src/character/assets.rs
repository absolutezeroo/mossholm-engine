//! Loads the character models through the asset server (its root is the content dir, see
//! `main.rs`), then, once every glb is loaded, builds what each spawn reuses: the skeleton
//! scene, the shared animation graph and the meshes of the default look, each with the
//! shared toon material of its glTF material (`super::material`).

use std::collections::BTreeSet;

use bevy::asset::LoadState;
use bevy::ecs::system::SystemParam;
use bevy::gltf::{Gltf, GltfMaterial, GltfMesh, GltfNode};
use bevy::prelude::*;

use super::Humanoid;
use super::animation::{Anim, AnimNodes};
use super::material::{CharacterMaterial, ToonMaterials};

/// The glbs being loaded.
#[derive(Resource)]
struct Loading {
    skeleton: Handle<Gltf>,
    parts: Vec<Handle<Gltf>>,
}

/// Everything a character spawn needs, ready once all its glbs are loaded.
#[derive(Resource)]
pub(super) struct CharacterKit {
    pub scene: Handle<WorldAsset>,
    pub graph: Handle<AnimationGraph>,
    /// `None` when a clip is missing from the skeleton: characters then keep their rest pose.
    pub anims: Option<AnimNodes>,
    /// Meshes of the default look, each going under a bone.
    pub pieces: Vec<PartPiece>,
    /// Body regions the default look hides.
    pub hidden: BTreeSet<String>,
}

/// One primitive of a part: a rigid child of `bone`.
pub(super) struct PartPiece {
    pub region: String,
    pub bone: String,
    /// The region node's transform, relative to its bone (same hierarchy as the skeleton).
    pub transform: Transform,
    pub mesh: Handle<Mesh>,
    /// The toon material of the primitive's glTF material, shared by every character.
    pub material: Handle<CharacterMaterial>,
}

#[derive(SystemParam)]
struct GltfAssets<'w> {
    gltfs: Res<'w, Assets<Gltf>>,
    nodes: Res<'w, Assets<GltfNode>>,
    meshes: Res<'w, Assets<GltfMesh>>,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Startup, start_loading)
        .add_systems(Update, finish_loading.run_if(resource_exists::<Loading>));
}

/// A pack-relative model path (validated by `game_content`) as an asset path.
fn asset_path(pack: &str, model: &str) -> String {
    format!("{pack}/{model}")
}

fn start_loading(
    mut commands: Commands<'_, '_>,
    server: Res<'_, AssetServer>,
    humanoid: Res<'_, Humanoid>,
) {
    let (pack, def) = (&humanoid.pack, &humanoid.def);
    commands.insert_resource(Loading {
        skeleton: server.load(asset_path(pack, &def.skeleton)),
        parts: def
            .default_parts()
            .map(|part| server.load(asset_path(pack, &part.model)))
            .collect(),
    });
}

fn finish_loading(
    mut commands: Commands<'_, '_>,
    server: Res<'_, AssetServer>,
    loading: Res<'_, Loading>,
    humanoid: Res<'_, Humanoid>,
    assets: GltfAssets<'_>,
    mut graphs: ResMut<'_, Assets<AnimationGraph>>,
    mut toon: ToonMaterials<'_>,
) {
    let handles = || std::iter::once(&loading.skeleton).chain(&loading.parts);
    for handle in handles() {
        if let LoadState::Failed(err) = server.load_state(handle) {
            error!("Character model failed to load, players stay invisible: {err}");
            commands.remove_resource::<Loading>();
            return;
        }
    }
    if !handles().all(|handle| server.is_loaded_with_dependencies(handle)) {
        return;
    }
    commands.remove_resource::<Loading>();
    let def = &humanoid.def;
    let Some(skeleton) = assets.gltfs.get(&loading.skeleton) else {
        return;
    };
    let Some(scene) = (skeleton.default_scene.clone()).or_else(|| skeleton.scenes.first().cloned())
    else {
        error!("{}: no scene, players stay invisible", def.skeleton);
        return;
    };

    let mut clips: Vec<_> = skeleton.named_animations.keys().collect();
    clips.sort();
    info!(
        "Character skeleton {} loaded, clips {clips:?}",
        def.skeleton
    );
    let mut graph = AnimationGraph::new();
    let nodes = Anim::ALL.map(|anim| {
        let clip = skeleton.named_animations.get(anim.clip())?;
        Some(graph.add_clip(clip.clone(), 1.0, graph.root))
    });
    let anims = match nodes {
        [Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)] => {
            Some(AnimNodes([a, b, c, d, e, f]))
        }
        _ => {
            let missing: Vec<_> = Anim::ALL
                .iter()
                .zip(nodes)
                .filter(|(_, node)| node.is_none())
                .map(|(anim, _)| anim.clip())
                .collect();
            error!(
                "{}: missing clips {missing:?}, characters are not animated",
                def.skeleton
            );
            None
        }
    };

    let mut pieces = Vec::new();
    for (part, handle) in def.default_parts().zip(&loading.parts) {
        let Some(gltf) = assets.gltfs.get(handle) else {
            continue;
        };
        for node in gltf.nodes.iter().filter_map(|node| assets.nodes.get(node)) {
            let Some(mesh) = node.mesh.as_ref().and_then(|mesh| assets.meshes.get(mesh)) else {
                continue;
            };
            let Some(bone) = def.regions.get(&node.name) else {
                warn!(
                    "{}: mesh node `{}` is not a region, skipped",
                    part.model, node.name
                );
                continue;
            };
            for primitive in &mesh.primitives {
                let source = standard_material(&server, primitive.material.as_ref());
                pieces.push(PartPiece {
                    region: node.name.clone(),
                    bone: bone.clone(),
                    transform: node.transform,
                    mesh: primitive.mesh.clone(),
                    material: toon.toon_of(&source),
                });
            }
        }
    }
    let hidden: BTreeSet<String> = def
        .hidden_regions(def.default_parts())
        .into_iter()
        .map(str::to_owned)
        .collect();
    info!(
        "Character parts loaded: {} meshes, hidden body regions {hidden:?}",
        pieces.len()
    );
    commands.insert_resource(CharacterKit {
        scene,
        graph: graphs.add(graph),
        anims,
        pieces,
        hidden,
    });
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
