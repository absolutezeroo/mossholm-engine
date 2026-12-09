//! The grass material: Bevy's `StandardMaterial` (lighting, shadows received, fog) extended
//! with the block texture array, whose sprite layer the cards sample, and the [`GrassLook`]
//! colour values. One instance shared by every grass mesh, so they batch together; separate
//! from the terrain material, whose batch stays as it was.
//!
//! Alpha cutout (`AlphaMode::Mask(0.5)`, the `AlphaMask3d` phase, right after the opaque
//! terrain in the same render pass), both faces drawn, casts no shadow (owner's decision;
//! thin alpha-tested shadows flicker and multiply the cost by the cascades, research note
//! §5.3). `grass.wesl` provides the vertex and fragment stages of both the main pass and the
//! prepass, so a depth prepass (planned with the toon outlines, P7) gets the cut-out cards,
//! not solid quads, moved the same way.
//!
//! Three uniforms: [`GrassLook`] (colours), [`GrassShape`] (what the vertex stage does to
//! the cards: distance fade, view lean, wind) and [`GrassInteraction`] (the characters the
//! cards bend away from, step G3). The wind phases and the characters change every frame,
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

use super::cards::{ATTRIBUTE_CARD_ROOT, CoverLooks, Sprite, clamp_or_min};
use super::field::sane_radius;
use super::interaction::{INTERACTOR_CAPACITY, Interactors, gather_interactors};
use super::wind::WindPhases;
use super::{GrassSettings, MAX_BEND, TEMPORARY_COVER};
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

/// Shader location of [`ATTRIBUTE_CARD_ROOT`] in both the main pass and the prepass (the
/// `root` parameter of the vertex entry points in `grass.wesl`: checked by a test). Bevy's
/// own attributes use 0 to 7 in both.
pub const CARD_ROOT_LOCATION: u32 = 10;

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

/// Colour values of the cards, `GrassLook` in `grass.wesl` (same fields, same order: checked
/// by a test). From [`GrassSettings`]; a change updates the material, no rebuild.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct GrassLook {
    pub root_value: f32,
    pub tip_value: f32,
    pub tip_warmth: f32,
    pub noise_strength: f32,
    pub noise_scale: f32,
}

impl GrassLook {
    pub fn new(settings: &GrassSettings) -> Self {
        Self {
            root_value: settings.root_value,
            tip_value: settings.tip_value,
            tip_warmth: settings.tip_warmth,
            noise_strength: settings.noise_strength,
            // Not `max`, which keeps a NaN.
            noise_scale: if settings.noise_scale > MIN_NOISE_SCALE {
                settings.noise_scale
            } else {
                MIN_NOISE_SCALE
            },
        }
    }
}

/// What the vertex stage does to the cards, `GrassShape` in `grass.wesl` (same fields, same
/// order: checked by a test). From [`GrassSettings`], every value made safe (no division by
/// zero, no NaN), and the [`WindPhases`] of the frame.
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
}

impl GrassShape {
    pub fn new(settings: &GrassSettings, phases: WindPhases) -> Self {
        // The build radius: past it, no chunk has grass, so every card is gone by then.
        let fade_end = sane_radius(settings.radius);
        let fade_start = clamp_or_min(settings.fade_start, 0.0, fade_end);
        let band = (fade_end - fade_start).max(MIN_FADE_BAND);
        let bend = |value: f32| clamp_or_min(value, 0.0, MAX_BEND);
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

    /// Adds [`ATTRIBUTE_CARD_ROOT`] at [`CARD_ROOT_LOCATION`] to the vertex buffer layout
    /// Bevy built for the pass: its mesh pipeline and its prepass pipeline each put the
    /// standard attributes they use (at their own locations) in one interleaved buffer, and
    /// call this for both, so the root reaches both vertex stages. A mesh without the
    /// attribute is refused (a pipeline error), never drawn without wind.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let root = layout
            .0
            .get_layout(&[ATTRIBUTE_CARD_ROOT.at_shader_location(CARD_ROOT_LOCATION)])?;
        if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
            buffer.attributes.extend(root.attributes);
        }
        Ok(())
    }
}

/// Which blocks grow grass and its sprite, shared with the build tasks. Absent when the
/// [`TEMPORARY_COVER`] rule finds no texture to use: then there is no grass.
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
        Ok(looks) => {
            let sprite = looks.sprite();
            info!(
                "grass cards: sprite `{}` (layer {}, uv {:?} to {:?})",
                TEMPORARY_COVER.sprite, sprite.layer, sprite.uv_min, sprite.uv_max
            );
            commands.insert_resource(GrassLooks(Arc::new(looks)));
        }
        Err(reason) => warn!("no grass cards: {reason}"),
    }
}

