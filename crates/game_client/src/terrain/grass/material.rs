//! The grass material: Bevy's `StandardMaterial` (lighting, shadows received, fog) extended
//! with the block texture array, whose sprite layer the cards sample, and the [`GrassLook`]
//! colour values. One instance shared by every grass mesh, so they batch together; separate
//! from the terrain material, whose batch stays as it was. Both styles use it: the vertex
//! layout of a mesh picks the shader's path (`GRASS_BLADES` for blade meshes, added by
//! [`GrassExtension::specialize`]).
//!
//! Alpha cutout (`AlphaMode::Mask(0.5)`, the `AlphaMask3d` phase, right after the opaque
//! terrain in the same render pass; blades never discard, so they keep early depth tests),
//! both faces drawn, casts no shadow (owner's decision; thin shadows flicker and multiply
//! the cost by the cascades, research note §5.3). `grass.wesl` provides the vertex and
//! fragment stages of both the main pass and the prepass, so a depth prepass (planned with
//! the toon outlines, P7) gets the cut-out cards and the blades, moved the same way.
//!
//! Three uniforms: [`GrassLook`] (colours), [`GrassShape`] (what the vertex stage does to
//! the grass: distance fade, density thinning, view lean, wind) and [`GrassInteraction`]
//! (the characters the grass bends away from, step G3). The wind phases and the characters
//! change every frame,
//! so the material is written every frame while grass is shown and the wind blows or a
//! character moves: small uniform re-uploads and a pipeline cache lookup per grass chunk
//! (Bevy re-specializes the entities of a changed material), the way Bevy's
//! `animated_material` example animates. If it ever shows in profiles (G5), the per-frame
//! values can move to a `ShaderBuffer` rewritten in place.

use std::sync::Arc;

use bevy::{
    asset::{AssetEventSystems, embedded_asset},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};

use super::blades::{ATTRIBUTE_BLADE, BladeParams};
use super::cards::{ATTRIBUTE_CARD_ROOT, CoverLooks, Sprite, clamp_or_min};
use super::field::sane_radius;
use super::interaction::{INTERACTOR_CAPACITY, Interactors, gather_interactors};
use super::reach::GrassReach;
use super::wind::WindPhases;
use super::{GrassSettings, GrassStyle, MAX_BEND, TEMPORARY_COVER};
use crate::terrain::chunks::{Appearances, BlockLooks};
use crate::terrain::material::{BlockTextureArray, create_material};
use crate::terrain::textures::{BlockTextures, TEXTURE_SIZE};
use crate::toon::ToonLook;

/// `grass.wesl`, embedded in the binary like `terrain.wesl` (engine code, not pack content).
const SHADER: &str = "embedded://game_client/terrain/grass/grass.wesl";

/// Smallest colour or wind noise cell, in blocks: the shader divides by it.
pub const MIN_NOISE_SCALE: f32 = 0.5;

/// Narrowest distance fade, in blocks: the shader divides by it.
const MIN_FADE_BAND: f32 = 0.01;

/// Shader location of the grass's own vertex attribute in both the main pass and the prepass
/// (the `extra` parameter of the vertex entry points in `grass.wesl`: checked by a test):
/// [`ATTRIBUTE_CARD_ROOT`] for a card mesh, [`ATTRIBUTE_BLADE`] for a blade mesh. Bevy's own
/// attributes use 0 to 7 in both.
pub const GRASS_DATA_LOCATION: u32 = 10;

/// Shader def of the blade path of `grass.wesl`, set for meshes with [`ATTRIBUTE_BLADE`].
pub const BLADES_SHADER_DEF: &str = "GRASS_BLADES";

pub type GrassMaterial = ExtendedMaterial<StandardMaterial, GrassExtension>;

/// The extension's bindings start at 100, after `StandardMaterial`'s (as the terrain's).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GrassExtension {
    /// The block texture array (`BlockTextureArray`), shared with the terrain.
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    #[uniform(102)]
    pub look: GrassLook,
    #[uniform(103)]
    pub shape: GrassShape,
    #[uniform(104)]
    pub interaction: GrassInteraction,
    /// The terrain's toon lighting values (step P7), at `toon::lighting::TOON_LOOK_BINDING`,
    /// written by `toon::lighting::sync_materials`.
    #[uniform(110)]
    pub toon: ToonLook,
}

