//! Render-world side of the toon outlines: one full-screen pass per camera carrying an
//! [`OutlineUniform`], in `Core3d`'s post-process set before tonemapping. It reads the main
//! colour (`ViewTarget::post_process_write`), the prepass depth and normals, and the uniform.
//! Patterned on Bevy 0.20.1's `bevy_post_process::motion_blur` (prepass textures,
//! multisampled or not) and the `custom_post_processing` example: the prepass textures have
//! the camera's MSAA sample count, so the pipeline is specialized on it (`MULTISAMPLED`, sample
//! 0 is read) and on the target format.

use bevy::{
    core_pipeline::{
        Core3d, Core3dSystems, FullscreenShader, prepass::ViewPrepassTextures,
        tonemapping::tonemapping,
    },
    prelude::*,
    render::{
        GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems,
        diagnostic::RecordDiagnostics,
        extract_component::{ComponentUniforms, DynamicUniformIndex},
        render_resource::{
            BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
            CachedRenderPipelineId, ColorTargetState, ColorWrites, FragmentState, Operations,
            PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
            RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
            SpecializedRenderPipeline, SpecializedRenderPipelines, TextureFormat,
            TextureSampleType,
            binding_types::{sampler, texture_2d, texture_2d_multisampled, uniform_buffer},
        },
        renderer::{RenderContext, RenderDevice, ViewQuery},
        view::{ExtractedView, Msaa, ViewTarget},
    },
    shader::Shader,
};

use super::{OutlineUniform, SHADER};

pub fn plugin(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_gpu_resource::<SpecializedRenderPipelines<OutlinePipeline>>()
        .add_systems(RenderStartup, init_pipeline)
        .add_systems(Render, prepare_pipelines.in_set(RenderSystems::Prepare))
        .add_systems(
            Core3d,
            draw_outlines
                .in_set(Core3dSystems::PostProcess)
                .before(tonemapping),
        );
}

/// The bind group layouts (single-sampled and multisampled prepass textures), the screen
/// sampler and the shaders. Bindings, in `outline.wesl`'s order: 0 screen, 1 sampler, 2
/// [`OutlineUniform`] (dynamic offset), 3 depth, 4 normals.
#[derive(Resource)]
pub struct OutlinePipeline {
    layout: BindGroupLayoutDescriptor,
    layout_msaa: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    shader: Handle<Shader>,
}

fn layout(label: &'static str, multisampled: bool) -> BindGroupLayoutDescriptor {
    // Depth32Float binds as an unfilterable float texture (WebGPU), as motion blur does.
    let prepass = TextureSampleType::Float { filterable: false };
    let entries = if multisampled {
        BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<OutlineUniform>(true),
                texture_2d_multisampled(prepass),
                texture_2d_multisampled(prepass),
            ),
        )
    } else {
        BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<OutlineUniform>(true),
                texture_2d(prepass),
                texture_2d(prepass),
            ),
        )
    };
    BindGroupLayoutDescriptor::new(label, &entries)
}

fn init_pipeline(
    mut commands: Commands<'_, '_>,
    render_device: Res<'_, RenderDevice>,
    fullscreen: Res<'_, FullscreenShader>,
    asset_server: Res<'_, AssetServer>,
) {
    commands.insert_resource(OutlinePipeline {
        layout: layout("toon_outline_layout", false),
        layout_msaa: layout("toon_outline_layout_msaa", true),
        sampler: render_device.create_sampler(&SamplerDescriptor::default()),
        fullscreen: fullscreen.clone(),
        shader: asset_server.load(SHADER),
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutlinePipelineKey {
    target_format: TextureFormat,
    samples: u32,
}

impl SpecializedRenderPipeline for OutlinePipeline {
    type Key = OutlinePipelineKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let multisampled = key.samples > 1;
        let (layout, shader_defs) = if multisampled {
            (self.layout_msaa.clone(), vec!["MULTISAMPLED".into()])
        } else {
            (self.layout.clone(), Vec::new())
        };
        RenderPipelineDescriptor {
            label: Some("toon_outline_pipeline".into()),
            layout: vec![layout],
            vertex: self.fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                shader_defs,
                targets: vec![Some(ColorTargetState {
                    format: key.target_format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

/// The specialized pipeline of a view with outlines.
#[derive(Component)]
pub struct OutlinePipelineId(CachedRenderPipelineId);

fn prepare_pipelines(
    mut commands: Commands<'_, '_>,
    pipeline_cache: Res<'_, PipelineCache>,
    mut pipelines: ResMut<'_, SpecializedRenderPipelines<OutlinePipeline>>,
    pipeline: Option<Res<'_, OutlinePipeline>>,
    views: Query<'_, '_, (Entity, &ExtractedView, &Msaa), With<OutlineUniform>>,
    stale: Query<'_, '_, Entity, (With<OutlinePipelineId>, Without<OutlineUniform>)>,
) {
    for entity in &stale {
        commands.entity(entity).remove::<OutlinePipelineId>();
    }
    let Some(pipeline) = pipeline else {
        return;
    };
    for (entity, view, msaa) in &views {
        let id = pipelines.specialize(
            &pipeline_cache,
            &pipeline,
            OutlinePipelineKey {
                target_format: view.target_format,
                samples: msaa.samples(),
            },
        );
        commands.entity(entity).insert(OutlinePipelineId(id));
    }
}

/// Draws the lines of the current view, if it has outlines and its prepass textures (the
/// first frame after outlines turn on may have neither: nothing is drawn then).
fn draw_outlines(
    view: ViewQuery<
        '_,
        '_,
        (
            &ViewTarget,
            &OutlinePipelineId,
            &ViewPrepassTextures,
            &DynamicUniformIndex<OutlineUniform>,
            &Msaa,
        ),
    >,
    outline_pipeline: Option<Res<'_, OutlinePipeline>>,
    pipeline_cache: Res<'_, PipelineCache>,
    uniforms: Res<'_, ComponentUniforms<OutlineUniform>>,
    mut ctx: RenderContext<'_, '_>,
) {
    let (target, pipeline_id, prepass, uniform_index, msaa) = view.into_inner();
    let Some(outline_pipeline) = outline_pipeline else {
        return;
    };
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipeline_id.0) else {
        return;
    };
    let (Some(depth), Some(normals)) = (prepass.depth_only_view(), prepass.normal_view()) else {
        return;
    };
    let Some(uniform) = uniforms.uniforms().binding() else {
        return;
    };
    let layout = if msaa.samples() > 1 {
        &outline_pipeline.layout_msaa
    } else {
        &outline_pipeline.layout
    };

    // Reads `source`, writes `destination`, which becomes the main texture.
    let post_process = target.post_process_write();
    let bind_group = ctx.render_device().create_bind_group(
        Some("toon_outline_bind_group"),
        &pipeline_cache.get_bind_group_layout(layout),
        &BindGroupEntries::sequential((
            post_process.source,
            &outline_pipeline.sampler,
            uniform,
            depth,
            normals,
        )),
    );

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("toon_outline"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: post_process.destination,
            depth_slice: None,
            resolve_target: None,
            ops: Operations::default(),
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let span = diagnostics.pass_span(&mut pass, "toon_outline");
    pass.set_render_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[uniform_index.index()]);
    pass.draw(0..3, 0..1);
    span.end(&mut pass);
}