/// The [`TEMPORARY_COVER`] rule resolved against the loaded textures.
fn cover_looks(textures: &BlockTextures, looks: &BlockLooks) -> Result<CoverLooks, String> {
    let rule = TEMPORARY_COVER;
    let top = textures
        .layer_of(rule.top_texture)
        .ok_or_else(|| format!("no block uses the `{}` texture", rule.top_texture))?;
    let layer = textures
        .layer_of(rule.sprite)
        .ok_or_else(|| format!("no `{}` sprite texture", rule.sprite))?;
    let sprite = textures
        .layer_rgba(layer)
        .and_then(|rgba| Sprite::from_rgba(layer, rgba, TEXTURE_SIZE))
        .ok_or_else(|| format!("the `{}` sprite is fully transparent", rule.sprite))?;
    Ok(CoverLooks::from_top_layer(looks, top, sprite))
}

fn create_grass_material(
    mut commands: Commands<'_, '_>,
    array: Option<Res<'_, BlockTextureArray>>,
    looks: Option<Res<'_, GrassLooks>>,
    settings: Res<'_, GrassSettings>,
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
            shape: GrassShape::new(&settings, WindPhases::default()),
            interaction: GrassInteraction::new(&settings, &Interactors::default()),
            toon: ToonLook::default(),
        },
    });
    commands.insert_resource(GrassMaterialHandle(material));
}

/// Writes the uniforms into the material when they changed: the settings, the wind phases
/// (every frame while the wind blows) or the interactors (every frame while a character
/// moves). Not while grass is hidden: no mesh uses the material then, and the settings
/// change that shows it again writes them.
fn update_uniforms(
    settings: Res<'_, GrassSettings>,
    phases: Res<'_, WindPhases>,
    interactors: Res<'_, Interactors>,
    handle: Option<Res<'_, GrassMaterialHandle>>,
    mut materials: ResMut<'_, Assets<GrassMaterial>>,
) {
    let Some(handle) = handle.filter(|_| settings.enabled) else {
        return;
    };
    let look = GrassLook::new(&settings);
    let shape = GrassShape::new(&settings, *phases);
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
            ]
        );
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
            ]
        );
        // Same size as the WGSL struct: 4 + 2 + 6 floats, the vec2 8-byte aligned at 16,
        // rounded up to 16 bytes for the uniform address space.
        assert_eq!(GrassShape::min_size().get(), 48);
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

    /// Both vertex entry points read the card root at the location `specialize` binds it.
    #[test]
    fn shader_reads_the_card_root_where_specialize_puts_it() {
        let parameter = format!("@location({CARD_ROOT_LOCATION}) root: vec3<f32>");
        assert_eq!(SOURCE.matches(&parameter).count(), 2, "{parameter}");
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
        };
        let shape = GrassShape::new(&GrassSettings::default(), phases);
        assert_eq!(shape.fade_end, GrassSettings::default().radius);
        assert!((1.0 / shape.fade_inv_band - 12.0).abs() < 1e-4);
        assert!((shape.wind_direction.length() - 1.0).abs() < 1e-6);
        assert_eq!((shape.gust_scroll, shape.flutter_scroll), (3.0, 9.0));
        assert_eq!(shape.max_bend, MAX_BEND);

        let bad = GrassSettings {
            radius: f32::NAN,
            fade_start: f32::NAN,
            view_lean: 9.0,
            wind_direction: Vec2::new(f32::NAN, 1.0),
            gust_strength: -1.0,
            gust_scale: 0.0,
            flutter_strength: f32::NAN,
            flutter_scale: f32::INFINITY,
            ..GrassSettings::default()
        };
        let shape = GrassShape::new(&bad, phases);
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
            &GrassSettings {
                fade_start: 500.0,
                ..GrassSettings::default()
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

    /// The rule finds the grass top's layer and the sprite's; any missing piece turns grass
    /// off with a reason instead of failing.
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
        let missing_sprite = cover_looks(&textures, &looks).unwrap_err();
        assert!(missing_sprite.contains("short_grass"), "{missing_sprite}");
        let layer = textures.add_sprite(texture("short_grass", 255)).unwrap();
        let cover = cover_looks(&textures, &looks).unwrap();
        assert_eq!(cover.tint(game_voxel::BlockId(1)), Some([1.0; 3]));
        assert_eq!(cover.sprite().layer, layer);

        let mut clear = new(vec![texture("grass_top", 255)]);
        clear.add_sprite(texture("short_grass", 0)).unwrap();
        assert!(cover_looks(&clear, &looks).is_err());
        let no_top = new(vec![texture("dirt", 255)]);
        assert!(
            cover_looks(&no_top, &looks)
                .unwrap_err()
                .contains("grass_top")
        );
    }
}