/// Colour values of the grass, `GrassLook` in `grass.wesl` (same fields, same order: checked
/// by a test). From [`GrassSettings`]; a change updates the material, no rebuild.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct GrassLook {
    /// Brightness factor at the root and at the tip: of the sprite for cards, of the block's
    /// tint for blades (`blade_root_value`, `blade_tip_value`).
    pub root_value: f32,
    pub tip_value: f32,
    pub tip_warmth: f32,
    pub noise_strength: f32,
    pub noise_scale: f32,
    // Blades only (step G5).
    pub value_jitter: f32,
    pub hue_jitter: f32,
    pub translucency: f32,
    /// Share of the blade's own normal in its lighting normal, in `0..=1`.
    pub normal_blend: f32,
}

impl GrassLook {
    pub fn new(settings: &GrassSettings) -> Self {
        let (root_value, tip_value) = match settings.style {
            GrassStyle::Blades => (settings.blade_root_value, settings.blade_tip_value),
            GrassStyle::Cards => (settings.root_value, settings.tip_value),
        };
        Self {
            root_value,
            tip_value,
            tip_warmth: settings.tip_warmth,
            noise_strength: settings.noise_strength,
            // Not `max`, which keeps a NaN.
            noise_scale: if settings.noise_scale > MIN_NOISE_SCALE {
                settings.noise_scale
            } else {
                MIN_NOISE_SCALE
            },
            value_jitter: settings.blade_value_jitter,
            hue_jitter: settings.blade_hue_jitter,
            translucency: settings.translucency,
            // The shader normalizes a blend of two perpendicular unit vectors: never zero
            // within `0..=1`.
            normal_blend: clamp_or_min(settings.normal_blend, 0.0, 1.0),
        }
    }
}

/// What the vertex stage does to the cards, `GrassShape` in `grass.wesl` (same fields, same
/// order: checked by a test). From [`GrassSettings`] and the [`GrassReach`], every value made
/// safe (no division by zero, no NaN), and the [`WindPhases`] of the frame.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct GrassShape {
    /// Cards shrink toward their root over the last `1 / fade_inv_band` blocks before
    /// `fade_end` (the build radius), from the camera.
    pub fade_end: f32,
    pub fade_inv_band: f32,
    /// Lean away from the camera per block of height, seen from straight above.
    pub view_lean: f32,
    /// [`MAX_BEND`].
    pub max_bend: f32,
    /// Unit direction the wind blows toward (world x, z), zero for none.
    pub wind_direction: Vec2,
    pub gust_strength: f32,
    /// 1 / gust cell size: noise cells per block.
    pub gust_inv_scale: f32,
    /// [`WindPhases::gust`].
    pub gust_scroll: f32,
    pub flutter_strength: f32,
    pub flutter_inv_scale: f32,
    pub flutter_scroll: f32,
    // Rolling waves (step G5).
    pub wave_strength: f32,
    /// 1 / distance between crests: wavelengths per block.
    pub wave_inv_length: f32,
    /// [`WindPhases::wave`], in wavelengths.
    pub wave_scroll: f32,
    /// Share of a wave that bends the grass, in `MIN_WAVE_BAND..=1`.
    pub wave_band: f32,
    /// How far the gust noise shifts the wave fronts, in wavelengths.
    pub wave_meander: f32,
    // Blade density (step G5): `blades::Density` and `blades::BladeParams`, the very values
    // the meshes were built for.
    /// Blades per block at full density.
    pub blades: f32,
    pub density_full_radius: f32,
    pub density_slope: f32,
    pub min_density: f32,
    pub max_widen: f32,
}

/// Narrowest wave crest: the shader's `smoothstep` needs distinct edges.
const MIN_WAVE_BAND: f32 = 0.01;
/// Farthest the gust noise shifts a wave front, in wavelengths.
const MAX_WAVE_MEANDER: f32 = 4.0;

