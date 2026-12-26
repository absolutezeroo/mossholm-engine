//! The sky drawn (ADR 0080): one triangle over the whole view (`triangle.wesl`), behind
//! everything opaque and before what is blended.
//!
//! It takes the place Bevy keeps for its own `Skybox`: in the main opaque pass, after the opaque
//! and the cut-out meshes, Bevy 0.20.1 draws three vertices with the pipeline and the bind group
//! of [`SkyboxPipelineId`] and [`SkyboxBindGroup`] when the view has both (`bevy_core_pipeline`,
//! `main_opaque_pass_3d`). They are public, and Bevy's own systems write them only on a view with
//! a `Skybox`, which asks for a cube map. No camera of ours has one: we write them on the views
//! that have a [`DistanceFog`], the ones that look at the world. No pass is added, and what is
//! covered by the land is never shaded.
//!
//! If that place stops being right (a Bevy version that changes it, a fluid drawn under the sky),
//! the pipeline and the bind group stay as they are and are drawn by a pass of their own, between
//! the opaque and the transparent ones.

use bevy::asset::embedded_asset;
use bevy::core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT;
use bevy::core_pipeline::skybox::{SkyboxBindGroup, SkyboxPipelineId};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    storage_buffer_read_only_sized, texture_2d_array, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, ColorTargetState,
    ColorWrites, CompareFunction, DepthBiasState, DepthStencilState, FragmentState,
    MultisampleState, PipelineCache, RenderPipelineDescriptor, ShaderStages,
    SpecializedRenderPipeline, SpecializedRenderPipelines, StencilState, TextureFormat,
    TextureSampleType, VertexState,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewUniform, ViewUniforms};
use bevy::render::{GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

use super::objects::{self, SkyImages, SkyObjectsBuffer};
use crate::shading::frame_light::FrameLightBuffer;

/// `triangle.wesl`, embedded in the binary like the material shaders.
const SHADER: &str = "embedded://game_client/shading/sky/triangle.wesl";

/// Adds nothing without a renderer. After `frame_light::plugin`, which makes the buffer.
pub fn plugin(app: &mut App) {
    embedded_asset!(app, "triangle.wesl");
    app.add_plugins(objects::plugin);
    let world = app.world();
    let buffer = world.get_resource::<FrameLightBuffer>().cloned();
    let hung = world.get_resource::<SkyObjectsBuffer>().cloned();
    let images = world.get_resource::<SkyImages>().cloned();
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    let (Some(buffer), Some(hung), Some(images)) = (buffer, hung, images) else {
        error!("no frame light buffer: the sky cannot be drawn");
        return;
    };
    // The handles never change: the render world keeps a copy, nothing is extracted.
    render_app
        .insert_resource(buffer)
        .insert_resource(hung)
        .insert_resource(images)
        .init_gpu_resource::<SpecializedRenderPipelines<SkyPipeline>>()
        .add_systems(RenderStartup, init_pipeline)
        .add_systems(
            Render,
            (
                prepare_pipelines.in_set(RenderSystems::Prepare),
                prepare_bind_groups.in_set(RenderSystems::PrepareBindGroups),
            ),
        );
}

/// What every variant of the sky's pipeline shares.
#[derive(Resource)]
struct SkyPipeline {
    layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
}

/// The view's uniform, then the frame light. Both have a dynamic offset: the pass gives two, the
/// second being the one of the uniform Bevy's own shader has there. Ours is always 0. Then what
/// hangs in the sky and its images, which have none.
fn init_pipeline(mut commands: Commands<'_, '_>, assets: Res<'_, AssetServer>) {
    commands.insert_resource(SkyPipeline {
        layout: BindGroupLayoutDescriptor::new(
            "sky_bind_group_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<ViewUniform>(true),
                    storage_buffer_read_only_sized(true, None),
                    storage_buffer_read_only_sized(false, None),
                    texture_2d_array(TextureSampleType::Float { filterable: true }),
                ),
            ),
        ),
        shader: assets.load(SHADER),
    });
}

/// What changes from a view to another: its image, and its samples a pixel (a player's setting).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SkyKey {
    target: TextureFormat,
    samples: u32,
}

impl SpecializedRenderPipeline for SkyPipeline {
    type Key = SkyKey;

    fn specialize(&self, key: SkyKey) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("sky_pipeline".into()),
            layout: vec![self.layout.clone()],
            vertex: VertexState {
                shader: self.shader.clone(),
                ..default()
            },
            // Where nothing is nearer than the farthest depth, 0; it writes none.
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            multisample: MultisampleState {
                count: key.samples,
                ..default()
            },
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState {
                    format: key.target,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

fn prepare_pipelines(
    mut commands: Commands<'_, '_>,
    cache: Res<'_, PipelineCache>,
    mut pipelines: ResMut<'_, SpecializedRenderPipelines<SkyPipeline>>,
    pipeline: Res<'_, SkyPipeline>,
    views: Query<'_, '_, (Entity, &ExtractedView, &Msaa), With<DistanceFog>>,
) {
    for (view, extracted, msaa) in &views {
        let key = SkyKey {
            target: extracted.target_format,
            samples: msaa.samples(),
        };
        let id = pipelines.specialize(&cache, &pipeline, key);
        commands.entity(view).insert(SkyboxPipelineId(id));
    }
}

fn prepare_bind_groups(
    mut commands: Commands<'_, '_>,
    pipeline: Res<'_, SkyPipeline>,
    (frame_light, hung, sky_images): (
        Res<'_, FrameLightBuffer>,
        Res<'_, SkyObjectsBuffer>,
        Res<'_, SkyImages>,
    ),
    buffers: Res<'_, RenderAssets<GpuShaderBuffer>>,
    images: Res<'_, RenderAssets<GpuImage>>,
    view_uniforms: Res<'_, ViewUniforms>,
    device: Res<'_, RenderDevice>,
    cache: Res<'_, PipelineCache>,
    views: Query<'_, '_, Entity, With<DistanceFog>>,
) {
    // None is there on the very first frame: the clear colour shows.
    let (Some(view_uniforms), Some(frame_light), Some(hung), Some(images)) = (
        view_uniforms.uniforms.binding(),
        buffers.get(&frame_light.0),
        buffers.get(&hung.0),
        images.get(&sky_images.0),
    ) else {
        return;
    };
    let group = device.create_bind_group(
        "sky_bind_group",
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((
            view_uniforms,
            frame_light.buffer.as_entire_binding(),
            hung.buffer.as_entire_binding(),
            &images.texture_view,
        )),
    );
    for view in &views {
        commands
            .entity(view)
            .insert(SkyboxBindGroup((group.clone(), 0)));
    }
}
