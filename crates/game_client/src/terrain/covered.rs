//! What hides behind the land is not drawn: the graphics card skips every mesh whose box is
//! wholly behind what is nearer, so a hill saves the valley after it. Nothing of the picture
//! changes ([`VideoSettings::skip_covered`] turns it off).
//!
//! Bevy 0.20.1 has all of it (`OcclusionCulling`, two-phase occlusion culling), but only for a
//! camera with a depth prepass, which would send the whole land through the card twice; and the
//! land costs its vertices (`DESIGN.md`, "What a vertex hands on"). So the opaque pass itself is
//! cut in two, and no mesh is drawn twice. In a frame, for each view:
//!
//! 1. Bevy tests every mesh against the depth the *last* frame ended with, from where the camera
//!    was then, and [`draw_seen_before`] draws those that pass (`early`);
//! 2. Bevy makes a pyramid of that new depth, each level the farthest of four texels of the one
//!    before, and tests the meshes left out against it, from where the camera is now (`late`);
//! 3. its own opaque pass draws those that pass now, then the sky.
//!
//! So a mesh that comes out from behind a hill is drawn the very frame it does: the last frame
//! only decides in which half a mesh is drawn.
//!
//! What Bevy draws in a pass is a table of draws the card writes itself. It writes it for the
//! early meshes, for the late ones, then for all of them, whatever the pass. Its opaque pass needs
//! the second and what is blended the third: [`list_the_late`] and [`list_them_all`] have them
//! written again around that pass, five times a frame in all. That is little only with a job per table,
//! not one per blended mesh: `blended_jobs` sees to it.
//!
//! [`DepthPrepass`] is what those systems of Bevy look for on a view, not the prepass itself: the
//! render world alone gets it ([`mark_views`]), once everything that would make a prepass for it
//! has run, and Bevy's extraction takes it off again at the next frame.
//!
//! **A mesh must stay in its box** ([`Aabb`]): one its shader draws outside it goes missing behind
//! a hill that hides the box alone. The chunks' boxes hold what moves in them
//! (`moving::quads`). What is drawn somewhere else altogether has `NoFrustumCulling`, and is given
//! a box as large as the world ([`bound_the_unbounded`]): with none Bevy takes an infinite one,
//! and the numbers of its corners mean nothing.

use bevy::camera::MainPassResolutionOverride;
use bevy::camera::Viewport;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoFrustumCulling, VisibilitySystems};
use bevy::core_pipeline::core_3d::{
    AlphaMask3d, Opaque3d, main_opaque_pass_3d, main_transparent_pass_3d,
};
use bevy::core_pipeline::mip_generation::experimental::depth::early_downsample_depth;
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::math::Vec3A;
use bevy::pbr::{
    BuildIndirectParametersBindGroups, PreprocessPipelines, ShadowView,
    early_prepass_build_indirect_parameters, late_prepass_build_indirect_parameters,
    main_build_indirect_parameters,
};
use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::{
    BuildIndirectParametersMetadata, IndirectParametersBuffers,
};
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::occlusion_culling::OcclusionCulling;
use bevy::render::render_phase::ViewBinnedRenderPhases;
use bevy::render::render_resource::{PipelineCache, RenderPassDescriptor, StoreOp, TextureUsages};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::{ExtractedView, NoIndirectDrawing, ViewDepthStencilTexture, ViewTarget};
use bevy::render::{Render, RenderApp, RenderSystems};

use super::culling::GpuCulling;
use crate::video_options::VideoSettings;

/// Half the side of the box of what is drawn anywhere, in blocks: past the world's edges
/// (ADR 0005) from any place in it, and far from the largest number a card counts to.
const EVERYWHERE: f32 = 1_000_000.0;

/// The box of what is drawn anywhere: nothing hides it.
pub(crate) fn everywhere() -> Aabb {
    Aabb {
        center: Vec3A::ZERO,
        half_extents: Vec3A::splat(EVERYWHERE),
    }
}