impl GrassShape {
    pub fn new(settings: &GrassSettings, reach: GrassReach, phases: WindPhases) -> Self {
        // The build radius: past it, no chunk has grass, so every card is gone by then.
        let fade_end = sane_radius(reach.radius);
        let fade_start = clamp_or_min(reach.fade_start, 0.0, fade_end);
        let band = (fade_end - fade_start).max(MIN_FADE_BAND);
        let bend = |value: f32| clamp_or_min(value, 0.0, MAX_BEND);
        let blades = BladeParams::new(settings);
        let density = blades.density(reach);
        Self {
            fade_end,
            fade_inv_band: 1.0 / band,
            view_lean: bend(settings.view_lean),
            max_bend: MAX_BEND,
            // Zero for a zero, infinite or NaN vector.
            wind_direction: settings.wind_direction.normalize_or_zero(),
            gust_strength: bend(settings.gust_strength),
            gust_inv_scale: inverse_scale(settings.gust_scale),
            gust_scroll: phases.gust,
            flutter_strength: bend(settings.flutter_strength),
            flutter_inv_scale: inverse_scale(settings.flutter_scale),
            flutter_scroll: phases.flutter,
            wave_strength: bend(settings.wave_strength),
            wave_inv_length: inverse_scale(settings.wave_length),
            wave_scroll: phases.wave,
            wave_band: clamp_or_min(settings.wave_band, MIN_WAVE_BAND, 1.0),
            wave_meander: clamp_or_min(settings.wave_meander, 0.0, MAX_WAVE_MEANDER),
            blades: f32::from(blades.blades()),
            density_full_radius: density.full_radius,
            density_slope: density.slope,
            min_density: density.min,
            max_widen: blades.max_widen(),
        }
    }
}

/// The characters the cards bend away from, `GrassInteraction` in `grass.wesl` (same
/// fields, same order: checked by a test). From [`GrassSettings`], every value made safe (a
/// radius above zero for every interactor in use, no NaN), and the frame's [`Interactors`].
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct GrassInteraction {
    /// Interactors in use, at most [`INTERACTOR_CAPACITY`].
    pub count: u32,
    /// Displacement per block of height of a card rooted at an interactor's feet, within
    /// `0..=MAX_BEND`.
    pub strength: f32,
    /// World feet position (x, y, z) and reach radius in blocks (w, above zero) of each
    /// interactor in use, the local player first; zero past `count`.
    pub interactors: [Vec4; INTERACTOR_CAPACITY],
}

impl GrassInteraction {
    pub fn new(settings: &GrassSettings, interactors: &Interactors) -> Self {
        let strength = clamp_or_min(settings.interact_strength, 0.0, MAX_BEND);
        let radius = sane_radius(settings.interact_radius);
        let mut interaction = Self {
            count: 0,
            strength,
            interactors: [Vec4::ZERO; INTERACTOR_CAPACITY],
        };
        // A zero radius would divide by zero in the shader; a zero strength bends nothing.
        if radius <= 0.0 || strength <= 0.0 {
            return interaction;
        }
        for (slot, feet) in interaction.interactors.iter_mut().zip(interactors.feet()) {
            *slot = feet.extend(radius);
            interaction.count += 1;
        }
        interaction
    }
}

/// 1 / `scale`, the cell at least [`MIN_NOISE_SCALE`] (as `wind::advance` uses it).
fn inverse_scale(scale: f32) -> f32 {
    // Not `max`, which keeps a NaN.
    1.0 / if scale > MIN_NOISE_SCALE {
        scale
    } else {
        MIN_NOISE_SCALE
    }
}

impl MaterialExtension for GrassExtension {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// No shadow pipeline at all (grass entities also carry `NotShadowCaster`). Receiving
    /// shadows does not depend on it.
    fn enable_shadows() -> bool {
        false
    }

    /// Adds the grass's own attribute at [`GRASS_DATA_LOCATION`] to the vertex buffer layout
    /// Bevy built for the pass: [`ATTRIBUTE_BLADE`] for a blade mesh, with the
    /// [`BLADES_SHADER_DEF`] def in both stages, else [`ATTRIBUTE_CARD_ROOT`]. Bevy's mesh
    /// pipeline and its prepass pipeline each put the standard attributes they use (at their
    /// own locations) in one interleaved buffer, and call this for both, so the attribute
    /// reaches both vertex stages. A mesh with neither is refused (a pipeline error), never
    /// drawn without wind. The pipeline is specialized per vertex layout, so both styles
    /// could even be drawn at once.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let blades = layout.0.contains(ATTRIBUTE_BLADE);
        let attribute = if blades {
            ATTRIBUTE_BLADE
        } else {
            ATTRIBUTE_CARD_ROOT
        };
        let extra = layout
            .0
            .get_layout(&[attribute.at_shader_location(GRASS_DATA_LOCATION)])?;
        if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
            buffer.attributes.extend(extra.attributes);
        }
        if blades {
            descriptor.vertex.shader_defs.push(BLADES_SHADER_DEF.into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push(BLADES_SHADER_DEF.into());
            }
        }
        Ok(())
    }
}

