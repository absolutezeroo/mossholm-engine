//! The pass that takes the picture (`pass.wesl`): the view as it is once the world is whole, drawn small
//! before the interface goes over it. It is there each frame and does nothing but on the one a picture is
//! asked for.

use bevy::asset::embedded_asset;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BufferInitDescriptor,
    BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites, FilterMode, FragmentState,
    LoadOp, Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    StoreOp, TextureSampleType,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::ViewTarget;
use bevy::render::{Extract, ExtractSchedule, RenderApp, RenderStartup};
use bevy::ui_render::ui_pass;

use super::{DrawnInto, FORMAT, cut};

/// `pass.wesl`, embedded in the binary like the material shaders.
const SHADER: &str = "embedded://game_client/world_picture/pass.wesl";

/// Adds nothing without a renderer.
pub(super) fn plugin(app: &mut App) {
    if app.get_sub_app(RenderApp).is_none() {
        return;
    }
    embedded_asset!(app, "pass.wesl");
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<DrawnInto>()
        .add_systems(RenderStartup, init_pipeline)
        .add_systems(ExtractSchedule, extract)
        .add_systems(
            Core3d,
            draw.after(Core3dSystems::PostProcess).before(ui_pass),
        );
}

#[derive(Resource)]
struct PicturePipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    id: CachedRenderPipelineId,
}

/// Asked for as the game starts, so that it is ready long before the first picture.
fn init_pipeline(
    mut commands: Commands<'_, '_>,
    assets: Res<'_, AssetServer>,
    device: Res<'_, RenderDevice>,
    cache: Res<'_, PipelineCache>,
    whole_view: Res<'_, FullscreenShader>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "world_picture_bind_group_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<Vec4>(false),
            ),
        ),
    );
    let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("world_picture_pipeline".into()),
        layout: vec![layout.clone()],
        vertex: whole_view.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load(SHADER),
            targets: vec![Some(ColorTargetState {
                format: FORMAT,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("world_picture_sampler"),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(PicturePipeline {
        layout,
        sampler,
        id,
    });
}

/// Written when it changes: twice a picture.
fn extract(asked: Extract<'_, '_, Res<'_, DrawnInto>>, mut drawn: ResMut<'_, DrawnInto>) {
    if asked.0 != drawn.0 {
        drawn.0.clone_from(&asked.0);
    }
}

fn draw(
    view: ViewQuery<'_, '_, &ViewTarget>,
    drawn: Res<'_, DrawnInto>,
    pipeline: Option<Res<'_, PicturePipeline>>,
    images: Res<'_, RenderAssets<GpuImage>>,
    cache: Res<'_, PipelineCache>,
    mut ctx: RenderContext<'_, '_>,
) {
    // What is left empty is known as such once read.
    let (Some(image), Some(pipeline)) = (&drawn.0, pipeline) else {
        return;
    };
    let (Some(image), Some(ready)) = (images.get(image), cache.get_render_pipeline(pipeline.id))
    else {
        return;
    };
    let world = view.into_inner();
    let size = world.main_texture().size();
    let part = cut(Vec2::new(size.width as f32, size.height as f32));
    let device = ctx.render_device();
    let part = device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some("world_picture_part"),
        contents: &part.to_array().map(f32::to_le_bytes).concat(),
        usage: BufferUsages::UNIFORM,
    });
    let group = device.create_bind_group(
        "world_picture_bind_group",
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((
            world.main_texture_view(),
            &pipeline.sampler,
            part.as_entire_binding(),
        )),
    );
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("world_picture"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: &image.texture_view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(default()),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_render_pipeline(ready);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}
