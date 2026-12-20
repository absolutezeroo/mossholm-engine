//! Toon outlines as a full-screen post-process on the player's camera (skill
//! `toon-rendering`: vertex extrusion breaks on greedy quads with hard normals). Main-world
//! side: while [`OutlineSettings::enabled`](super::OutlineSettings) is set, [`sync_outline`]
//! puts an [`OutlineUniform`] on the [`ToonView`] camera with `DepthPrepass` and
//! `NormalPrepass`, and takes the three away when it is not (a prepass costs a second vertex
//! pass of every opaque and cutout mesh: it only runs while lines are drawn). The uniform is
//! extracted to the render world, where [`render`] draws the lines.
//!
//! `outline.wesl` draws a line on a pixel when the background next to it is farther (the
//! second difference of the reverse-Z depth, which is zero across any plane, so a ground
//! seen at a grazing angle never lines up), or when a neighbour no nearer than it has a
//! normal more than `normal_threshold` apart (block edges, steps). Lines are drawn on the
//! near side only, fade with distance, and skip the sky and pixels whose normal prepass
//! alpha is 0 (a material's prepass may mark its pixels so; none does today).

pub mod render;

use bevy::{
    asset::embedded_asset,
    core_pipeline::prepass::{DepthPrepass, NormalPrepass},
    prelude::*,
    render::{
        RenderApp,
        extract_component::{ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin},
        render_resource::ShaderType,
    },
};

use super::{OutlineSettings, ToonSettings, finite_clamp};

/// `outline.wesl`, embedded in the binary like the material shaders.
pub const SHADER: &str = "embedded://game_client/toon/outline.wesl";

/// Widest line, in pixels. Not a tunable: a sanity bound on the neighbour offsets.
pub const MAX_THICKNESS: u32 = 4;

/// Narrowest distance fade, in blocks: the shader divides by it.
const MIN_FADE_BAND: f32 = 1.0;

/// Marks the camera that gets the toon outlines: the player's view (`build_app`), never a
/// second camera.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ToonView;

/// The outline values of one camera, `OutlineUniform` in `outline.wesl` (same fields, same
/// order: checked by a test), every one in range. Extracted to the render world as is; its
/// presence there is what turns the pass on for that view.
#[derive(Component, ExtractComponent, ShaderType, Clone, Copy, Debug, PartialEq)]
#[extract_app(RenderApp)]
pub struct OutlineUniform {
    /// Linear RGB, alpha = opacity.
    pub color: Vec4,
    /// Neighbour offset in pixels, a whole number from 1 to [`MAX_THICKNESS`].
    pub thickness: f32,
    pub depth_threshold: f32,
    pub normal_threshold: f32,
    /// The camera's near plane: Bevy's perspective is infinite reverse-Z, so the view depth
    /// of a depth-buffer value `d` is `near / d`.
    pub near: f32,
    /// Lines fade out over the last `1 / fade_inv_band` blocks before `fade_end`.
    pub fade_end: f32,
    pub fade_inv_band: f32,
}

impl OutlineUniform {
    /// The uniform for `settings` seen through a camera with near plane `near`.
    pub fn new(settings: &OutlineSettings, near: f32) -> Self {
        let linear = LinearRgba::from(settings.color);
        let channel = |value: f32| finite_clamp(value, 0.0, 1.0);
        let fade_start = finite_clamp(settings.fade_start, 0.0, f32::MAX);
        let fade_end = finite_clamp(settings.fade_end, fade_start + MIN_FADE_BAND, f32::MAX);
        Self {
            color: Vec4::new(
                channel(linear.red),
                channel(linear.green),
                channel(linear.blue),
                channel(linear.alpha),
            ),
            thickness: settings.thickness.clamp(1, MAX_THICKNESS) as f32,
            depth_threshold: finite_clamp(settings.depth_threshold, 0.001, 1.0),
            normal_threshold: finite_clamp(settings.normal_threshold, -1.0, 1.0),
            near: finite_clamp(near, 1e-4, f32::MAX),
            fade_end,
            fade_inv_band: 1.0 / (fade_end - fade_start).max(MIN_FADE_BAND),
        }
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "outline.wesl");
    app.add_plugins((
        ExtractComponentPlugin::<OutlineUniform>::default(),
        UniformComponentPlugin::<OutlineUniform>::default(),
        render::plugin,
    ))
    .add_systems(PostUpdate, sync_outline);
}

/// The near plane of a perspective camera; outlines need one (the depth is linearized with
/// it), so other projections get none.
fn near_plane(projection: &Projection) -> Option<f32> {
    match projection {
        Projection::Perspective(perspective) => Some(perspective.near),
        Projection::Orthographic(_) | Projection::Custom(_) => None,
    }
}