/// Which blocks grow grass and its sprite, shared with the build tasks. Absent when the
/// [`TEMPORARY_COVER`] rule finds no grass top texture: then there is no grass. Without the
/// sprite, only the cards style grows nothing (blades need no sprite).
#[derive(Resource, Clone, Debug)]
pub struct GrassLooks(pub Arc<CoverLooks>);

/// The material shared by every grass mesh.
#[derive(Resource, Clone, Debug)]
pub struct GrassMaterialHandle(pub Handle<GrassMaterial>);

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "grass.wesl");
    app.add_plugins(MaterialPlugin::<GrassMaterial>::default())
        .add_systems(
            Startup,
            (
                // `create_material` removes `BlockTextures` and inserts `BlockTextureArray`.
                prepare_looks.before(create_material),
                create_grass_material.after(create_material),
            ),
        )
        // After the frame's wind (`Update`) and interactors; before Bevy turns the frame's
        // asset changes into the `AssetEvent`s the render world extracts, so the material
        // reaches the GPU in this frame.
        .add_systems(
            PostUpdate,
            update_uniforms
                .after(gather_interactors)
                .before(AssetEventSystems),
        );
}

fn prepare_looks(
    mut commands: Commands<'_, '_>,
    textures: Res<'_, BlockTextures>,
    appearances: Res<'_, Appearances>,
) {
    match cover_looks(&textures, &appearances.0) {
        Ok((looks, no_sprite)) => {
            match (looks.sprite(), no_sprite) {
                (Some(sprite), _) => info!(
                    "grass cards: sprite `{}` (layer {}, uv {:?} to {:?})",
                    TEMPORARY_COVER.sprite, sprite.layer, sprite.uv_min, sprite.uv_max
                ),
                (None, reason) => warn!(
                    "no grass cards ({}): the cards style grows nothing, blades are unaffected",
                    reason.unwrap_or_default()
                ),
            }
            commands.insert_resource(GrassLooks(Arc::new(looks)));
        }
        Err(reason) => warn!("no grass: {reason}"),
    }
}

/// The [`TEMPORARY_COVER`] rule resolved against the loaded textures: an error without the
/// grass top texture (no grass at all); without a usable sprite, looks without one and the
/// reason (the blades still grow, the cards do not).
fn cover_looks(
    textures: &BlockTextures,
    looks: &BlockLooks,
) -> Result<(CoverLooks, Option<String>), String> {
    let rule = TEMPORARY_COVER;
    let top = textures
        .layer_of(rule.top_texture)
        .ok_or_else(|| format!("no block uses the `{}` texture", rule.top_texture))?;
    let sprite = textures
        .layer_of(rule.sprite)
        .ok_or_else(|| format!("no `{}` sprite texture", rule.sprite))
        .and_then(|layer| {
            textures
                .layer_rgba(layer)
                .and_then(|rgba| Sprite::from_rgba(layer, rgba, TEXTURE_SIZE))
                .ok_or_else(|| format!("the `{}` sprite is fully transparent", rule.sprite))
        });
    let (sprite, no_sprite) = match sprite {
        Ok(sprite) => (Some(sprite), None),
        Err(reason) => (None, Some(reason)),
    };
    Ok((CoverLooks::from_top_layer(looks, top, sprite), no_sprite))
}