/// Windowed app only, after `culling::plugin`: needs the render sub-app.
pub fn plugin(app: &mut App) {
    app.init_resource::<VideoSettings>()
        .init_resource::<GpuCulling>()
        .add_systems(
            Update,
            follow_setting.in_set(crate::schedule::ClientSet::Scene),
        )
        .add_systems(
            PostUpdate,
            bound_the_unbounded.before(VisibilitySystems::CalculateBounds),
        );
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .add_systems(Render, mark_views.in_set(RenderSystems::PrepareBindGroups))
        .add_systems(
            Core3d,
            (
                draw_seen_before
                    .after(early_prepass_build_indirect_parameters)
                    .before(early_downsample_depth),
                list_the_late
                    .after(main_build_indirect_parameters)
                    .before(main_opaque_pass_3d),
                list_them_all
                    .after(main_opaque_pass_3d)
                    .before(main_transparent_pass_3d)
                    .in_set(Core3dSystems::MainPass),
            ),
        );
}

/// Every frame, so that a camera spawned later has it too, and once the card is known to cull;
/// writes only a difference. The depth pyramid is made by reading the camera's depth, which the
/// card allows only if asked when the texture is made.
fn follow_setting(
    mut commands: Commands<'_, '_>,
    settings: Res<'_, VideoSettings>,
    culling: Res<'_, GpuCulling>,
    mut cameras: Query<'_, '_, (Entity, &mut Camera3d, Has<OcclusionCulling>)>,
) {
    let wanted = settings.skip_covered && culling.is_supported();
    for (entity, mut camera, has) in &mut cameras {
        if has == wanted {
            continue;
        }
        let mut usages = TextureUsages::from(camera.depth_texture_usages);
        usages.set(TextureUsages::TEXTURE_BINDING, wanted);
        camera.depth_texture_usages = usages.into();
        if wanted {
            commands.entity(entity).insert(OcclusionCulling);
        } else {
            commands.entity(entity).remove::<OcclusionCulling>();
        }
    }
}

/// What is never culled by its box, because it is not drawn there, gets one that is never hidden.
fn bound_the_unbounded(
    mut commands: Commands<'_, '_>,
    unbounded: Query<'_, '_, Entity, (With<Mesh3d>, With<NoFrustumCulling>, Without<Aabb>)>,
) {
    for entity in &unbounded {
        commands.entity(entity).insert(everywhere());
    }
}

/// A view of the render world whose hidden meshes are skipped.
type Skips = (With<OcclusionCulling>, Without<NoIndirectDrawing>);

/// See the module: the mark Bevy's systems look for. With the bind groups, the last thing made
/// before the passes: what would make a prepass has run.
fn mark_views(
    mut commands: Commands<'_, '_>,
    views: Query<'_, '_, Entity, (With<ExtractedCamera>, Skips)>,
) {
    for view in &views {
        commands.entity(view).insert(DepthPrepass);
    }
}

/// The first half of the opaque pass: what the last frame saw. As Bevy's `main_opaque_pass_3d`
/// (0.20.1) without the sky, which goes over what is left once the second half is drawn. The
/// first to ask for the view's attachments clears them.
fn draw_seen_before(
    world: &World,
    view: ViewQuery<
        '_,
        '_,
        (
            &ExtractedCamera,
            &ExtractedView,
            &ViewTarget,
            &ViewDepthStencilTexture,
            Option<&MainPassResolutionOverride>,
        ),
        Skips,
    >,
    opaque_phases: Res<'_, ViewBinnedRenderPhases<Opaque3d>>,
    cutout_phases: Res<'_, ViewBinnedRenderPhases<AlphaMask3d>>,
    mut ctx: RenderContext<'_, '_>,
) {
    let entity = view.entity();
    let (camera, extracted, target, depth, resolution) = view.into_inner();
    let (Some(opaque), Some(cutout)) = (
        opaque_phases.get(&extracted.retained_view_entity),
        cutout_phases.get(&extracted.retained_view_entity),
    ) else {
        return;
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let color_attachments = [Some(target.get_color_attachment())];
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("opaque_pass_seen_before"),
        color_attachments: &color_attachments,
        depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let span = diagnostics.pass_span(&mut pass, "opaque_pass_seen_before");
    if let Some(viewport) =
        Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution)
    {
        pass.set_camera_viewport(&viewport);
    }
    if !opaque.is_empty()
        && let Err(error) = opaque.render(&mut pass, world, entity)
    {
        error!("the opaque meshes seen before are not drawn: {error:?}");
    }
    if !cutout.is_empty()
        && let Err(error) = cutout.render(&mut pass, world, entity)
    {
        error!("the cut-out meshes seen before are not drawn: {error:?}");
    }
    span.end(&mut pass);
}