/// Puts the outline (with the prepasses it reads) on each [`ToonView`] camera while outlines
/// are on, updates it when the settings or the near plane change, and removes the three when
/// they are off. A camera's `DepthPrepass` and `NormalPrepass` belong to the outlines: nothing
/// else adds them today (a future user must not lose them here).
pub fn sync_outline(
    mut commands: Commands<'_, '_>,
    settings: Res<'_, ToonSettings>,
    views: Query<'_, '_, (Entity, &Projection, Option<&OutlineUniform>), With<ToonView>>,
) {
    for (entity, projection, current) in &views {
        let wanted = near_plane(projection)
            .filter(|_| settings.outline.enabled)
            .map(|near| OutlineUniform::new(&settings.outline, near));
        match (wanted, current) {
            (Some(wanted), Some(current)) if wanted == *current => {}
            (Some(wanted), Some(_)) => {
                commands.entity(entity).insert(wanted);
            }
            (Some(wanted), None) => {
                commands
                    .entity(entity)
                    .insert((wanted, DepthPrepass, NormalPrepass));
            }
            (None, Some(_)) => {
                commands
                    .entity(entity)
                    .remove::<(OutlineUniform, DepthPrepass, NormalPrepass)>();
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toon::shader_struct_fields;

    const SOURCE: &str = include_str!("outline.wesl");

    /// `OutlineUniform` in the shader has the Rust struct's fields, in the same order and with
    /// the same types, so the uniform layouts agree.
    #[test]
    fn shader_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields(SOURCE, "OutlineUniform"),
            [
                "color: vec4<f32>,",
                "thickness: f32,",
                "depth_threshold: f32,",
                "normal_threshold: f32,",
                "near: f32,",
                "fade_end: f32,",
                "fade_inv_band: f32,",
            ]
        );
        // A vec4 (16 bytes) and six 4-byte scalars, rounded up to 16 bytes.
        assert_eq!(OutlineUniform::min_size().get(), 48);
        let source = SOURCE.replace("\r\n", "\n");
        assert!(
            source.contains("@group(0) @binding(2) var<uniform> outline: OutlineUniform;"),
            "outline.wesl must bind the uniform where `render` puts it"
        );
    }

    #[test]
    fn the_uniform_is_always_safe() {
        let settings = OutlineSettings {
            thickness: 2,
            fade_start: 64.0,
            fade_end: 200.0,
            ..ToonSettings::default().outline
        };
        let uniform = OutlineUniform::new(&settings, 0.1);
        assert_eq!(uniform.thickness, settings.thickness as f32);
        assert_eq!(uniform.fade_end, settings.fade_end);
        assert!(
            (1.0 / uniform.fade_inv_band - (settings.fade_end - settings.fade_start)).abs() < 1e-3
        );

        let bad = OutlineSettings {
            enabled: true,
            thickness: 0,
            color: Color::linear_rgba(f32::NAN, 2.0, -1.0, 0.5),
            depth_threshold: f32::NAN,
            normal_threshold: 5.0,
            fade_start: f32::NAN,
            fade_end: -10.0,
        };
        let uniform = OutlineUniform::new(&bad, f32::NAN);
        assert_eq!(uniform.thickness, 1.0);
        assert_eq!(uniform.color, Vec4::new(0.0, 1.0, 0.0, 0.5));
        assert_eq!(uniform.depth_threshold, 0.001);
        assert_eq!(uniform.normal_threshold, 1.0);
        assert_eq!(uniform.near, 1e-4);
        assert_eq!(uniform.fade_end, MIN_FADE_BAND);
        assert_eq!(uniform.fade_inv_band, 1.0 / MIN_FADE_BAND);
        let thick = OutlineUniform::new(
            &OutlineSettings {
                thickness: 99,
                ..settings
            },
            0.1,
        );
        assert_eq!(thick.thickness, MAX_THICKNESS as f32);
    }

    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ToonSettings>()
            .add_systems(Update, sync_outline);
        let camera = app
            .world_mut()
            .spawn((
                ToonView,
                Projection::Perspective(PerspectiveProjection::default()),
            ))
            .id();
        (app, camera)
    }

    /// The outline and its prepasses come and go together, only on the [`ToonView`] camera.
    #[test]
    fn outlines_add_and_remove_the_prepasses() {
        let (mut app, camera) = app();
        let other = app
            .world_mut()
            .spawn(Projection::Perspective(PerspectiveProjection::default()))
            .id();
        // Outlines are on by default: start from off to see them added.
        app.world_mut()
            .resource_mut::<ToonSettings>()
            .outline
            .enabled = false;
        app.update();
        let has = |app: &App, entity: Entity| {
            let entity = app.world().entity(entity);
            (
                entity.contains::<OutlineUniform>(),
                entity.contains::<DepthPrepass>(),
                entity.contains::<NormalPrepass>(),
            )
        };
        assert_eq!(has(&app, camera), (false, false, false), "off");

        app.world_mut()
            .resource_mut::<ToonSettings>()
            .outline
            .enabled = true;
        app.update();
        assert_eq!(has(&app, camera), (true, true, true));
        assert_eq!(has(&app, other), (false, false, false), "main camera only");
        let near = PerspectiveProjection::default().near;
        assert_eq!(
            app.world().get::<OutlineUniform>(camera),
            Some(&OutlineUniform::new(&ToonSettings::default().outline, near))
        );

        app.world_mut()
            .resource_mut::<ToonSettings>()
            .outline
            .thickness = 2;
        app.update();
        let thick = OutlineSettings {
            thickness: 2,
            ..ToonSettings::default().outline
        };
        assert_eq!(
            app.world().get::<OutlineUniform>(camera),
            Some(&OutlineUniform::new(&thick, near)),
            "a change of line style reaches the camera"
        );

        app.world_mut()
            .resource_mut::<ToonSettings>()
            .outline
            .enabled = false;
        app.update();
        assert_eq!(has(&app, camera), (false, false, false));
    }

    #[test]
    fn an_orthographic_camera_gets_no_outline() {
        let (mut app, camera) = app();
        app.world_mut()
            .entity_mut(camera)
            .insert(Projection::Orthographic(
                OrthographicProjection::default_3d(),
            ));
        app.world_mut()
            .resource_mut::<ToonSettings>()
            .outline
            .enabled = true;
        app.update();
        assert!(!app.world().entity(camera).contains::<OutlineUniform>());
    }
}
