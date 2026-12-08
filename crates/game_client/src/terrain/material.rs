//! The terrain material: Bevy's `StandardMaterial` (lighting, shadows, fog) extended with the
//! block texture array (ADR 0022). One instance shared by every chunk, so draws batch.
//! Windowed app only: a headless app meshes chunks without drawing them.

use bevy::{
    asset::embedded_asset,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::{render_resource::AsBindGroup, renderer::RenderDevice},
    shader::ShaderRef,
};

use super::chunks::ChunkMaterial;
use super::textures::BlockTextures;

/// `terrain.wesl`, embedded in the binary: shaders are engine code, not pack content (the
/// asset server's default source is the content folder).
const SHADER: &str = "embedded://game_client/terrain/terrain.wesl";

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// The extension's bindings start at 100, after `StandardMaterial`'s (Bevy example).
/// Not `#[bindless]`: the one shared instance batches anyway, and a bindless array texture
/// would need the bindless indexing path in the shader.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TerrainExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
}

impl MaterialExtension for TerrainExtension {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "terrain.wesl");
    app.add_plugins(MaterialPlugin::<TerrainMaterial>::default())
        .add_systems(Startup, create_material);
}

/// Uploads the texture array and creates the shared material. The CPU copy of the textures
/// is dropped once uploaded (`RenderAssetUsages::RENDER_WORLD`).
fn create_material(
    mut commands: Commands<'_, '_>,
    textures: Res<'_, BlockTextures>,
    device: Option<Res<'_, RenderDevice>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut materials: ResMut<'_, Assets<TerrainMaterial>>,
) {
    let layers = textures.layer_count();
    match device.map(|device| device.limits().max_texture_array_layers) {
        // Packs are capped at 256 layers (game_content::MAX_TEXTURE_LAYERS), which every wgpu
        // backend supports: this only fires on a device below the WebGPU minimum.
        Some(max) if layers > max => {
            error!("{layers} block texture layers exceed this GPU's limit of {max}");
        }
        Some(max) => info!("block textures: {layers} array layers (GPU limit {max})"),
        None => info!("block textures: {layers} array layers"),
    }
    let array = images.add(textures.to_image());
    commands.insert_resource(ChunkMaterial(materials.add(TerrainMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            reflectance: 0.1,
            ..default()
        },
        extension: TerrainExtension { textures: array },
    })));
    commands.remove_resource::<BlockTextures>();
}