fn create_grass_material(
    mut commands: Commands<'_, '_>,
    array: Option<Res<'_, BlockTextureArray>>,
    looks: Option<Res<'_, GrassLooks>>,
    settings: Res<'_, GrassSettings>,
    reach: Res<'_, GrassReach>,
    mut materials: ResMut<'_, Assets<GrassMaterial>>,
) {
    let (Some(array), Some(_)) = (array, looks) else {
        return;
    };
    let material = materials.add(GrassMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            reflectance: 0.1,
            alpha_mode: AlphaMode::Mask(0.5),
            // Both faces drawn, both lit with the vertex normal (up): `double_sided` would
            // flip it on back faces and light them as if facing down.
            cull_mode: None,
            double_sided: false,
            ..default()
        },
        extension: GrassExtension {
            textures: array.0.clone(),
            look: GrassLook::new(&settings),
            shape: GrassShape::new(&settings, *reach, WindPhases::default()),
            interaction: GrassInteraction::new(&settings, &Interactors::default()),
            toon: ToonLook::default(),
        },
    });
    commands.insert_resource(GrassMaterialHandle(material));
}

/// Writes the uniforms into the material when they changed: the settings, the reach (every
/// frame while it eases toward a new view distance), the wind phases (every frame while the
/// wind blows) or the interactors (every frame while a character moves). Not while grass is hidden: no mesh uses the material then, and the settings
/// change that shows it again writes them.
fn update_uniforms(
    settings: Res<'_, GrassSettings>,
    reach: Res<'_, GrassReach>,
    phases: Res<'_, WindPhases>,
    interactors: Res<'_, Interactors>,
    handle: Option<Res<'_, GrassMaterialHandle>>,
    mut materials: ResMut<'_, Assets<GrassMaterial>>,
) {
    let Some(handle) = handle.filter(|_| settings.enabled) else {
        return;
    };
    let look = GrassLook::new(&settings);
    let shape = GrassShape::new(&settings, *reach, *phases);
    let interaction = GrassInteraction::new(&settings, &interactors);
    // Compared through `Deref` first: a write through `DerefMut` marks the material changed.
    if let Some(mut material) = materials.get_mut(&handle.0)
        && (material.extension.look != look
            || material.extension.shape != shape
            || material.extension.interaction != interaction)
    {
        let extension = &mut material.extension;
        extension.look = look;
        extension.shape = shape;
        extension.interaction = interaction;
    }
}

/// Shader errors only show at runtime: these tests check what the shader shares with Rust as
/// text, like the terrain material's.
#[cfg(test)]
mod tests {
    use game_voxel::{BlockAppearance, BlockAppearances, Face, FaceFlags, FaceTexture};

    use super::*;
    use crate::terrain::grass::interaction::gather;
    use crate::terrain::grass::wind::WIND_PERIOD_CELLS;
    use crate::terrain::textures::DecodedTexture;

    const SOURCE: &str = include_str!("grass.wesl");

    #[test]
    fn shader_bindings_match_the_extension() {
        let source = SOURCE.replace("\r\n", "\n");
        for part in [
            "@binding(100)\nvar block_textures: texture_2d_array<f32>;",
            "@binding(101)\nvar block_sampler: sampler;",
            "@binding(102)\nvar<uniform> grass_look: GrassLook;",
        ] {
            assert!(source.contains(part), "grass.wesl must declare `{part}`");
        }
    }