/// Bevy's table of draws, of the meshes found visible late alone, for its opaque pass. A function
/// of ours around Bevy's: a schedule that holds a system twice refuses any order that names it.
/// `_skips` leaves out a view without occlusion culling, which has no late mesh and would lose them
/// all.
fn list_the_late(
    _skips: ViewQuery<'_, '_, (), Skips>,
    view: ViewQuery<'_, '_, &ExtractedView>,
    pipelines: Res<'_, PreprocessPipelines>,
    bind_groups: Option<Res<'_, BuildIndirectParametersBindGroups>>,
    cache: Res<'_, PipelineCache>,
    buffers: Option<Res<'_, IndirectParametersBuffers>>,
    metadata: Res<'_, BuildIndirectParametersMetadata>,
    ctx: RenderContext<'_, '_>,
) {
    late_prepass_build_indirect_parameters(
        view,
        pipelines,
        bind_groups,
        cache,
        buffers,
        metadata,
        ctx,
    );
}

/// The same table, of every visible mesh again, for what is blended. As `list_the_late`; the
/// filter is Bevy's.
fn list_them_all(
    _skips: ViewQuery<'_, '_, (), Skips>,
    view: ViewQuery<'_, '_, &ExtractedView, Without<ShadowView>>,
    pipelines: Res<'_, PreprocessPipelines>,
    bind_groups: Option<Res<'_, BuildIndirectParametersBindGroups>>,
    cache: Res<'_, PipelineCache>,
    buffers: Option<Res<'_, IndirectParametersBuffers>>,
    metadata: Res<'_, BuildIndirectParametersMetadata>,
    ctx: RenderContext<'_, '_>,
) {
    main_build_indirect_parameters(view, pipelines, bind_groups, cache, buffers, metadata, ctx);
}

#[cfg(test)]
mod gpu_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn app(card_culls: bool) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        plugin(&mut app);
        app.world()
            .resource::<GpuCulling>()
            .record(Some(card_culls));
        let camera = app.world_mut().spawn(Camera3d::default()).id();
        (app, camera)
    }

    /// Whether hidden meshes are skipped for the camera, and whether its depth can be read.
    fn state(app: &App, camera: Entity) -> (bool, bool) {
        let camera = app.world().entity(camera);
        let usages = camera.get::<Camera3d>().unwrap().depth_texture_usages;
        let usages = TextureUsages::from(usages);
        assert!(usages.contains(TextureUsages::RENDER_ATTACHMENT));
        (
            camera.contains::<OcclusionCulling>(),
            usages.contains(TextureUsages::TEXTURE_BINDING),
        )
    }

    /// The two go together: a camera with one alone draws nothing, or fails.
    #[test]
    fn the_setting_is_followed_in_the_running_game() {
        let (mut app, camera) = app(true);
        app.update();
        assert_eq!(state(&app, camera), (true, true));
        app.world_mut().resource_mut::<VideoSettings>().skip_covered = false;
        app.update();
        assert_eq!(state(&app, camera), (false, false));
        app.world_mut().resource_mut::<VideoSettings>().skip_covered = true;
        app.update();
        assert_eq!(state(&app, camera), (true, true));
    }

    #[test]
    fn a_card_that_does_not_cull_skips_nothing() {
        let (mut app, camera) = app(false);
        app.update();
        assert_eq!(state(&app, camera), (false, false));
    }

    /// Clouds, rain, particles: drawn elsewhere than their box, so never hidden by it. What has
    /// one of its own keeps it.
    #[test]
    fn what_has_no_place_has_a_box_as_large_as_the_world() {
        let (mut app, _) = app(true);
        let world = app.world_mut();
        let anywhere = world.spawn((Mesh3d::default(), NoFrustumCulling)).id();
        let somewhere = world.spawn(Mesh3d::default()).id();
        app.update();
        let bounds = app.world().get::<Aabb>(anywhere).unwrap();
        assert!(bounds.half_extents.min_element() >= EVERYWHERE);
        assert!(bounds.half_extents.is_finite());
        assert!(app.world().get::<Aabb>(somewhere).is_none());
    }
}
