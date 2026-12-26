//! How clouds are drawn ([`CloudMaterial`], ADR 0080): one material for all, whose colours are in the
//! frame's buffers, so it never changes. Where they are is `skies::clouds`' part.

use bevy::asset::embedded_asset;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use super::objects::SkyObjectsBuffer;
use crate::shading::frame_light::FrameLightBuffer;

const SHADER: &str = "embedded://game_client/shading/sky/clouds.wesl";

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct CloudMaterial {
    #[storage(0, read_only)]
    frame_light: Handle<ShaderBuffer>,
    #[storage(1, read_only)]
    objects: Handle<ShaderBuffer>,
}

impl Material for CloudMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn enable_prepass() -> bool {
        false
    }

    /// Clouds cast no shadow: dark patches that move would read as light levels.
    fn enable_shadows() -> bool {
        false
    }

    /// Both sides of each face: an eye inside a cloud sees its walls, one under a sheet sees it.
    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The material of every cloud, made when the app renders.
#[derive(Resource, Clone, Debug)]
pub struct CloudsMaterial(pub Handle<CloudMaterial>);

/// After `triangle::plugin`, which makes the buffers.
pub fn plugin(app: &mut App) {
    embedded_asset!(app, "clouds.wesl");
    app.add_plugins(MaterialPlugin::<CloudMaterial>::default());
    let world = app.world_mut();
    let buffers = (
        world.get_resource::<FrameLightBuffer>().cloned(),
        world.get_resource::<SkyObjectsBuffer>().cloned(),
    );
    let (Some(frame_light), Some(objects)) = buffers else {
        return;
    };
    let material = world
        .resource_mut::<Assets<CloudMaterial>>()
        .add(CloudMaterial {
            frame_light: frame_light.0,
            objects: objects.0,
        });
    app.insert_resource(CloudsMaterial(material));
}