    /// The field lines of WGSL struct `name` in the shader, comments left out.
    fn shader_struct_fields(name: &str) -> Vec<&'static str> {
        let header = format!("struct {name} {{");
        let start = SOURCE.find(&header).expect("struct in grass.wesl");
        let end = start + SOURCE[start..].find('}').expect("end of the struct");
        SOURCE[start..end]
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect()
    }

    /// `GrassLook` in the shader has the Rust struct's fields, in the same order.
    #[test]
    fn shader_look_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields("GrassLook"),
            [
                "root_value: f32,",
                "tip_value: f32,",
                "tip_warmth: f32,",
                "noise_strength: f32,",
                "noise_scale: f32,",
                "value_jitter: f32,",
                "hue_jitter: f32,",
                "translucency: f32,",
                "normal_blend: f32,",
            ]
        );
        // Same size as the WGSL struct: nine floats.
        assert_eq!(GrassLook::min_size().get(), 36);
    }

    /// The look follows the style: the blade values for blades, the sprite ones for cards;
    /// the normal blend stays within `0..=1`.
    #[test]
    fn the_look_follows_the_style() {
        let settings = GrassSettings::default();
        let blades = GrassLook::new(&settings);
        assert_eq!(
            (blades.root_value, blades.tip_value),
            (settings.blade_root_value, settings.blade_tip_value)
        );
        let cards = GrassLook::new(&GrassSettings {
            style: GrassStyle::Cards,
            ..settings.clone()
        });
        assert_eq!(
            (cards.root_value, cards.tip_value),
            (settings.root_value, settings.tip_value)
        );
        for blend in [f32::NAN, -1.0, 7.0] {
            let look = GrassLook::new(&GrassSettings {
                normal_blend: blend,
                ..settings.clone()
            });
            assert!((0.0..=1.0).contains(&look.normal_blend), "{blend}");
        }
    }

    /// `GrassShape` in the shader has the Rust struct's fields, in the same order and with
    /// the same types (`Vec2` is `vec2<f32>`), so the uniform layouts agree.
    #[test]
    fn shader_shape_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields("GrassShape"),
            [
                "fade_end: f32,",
                "fade_inv_band: f32,",
                "view_lean: f32,",
                "max_bend: f32,",
                "wind_direction: vec2<f32>,",
                "gust_strength: f32,",
                "gust_inv_scale: f32,",
                "gust_scroll: f32,",
                "flutter_strength: f32,",
                "flutter_inv_scale: f32,",
                "flutter_scroll: f32,",
                "wave_strength: f32,",
                "wave_inv_length: f32,",
                "wave_scroll: f32,",
                "wave_band: f32,",
                "wave_meander: f32,",
                "blades: f32,",
                "density_full_radius: f32,",
                "density_slope: f32,",
                "min_density: f32,",
                "max_widen: f32,",
            ]
        );
        // Same size as the WGSL struct: 4 + 2 + 16 floats, the vec2 8-byte aligned at 16,
        // the end (84 bytes) rounded up to the struct's 8-byte alignment.
        assert_eq!(GrassShape::min_size().get(), 88);
        let source = SOURCE.replace("\r\n", "\n");
        assert!(
            source.contains("@binding(103)\nvar<uniform> grass_shape: GrassShape;"),
            "grass.wesl must bind GrassShape at 103"
        );
    }

    /// `GrassInteraction` in the shader has the Rust struct's fields, in the same order, its
    /// array as long as [`INTERACTOR_CAPACITY`], so the uniform layouts agree.
    #[test]
    fn shader_interaction_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields("GrassInteraction"),
            [
                "count: u32,",
                "strength: f32,",
                "interactors: array<vec4<f32>, INTERACTOR_CAPACITY>,",
            ]
        );
        let capacity = format!("const INTERACTOR_CAPACITY: u32 = {INTERACTOR_CAPACITY};");
        assert!(
            SOURCE.contains(&capacity),
            "grass.wesl must declare `{capacity}`"
        );
        // Same size as the WGSL struct: two 4-byte scalars, the array 16-byte aligned at 16,
        // 16 bytes per element.
        assert_eq!(
            GrassInteraction::min_size().get(),
            16 + 16 * INTERACTOR_CAPACITY as u64
        );
        let source = SOURCE.replace("\r\n", "\n");
        assert!(
            source.contains("@binding(104)\nvar<uniform> grass_interaction: GrassInteraction;"),
            "grass.wesl must bind GrassInteraction at 104"
        );
    }

    /// The interactors in use carry the radius; any broken setting gives a uniform the
    /// shader can use safely (no zero radius in use, strength within `0..=MAX_BEND`).
    #[test]
    fn the_interaction_is_always_safe() {
        let characters = [
            (Vec3::new(1.0, 2.0, 3.0), true),
            (Vec3::new(4.0, 5.0, 6.0), false),
        ];
        let interactors = gather(Vec3::ZERO, characters, 8, 100.0);
        let settings = GrassSettings::default();
        let interaction = GrassInteraction::new(&settings, &interactors);
        assert_eq!(interaction.count, 2);
        assert_eq!(interaction.strength, settings.interact_strength);
        assert_eq!(
            interaction.interactors[..2],
            [
                Vec4::new(1.0, 2.0, 3.0, settings.interact_radius),
                Vec4::new(4.0, 5.0, 6.0, settings.interact_radius),
            ]
        );
        assert!(
            interaction.interactors[2..]
                .iter()
                .all(|v| *v == Vec4::ZERO)
        );

        // Strength clamped to the total bend limit.
        let strong = GrassSettings {
            interact_strength: 9.0,
            ..GrassSettings::default()
        };
        assert_eq!(
            GrassInteraction::new(&strong, &interactors).strength,
            MAX_BEND
        );
        // No radius or no strength: nothing in use.
        for broken in [
            GrassSettings {
                interact_radius: 0.0,
                ..GrassSettings::default()
            },
            GrassSettings {
                interact_radius: f32::NAN,
                ..GrassSettings::default()
            },
            GrassSettings {
                interact_strength: f32::NAN,
                ..GrassSettings::default()
            },
            GrassSettings {
                interact_strength: -1.0,
                ..GrassSettings::default()
            },
        ] {
            let interaction = GrassInteraction::new(&broken, &interactors);
            assert_eq!(interaction.count, 0, "{broken:?}");
            assert!(interaction.strength.is_finite());
        }
        // A huge radius stays finite.
        let wide = GrassSettings {
            interact_radius: f32::INFINITY,
            ..GrassSettings::default()
        };
        let interaction = GrassInteraction::new(&wide, &interactors);
        assert!(interaction.interactors[0].w.is_finite());
    }

    /// Both vertex entry points read the grass attribute (card root or blade shape) at the
    /// location `specialize` binds it, and the blade path is behind the def it sets.
    #[test]
    fn shader_reads_the_grass_attribute_where_specialize_puts_it() {
        let parameter = format!("@location({GRASS_DATA_LOCATION}) extra: vec4<f32>");
        assert_eq!(SOURCE.matches(&parameter).count(), 2, "{parameter}");
        assert!(SOURCE.contains(&format!("@if({BLADES_SHADER_DEF})")));
        assert!(SOURCE.contains(&format!("@if(!{BLADES_SHADER_DEF})")));
        // The blade's facing from its yaw, as `blades::push_site` builds its triangles.
        assert!(SOURCE.contains("vec3<f32>(-sin(yaw), 0.0, cos(yaw))"));
        assert!(SOURCE.contains("vec3<f32>(cos(yaw), 0.0, sin(yaw))"));
        let period = format!("const WIND_PERIOD_CELLS: i32 = {WIND_PERIOD_CELLS};");
        assert!(
            SOURCE.contains(&period),
            "grass.wesl must declare `{period}`"
        );
        assert!(WIND_PERIOD_CELLS.is_power_of_two());
    }

    /// Fade: ends at the build radius, the band never empty; every value safe.
    #[test]
    fn the_shape_is_always_safe() {
        let phases = WindPhases {
            gust: 3.0,
            flutter: 9.0,
            wave: 4.5,
        };
        let settings = GrassSettings::default();
        let reach = GrassReach::default();
        let shape = GrassShape::new(&settings, reach, phases);
        assert_eq!(shape.fade_end, reach.radius);
        assert!((1.0 / shape.fade_inv_band - 12.0).abs() < 1e-4);
        assert!((shape.wind_direction.length() - 1.0).abs() < 1e-6);
        assert_eq!(
            (shape.gust_scroll, shape.flutter_scroll, shape.wave_scroll),
            (3.0, 9.0, 4.5)
        );
        assert_eq!(shape.max_bend, MAX_BEND);
        assert!((shape.wave_inv_length - 1.0 / settings.wave_length).abs() < 1e-7);
        // The density the meshes were built for.
        let blades = BladeParams::new(&settings);
        assert_eq!(shape.blades, f32::from(blades.blades()));
        assert_eq!(shape.density_slope, blades.density(reach).slope);
        assert_eq!(shape.min_density, settings.min_density);
        assert_eq!(shape.max_widen, settings.max_widen);

        let bad_reach = GrassReach {
            radius: f32::NAN,
            fade_start: f32::NAN,
        };
        let bad = GrassSettings {
            view_lean: 9.0,
            wind_direction: Vec2::new(f32::NAN, 1.0),
            gust_strength: -1.0,
            gust_scale: 0.0,
            flutter_strength: f32::NAN,
            flutter_scale: f32::INFINITY,
            wave_strength: f32::INFINITY,
            wave_length: f32::NAN,
            wave_band: 0.0,
            wave_meander: f32::NAN,
            min_density: 0.0,
            max_widen: f32::NAN,
            ..GrassSettings::default()
        };
        let shape = GrassShape::new(&bad, bad_reach, phases);
        assert_eq!(shape.wave_strength, MAX_BEND);
        assert_eq!(shape.wave_inv_length, 1.0 / MIN_NOISE_SCALE);
        assert_eq!(shape.wave_band, MIN_WAVE_BAND);
        assert_eq!(shape.wave_meander, 0.0);
        assert!(shape.min_density > 0.0 && shape.density_slope.is_finite());
        assert_eq!(shape.max_widen, 1.0);
        assert_eq!(shape.fade_end, 0.0);
        assert_eq!(shape.fade_inv_band, 1.0 / MIN_FADE_BAND);
        assert_eq!(shape.view_lean, MAX_BEND);
        assert_eq!(shape.wind_direction, Vec2::ZERO);
        assert_eq!(shape.gust_strength, 0.0);
        assert_eq!(shape.gust_inv_scale, 1.0 / MIN_NOISE_SCALE);
        assert_eq!(shape.flutter_strength, 0.0);
        assert_eq!(shape.flutter_inv_scale, 0.0);
        // A fade start past the radius: a hard edge at the radius, still no division by 0.
        let late = GrassShape::new(
            &settings,
            GrassReach {
                radius: 48.0,
                fade_start: 500.0,
            },
            phases,
        );
        assert_eq!(late.fade_end, 48.0);
        assert_eq!(late.fade_inv_band, 1.0 / MIN_FADE_BAND);
    }

    #[test]
    fn the_look_keeps_the_noise_cell_away_from_zero() {
        for scale in [0.0, -3.0, f32::NAN] {
            let look = GrassLook::new(&GrassSettings {
                noise_scale: scale,
                ..GrassSettings::default()
            });
            assert_eq!(look.noise_scale, MIN_NOISE_SCALE, "{scale}");
        }
        assert_eq!(
            GrassLook::new(&GrassSettings::default()).noise_scale,
            GrassSettings::default().noise_scale
        );
    }

    fn texture(name: &str, alpha: u8) -> DecodedTexture {
        DecodedTexture {
            name: name.into(),
            file: format!("{name}.png"),
            width: 32,
            height: 32,
            rgba: [200, 200, 200, alpha].repeat(32 * 32),
        }
    }

    /// The rule finds the grass top's layer and the sprite's. No grass top turns grass off
    /// with a reason; a missing or transparent sprite only drops the cards' sprite, with a
    /// reason (blades need none), never failing.
    #[test]
    fn the_cover_rule_resolves_against_the_textures() {
        let mut top = BlockAppearance::MISSING;
        top.faces[Face::PosY as usize] = FaceTexture {
            layer: 2,
            flags: FaceFlags::TINTED,
        };
        top.tint = [255, 255, 255];
        let appearances = BlockAppearances::new(vec![BlockAppearance::MISSING, top]);
        let looks = BlockLooks::new(appearances.clone());
        let new = |textures| BlockTextures::new(appearances.clone(), textures).unwrap();

        let mut textures = new(vec![texture("dirt", 255), texture("grass_top", 255)]);
        let (bare, missing_sprite) = cover_looks(&textures, &looks).unwrap();
        assert_eq!(bare.sprite(), None);
        assert_eq!(bare.tint(game_voxel::BlockId(1)), Some([1.0; 3]));
        let missing_sprite = missing_sprite.unwrap();
        assert!(missing_sprite.contains("short_grass"), "{missing_sprite}");
        let layer = textures.add_sprite(texture("short_grass", 255)).unwrap();
        let (cover, no_sprite) = cover_looks(&textures, &looks).unwrap();
        assert_eq!(no_sprite, None);
        assert_eq!(cover.tint(game_voxel::BlockId(1)), Some([1.0; 3]));
        assert_eq!(cover.sprite().map(|sprite| sprite.layer), Some(layer));

        let mut clear = new(vec![texture("grass_top", 255)]);
        clear.add_sprite(texture("short_grass", 0)).unwrap();
        let (clear_cover, transparent) = cover_looks(&clear, &looks).unwrap();
        assert_eq!(clear_cover.sprite(), None);
        assert!(transparent.unwrap().contains("transparent"));
        let no_top = new(vec![texture("dirt", 255)]);
        assert!(
            cover_looks(&no_top, &looks)
                .unwrap_err()
                .contains("grass_top")
        );
    }
}
