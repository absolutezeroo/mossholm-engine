//! The terrain material: Bevy's `StandardMaterial` (its fog and alpha mode) extended with the
//! block texture array (ADR 0022) and the shared shading's [`ShadingLook`] (ADR 0044,
//! `crate::shading::lighting`). One instance shared by every chunk's opaque faces, so draws
//! batch, and one more, `AlphaMode::Mask`, shared by every chunk's cutout faces (ADR 0022
//! stage D, amendment of 2026-12-20: leaves), one more, `AlphaMode::Blend`, shared by every
//! chunk's translucent fluids (ADR 0047: [`translucent`]), and one more for the far view's tiles
//! (ADR 0046: [`TerrainExtension::far`], the `FAR_VIEW` shader def: the same vertex layout, so
//! the tiles share the chunks' GPU mesh buffers, plus a discard where full chunks are drawn).
//! No prepass and no shadow pass (ADR 0044: the base game casts no shadow and draws no
//! outline).
//! Windowed app only: a headless app meshes chunks without drawing them.

use bevy::{
    asset::embedded_asset,
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::{
        render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError},
        renderer::RenderDevice,
    },
    shader::ShaderRef,
};

use super::animation::TextureFrames;
use super::chunks::{Appearances, ChunkMaterial, CutoutMaterial, TranslucentMaterial};
use super::far::FarMaterial;
use super::far::mask::{DrawnMaskBuffer, drawn_mask_buffer};
use super::models::table::ModelCorners;
use super::moving::MovingTables;
use super::textures::BlockTextures;
use super::vertex::looks::{LIGHT_VERTEX, LOOKS_FIRST, LookNumbers};
use super::vertex::{
    BlockTints, TABLE_ENTRIES, TERRAIN_VERTEX, TERRAIN_VERTEX_LOCATION, tint_table,
};
use crate::shading::ShadingLook;
use crate::shading::frame_light::{FrameLightBuffer, frame_light_buffer};
use bevy::asset::AssetEventSystems;
use bevy::render::storage::ShaderBuffer;

/// `terrain.wesl`, embedded in the binary: shaders are engine code, not pack content (the
/// asset server's default source is the content folder).
const SHADER: &str = "embedded://game_client/terrain/terrain.wesl";

/// `block_uv.wesl`, imported by the terrain shader as `game_client::terrain::block_uv`.
const BLOCK_UV_SHADER: &str = "embedded://game_client/terrain/block_uv.wesl";

/// `vertex.wesl`, imported by the terrain shader as `game_client::terrain::vertex`: the
/// packed vertex's unpacking (ADR 0022 amendment of 2026-12-21).
const VERTEX_SHADER: &str = "embedded://game_client/terrain/vertex.wesl";

/// The binding of the tint table (`vertex::BlockTints`): `TerrainExtension::tints`'s, mirrored
/// by `terrain.wesl` (checked by a test).
#[cfg(test)]
const TINTS_BINDING: u32 = 112;

/// The shader def of the far variant (`terrain.wesl`'s `@if(FAR_VIEW)`), on the fragment
/// stage of the pipelines of a material whose [`TerrainExtension::far`] is set.
pub const FAR_VIEW_SHADER_DEF: &str = "FAR_VIEW";

/// The shader def of the triangles' heat map (`terrain.wesl`'s `@if(TRIANGLE_HEAT)`), on the
/// fragment stage of the pipelines of a material whose [`TerrainExtension::heat`] is set.
pub const TRIANGLE_HEAT_SHADER_DEF: &str = "TRIANGLE_HEAT";

/// The shader def of the lighter vertex (`terrain.wesl`'s `@if(LIGHT_VERTEX)`), on the vertex stage
/// of the pipelines of the meshes that have it (`vertex::looks`).
pub const LIGHT_VERTEX_SHADER_DEF: &str = "LIGHT_VERTEX";

/// The alpha below which a cutout texel is a hole (`AlphaMode::Mask`).
pub const CUTOUT_ALPHA_CUTOFF: f32 = 0.5;

/// Keeps `block_uv.wesl` and `vertex.wesl` loaded: they are only ever imported, never a
/// pipeline's own shader (as `shading::lighting` keeps its module).
#[derive(Resource, Debug)]
struct ShaderLibraries(
    #[expect(dead_code, reason = "held only to keep the shader libraries loaded")]
    [Handle<Shader>; 2],
);

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// The extension's bindings start at 100, after `StandardMaterial`'s (Bevy example).
/// Not `#[bindless]`: the one shared instance batches anyway, and a bindless array texture
/// would need the bindless indexing path in the shader.
///
/// Each storage buffer is bound for the one stage that reads it: a card may take no more than eight in
/// a stage (WebGPU's least), Bevy's own included, and a buffer counts where it is bound, read or not.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(TerrainKey)]
pub struct TerrainExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    /// At `shading::lighting::SHADING_LOOK_BINDING`, written by `shading::lighting::sync_materials`.
    #[uniform(110)]
    pub shading: ShadingLook,
    /// What the whole frame shares (the held light, the sky's), at
    /// `shading::frame_light::FRAME_LIGHT_BINDING`: written in place by
    /// `shading::frame_light::write_frame_light`, never through the material.
    #[storage(111, read_only, visibility(fragment))]
    pub frame_light: Handle<ShaderBuffer>,
    /// Every tint, by number, then every look of the lighter vertices (`vertex::BlockTints`, at
    /// [`TINTS_BINDING`]): written in place by `follow_tints` when the appearances change and by
    /// `follow_looks` when a mesh shows a new look, never through the material.
    #[storage(112, read_only, visibility(vertex))]
    pub tints: Handle<ShaderBuffer>,
    /// The far view's drawn mask (`terrain::far::mask`, at `DRAWN_MASK_BINDING`): read only by
    /// the far variant, bound by every terrain material so they share one layout; written in
    /// place by `far::mask`, never through the material.
    #[storage(113, read_only, visibility(fragment))]
    pub drawn_mask: Handle<ShaderBuffer>,
    /// The images each layer number shows now (`terrain::animation`, at `FRAMES_BINDING`):
    /// written in place by its clock, never through the material.
    #[storage(114, read_only, visibility(fragment))]
    pub frames: Handle<ShaderBuffer>,
    /// The boxes of the moving parts (ADR 0059, `terrain::moving::table`, at `BOXES_BINDING`):
    /// written in place when the looks change, never through the material. The vertex stage
    /// alone reads it, as the poses.
    #[storage(115, read_only, visibility(vertex))]
    pub moving_boxes: Handle<ShaderBuffer>,
    /// How each pose is held now (`terrain::moving::table`, at `POSES_BINDING`): written in place
    /// by `terrain::moving::play`, never through the material.
    #[storage(116, read_only, visibility(vertex))]
    pub moving_poses: Handle<ShaderBuffer>,
    /// The corners of the free models (ADR 0076, `terrain::models::table`, at `CORNERS_BINDING`):
    /// written in place when the looks change, never through the material.
    #[storage(117, read_only, visibility(vertex))]
    pub model_corners: Handle<ShaderBuffer>,
    /// The far view's variant (ADR 0046): the fragment discards where full chunks are drawn.
    /// Part of the pipeline key ([`TerrainKey`]): one more pipeline and batch, for the tiles.
    pub far: bool,
    /// Each chunk is coloured by how many triangles it draws, which its entities' `MeshTag` says
    /// (`debug::triangles`). A pipeline of its own: the land costs nothing more without it.
    pub heat: bool,
}

/// The array of the blocks' textures, for what else shows them; made by [`create_material`].
#[derive(Resource, Clone, Debug)]
pub struct BlockArray(pub Handle<Image>);

/// What specializes a terrain material's pipelines: the far variant or not, the heat map or not.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TerrainKey {
    pub far: bool,
    pub heat: bool,
}

impl From<&TerrainExtension> for TerrainKey {
    fn from(extension: &TerrainExtension) -> Self {
        Self {
            far: extension.far,
            heat: extension.heat,
        }
    }
}

impl MaterialExtension for TerrainExtension {
    /// The terrain's own vertex shader: it unpacks the packed vertex (ADR 0022 amendment of
    /// 2026-12-21), which Bevy's cannot read.
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// No depth or normal prepass (ADR 0044: no outline, no effect reads them).
    fn enable_prepass() -> bool {
        false
    }

    /// No shadow pass (ADR 0044: the base game casts no shadow).
    fn enable_shadows() -> bool {
        false
    }

    /// The vertex layout of the terrain's pipeline: the one packed attribute at
    /// [`TERRAIN_VERTEX_LOCATION`], the full one or the lighter one, as the mesh has. Bevy lays out
    /// only the attributes it knows (none of a chunk mesh's), so the layout is replaced whole. The
    /// lighter one's vertex stage gets [`LIGHT_VERTEX_SHADER_DEF`], the far variant's fragment stage
    /// [`FAR_VIEW_SHADER_DEF`].
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let ours = descriptor
            .vertex
            .shader
            .path()
            .is_some_and(|path| path.to_string() == SHADER);
        if !ours {
            return Ok(());
        }
        let light = layout.0.contains(LIGHT_VERTEX);
        let attribute = if light { LIGHT_VERTEX } else { TERRAIN_VERTEX };
        let packed = layout
            .0
            .get_layout(&[attribute.at_shader_location(TERRAIN_VERTEX_LOCATION)])?;
        descriptor.vertex.buffers = vec![packed];
        if light {
            let defs = &mut descriptor.vertex.shader_defs;
            defs.push(LIGHT_VERTEX_SHADER_DEF.into());
        }
        if let Some(fragment) = descriptor.fragment.as_mut() {
            let TerrainKey { far, heat } = key.bind_group_data;
            if far {
                fragment.shader_defs.push(FAR_VIEW_SHADER_DEF.into());
            }
            if heat {
                fragment.shader_defs.push(TRIANGLE_HEAT_SHADER_DEF.into());
            }
        }
        Ok(())
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "terrain.wesl");
    embedded_asset!(app, "block_uv.wesl");
    embedded_asset!(app, "vertex.wesl");
    let server = app.world().resource::<AssetServer>();
    let libraries = [server.load(BLOCK_UV_SHADER), server.load(VERTEX_SHADER)];
    let tints = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| buffers.add(ShaderBuffer::from(vec![0_u32; TABLE_ENTRIES])));
    if let Some(tints) = tints {
        // Without the table to read them in, every mesh keeps its full vertices.
        app.insert_resource(BlockTints(tints))
            .init_resource::<LookNumbers>();
    }
    app.insert_resource(ShaderLibraries(libraries))
        .add_plugins(MaterialPlugin::<TerrainMaterial>::default())
        .add_plugins((
            // After `MaterialPlugin`: it exchanges one of its systems.
            super::respecialize::plugin,
            super::animation::plugin,
            super::moving::view_plugin,
            super::models::table::view_plugin,
            super::ready::plugin,
        ))
        .add_systems(Startup, create_material)
        .add_systems(
            PostUpdate,
            // Uploaded this frame.
            (follow_tints, follow_looks)
                .chain()
                .before(AssetEventSystems),
        );
}

/// Writes every block's tint into the table when the appearances change (a new server's
/// registry): in place, the buffer's size never changing.
pub(crate) fn follow_tints(
    appearances: Option<Res<'_, Appearances>>,
    tints: Option<Res<'_, BlockTints>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
) {
    let (Some(appearances), Some(tints), Some(mut buffers)) = (appearances, tints, buffers) else {
        return;
    };
    if !appearances.is_changed() {
        return;
    }
    let table = tint_table(&appearances.0);
    if let Some(mut buffer) = buffers.get_mut(&tints.0)
        && let Some(entries) = buffer.cast_slice_mut::<u32>()
        && let Some(slots) = entries.get_mut(..table.len())
    {
        slots.copy_from_slice(&table);
    }
}

/// Writes the looks numbered since the last frame into the table, before the meshes that name them
/// are sent: these were shown in `Update`, and what they name was numbered before they were built.
/// In place, and nothing already written changes, so the meshes on the card keep theirs. The whole
/// buffer is sent (272 KiB), in the few frames that bring a look never shown before.
pub(crate) fn follow_looks(
    looks: Option<Res<'_, LookNumbers>>,
    tints: Option<Res<'_, BlockTints>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    mut written: Local<'_, usize>,
) {
    let (Some(looks), Some(tints), Some(mut buffers)) = (looks, tints, buffers) else {
        return;
    };
    if looks.count() == *written {
        return;
    }
    if let Some(mut buffer) = buffers.get_mut(&tints.0)
        && let Some(entries) = buffer.cast_slice_mut::<u32>()
        && let Some(table) = entries.get_mut(LOOKS_FIRST..)
    {
        *written = looks.write_since(*written, table);
    }
}

/// The translucent material of fluids (ADR 0047) and blocks (ADR 0022), from the terrain's:
/// blended, writing no depth (Bevy's `Transparent3d`), and drawn just behind an opaque face in
/// the same plane (a half block's side against the fluid beside it). Fronts alone, as the
/// terrain's: a face seen from both sides, a fluid's, comes from the mesher a second time wound
/// the other way (`ChunkMesh::split_buckets`), lit as its front (the shading reads the face's own
/// normal).
fn translucent(opaque: &TerrainMaterial) -> TerrainMaterial {
    let mut material = opaque.clone();
    material.base.alpha_mode = AlphaMode::Blend;
    material.base.depth_bias = -1.0;
    material
}

/// Gives the materials the [`BlockTextures`] that replaced the first ones (another content
/// folder), then removes the resource as [`create_material`] does.
pub(crate) fn upload_again(
    mut commands: Commands<'_, '_>,
    mut textures: ResMut<'_, BlockTextures>,
    device: Option<Res<'_, RenderDevice>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut materials: ResMut<'_, Assets<TerrainMaterial>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    (chunk, cutout, translucent, far): (
        Res<'_, ChunkMaterial>,
        Res<'_, CutoutMaterial>,
        Res<'_, TranslucentMaterial>,
        Res<'_, FarMaterial>,
    ),
) {
    let limit = device.map(|device| device.limits().max_texture_array_layers);
    if let Some(max) = limit
        && let Some(given_up) = textures.fit(max)
    {
        warn!("the block textures exceed this GPU's limit of {max} array layers: {given_up}");
    }
    let array = images.add(textures.to_image());
    let frames =
        buffers.map(|mut buffers| TextureFrames::new(textures.frame_table(), &mut buffers));
    for handle in [&chunk.0, &cutout.0, &translucent.0, &far.0] {
        if let Some(mut material) = materials.get_mut(handle) {
            material.extension.textures = array.clone();
            if let Some(frames) = &frames {
                material.extension.frames = frames.buffer.clone();
            }
        }
    }
    if let Some(frames) = frames {
        commands.insert_resource(frames);
    }
    commands.remove_resource::<BlockTextures>();
}

/// Uploads the texture array and creates the shared materials (opaque, cutout, translucent and
/// the far view's). The CPU copy of the textures
/// is dropped once uploaded (`RenderAssetUsages::RENDER_WORLD`) and the [`BlockTextures`]
/// resource removed: a startup system that reads it runs `.before(create_material)`.
pub fn create_material(
    mut commands: Commands<'_, '_>,
    mut textures: ResMut<'_, BlockTextures>,
    device: Option<Res<'_, RenderDevice>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut materials: ResMut<'_, Assets<TerrainMaterial>>,
    frame_light: Option<Res<'_, FrameLightBuffer>>,
    tints: Option<Res<'_, BlockTints>>,
    drawn_mask: Option<Res<'_, DrawnMaskBuffer>>,
    moving: Option<Res<'_, MovingTables>>,
    models: Option<Res<'_, ModelCorners>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
) {
    let layers = textures.layer_count();
    let limit = device.map(|device| device.limits().max_texture_array_layers);
    match limit {
        // Packs are capped at 256 layers (game_content::appearance::MAX_TEXTURE_LAYERS), which every wgpu
        // backend supports: this only fires on a device below the WebGPU minimum.
        Some(max) if layers > max => {
            error!("{layers} block texture layers exceed this GPU's limit of {max}");
        }
        Some(max) => info!("block textures: {layers} array layers (GPU limit {max})"),
        None => info!("block textures: {layers} array layers"),
    }
    // The frames, tiles and glows come on top, and depend on the GPU.
    let wanted = textures.image_count();
    if let Some(max) = limit
        && let Some(given_up) = textures.fit(max)
    {
        warn!(
            "the block textures' {wanted} images exceed this GPU's limit of {max} array layers: \
             {given_up}"
        );
    }
    let array = images.add(textures.to_image());
    commands.insert_resource(BlockArray(array.clone()));
    let frames =
        buffers.map(|mut buffers| TextureFrames::new(textures.frame_table(), &mut buffers));
    let [moving_boxes, moving_poses] = moving.map_or_else(
        || {
            error!("no tables of the moving parts: the terrain cannot be drawn");
            [Handle::default(), Handle::default()]
        },
        |moving| [moving.boxes.clone(), moving.poses.clone()],
    );
    let opaque = TerrainMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            reflectance: 0.1,
            ..default()
        },
        extension: TerrainExtension {
            textures: array,
            // `shading::lighting::sync_materials` writes the current look on the first frame.
            shading: ShadingLook::default(),
            frame_light: frame_light_buffer(frame_light.as_deref()),
            tints: tints.map_or_else(
                || {
                    error!("no block tint table: the terrain cannot be drawn");
                    Handle::default()
                },
                |tints| tints.0.clone(),
            ),
            drawn_mask: drawn_mask_buffer(drawn_mask.as_deref()),
            frames: frames.as_ref().map_or_else(
                || {
                    error!("no block texture frame table: the terrain cannot be drawn");
                    Handle::default()
                },
                |frames| frames.buffer.clone(),
            ),
            moving_boxes,
            moving_poses,
            model_corners: models.map_or_else(
                || {
                    error!("no table of the models' corners: the terrain cannot be drawn");
                    Handle::default()
                },
                |models| models.0.clone(),
            ),
            far: false,
            heat: false,
        },
    };
    let mut cutout = opaque.clone();
    cutout.base.alpha_mode = AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF);
    let translucent = translucent(&opaque);
    let mut far = opaque.clone();
    far.extension.far = true;
    commands.insert_resource(ChunkMaterial(materials.add(opaque)));
    commands.insert_resource(CutoutMaterial(materials.add(cutout)));
    commands.insert_resource(TranslucentMaterial(materials.add(translucent)));
    commands.insert_resource(FarMaterial(materials.add(far)));
    if let Some(frames) = frames {
        commands.insert_resource(frames);
    }
    commands.remove_resource::<BlockTextures>();
}

/// Shader errors only show at runtime (no WGSL validator among the dependencies), so these
/// tests check what the shader shares with `game_voxel` as text.
#[cfg(test)]
mod tests {
    use game_voxel::{
        BlockPos,
        appearance::{FaceFlags, random_quarter_turns},
        mesher::SeenBottom,
    };

    use super::{BLOCK_UV_SHADER, TINTS_BINDING, VERTEX_SHADER};

    /// The terrain shader with the module it imports (`block_uv.wesl`): what its tests read.
    const SOURCE: &str = concat!(include_str!("terrain.wesl"), include_str!("block_uv.wesl"));

    /// The main pass turns textures through the shared function, imported by its embedded
    /// path; the terrain has no prepass or shadow pass of its own (ADR 0044).
    #[test]
    fn the_terrain_shades_with_the_shared_modules() {
        assert!(
            SOURCE.contains("face_turns(still.place, still.normal, in_block, flags)"),
            "the main pass turns through the shared function"
        );
        assert_eq!(
            BLOCK_UV_SHADER
                .strip_prefix("embedded://")
                .and_then(|path| path.strip_suffix(".wesl"))
                .map(|path| path.replace('/', "::")),
            Some("game_client::terrain::block_uv".to_owned())
        );
        use bevy::pbr::MaterialExtension;
        assert!(!super::TerrainExtension::enable_prepass());
        assert!(!super::TerrainExtension::enable_shadows());
    }

    /// What is translucent (ADR 0022, ADR 0047) is the terrain blended, its fronts alone, behind
    /// an opaque face in the same plane; the textures and the shading are the same.
    #[test]
    fn the_translucent_material_blends_fronts() {
        use bevy::prelude::{AlphaMode, Handle};
        let opaque = super::TerrainMaterial {
            base: super::StandardMaterial::default(),
            extension: super::TerrainExtension {
                textures: Handle::default(),
                shading: crate::shading::ShadingLook::default(),
                frame_light: Handle::default(),
                tints: Handle::default(),
                drawn_mask: Handle::default(),
                frames: Handle::default(),
                moving_boxes: Handle::default(),
                moving_poses: Handle::default(),
                model_corners: Handle::default(),
                far: false,
                heat: false,
            },
        };
        let blended = super::translucent(&opaque);
        assert_eq!(blended.base.alpha_mode, AlphaMode::Blend);
        assert!(
            blended.base.cull_mode.is_some(),
            "its back faces are culled"
        );
        assert_eq!(blended.base.cull_mode, opaque.base.cull_mode);
        assert!(!blended.base.double_sided && blended.base.depth_bias < 0.0);
        assert_eq!(blended.extension.textures, opaque.extension.textures);
        assert!(!blended.extension.far);
    }

    /// The far variant (ADR 0046) is a key of the terrain material, not another material type:
    /// the same layout and bindings, its own pipeline through the `FAR_VIEW` shader def, which
    /// the shader reads to discard where full chunks are drawn, after the derivatives (which
    /// need uniform control flow).
    #[test]
    fn the_far_variant_is_a_pipeline_key_and_a_shader_def() {
        use super::{FAR_VIEW_SHADER_DEF, TerrainExtension, TerrainKey};
        use bevy::prelude::Handle;

        let extension = |far| TerrainExtension {
            textures: Handle::default(),
            shading: crate::shading::ShadingLook::default(),
            frame_light: Handle::default(),
            tints: Handle::default(),
            drawn_mask: Handle::default(),
            frames: Handle::default(),
            moving_boxes: Handle::default(),
            moving_poses: Handle::default(),
            model_corners: Handle::default(),
            far,
            heat: false,
        };
        assert_eq!(
            TerrainKey::from(&extension(true)),
            TerrainKey {
                far: true,
                heat: false
            }
        );
        assert_eq!(
            TerrainKey::from(&extension(false)),
            TerrainKey {
                far: false,
                heat: false
            }
        );
        let source = SOURCE.replace("\r\n", "\n");
        let guarded = format!(
            "@if({FAR_VIEW_SHADER_DEF})\n    if (drawn_by_chunks(in.world_position.xyz, in.world_normal)) {{\n        discard;\n    }}"
        );
        let discard = source.find(&guarded).expect("the far variant's discard");
        let derivatives = source
            .find("let ddy = flow_turn(dpdy(varyings.uv), flags);")
            .expect("the derivatives");
        assert!(
            derivatives < discard,
            "the discard comes after the derivatives"
        );
        assert_eq!(
            source.matches("discard;").count(),
            1,
            "only the far variant discards"
        );
    }

    #[test]
    fn shader_flags_are_the_face_flags() {
        for (name, flag) in [
            ("FLAG_TINTED", FaceFlags::TINTED),
            ("FLAG_RANDOM_ROTATION", FaceFlags::RANDOM_ROTATION),
            ("FLAG_SEEN_THROUGH", FaceFlags::SEEN_THROUGH),
            ("FLAG_OVERLAY", FaceFlags::OVERLAY),
            ("FLAG_FLOWING", FaceFlags::FLOWING),
        ] {
            let line = format!("const {name}: u32 = {}u;", flag.0);
            assert!(SOURCE.contains(&line), "terrain.wesl must declare `{line}`");
        }
        // The fixed quarter turns: bits 3 and 4 of the flags, read by a shift.
        let line = format!(
            "const FLAG_TURNS_SHIFT: u32 = {}u;",
            FaceFlags::QUARTER_TURNS_SHIFT
        );
        assert!(SOURCE.contains(&line), "terrain.wesl must declare `{line}`");
        let line = format!(
            "const FLAG_FLOW_FINE_SHIFT: u32 = {}u;",
            FaceFlags::FLOW_FINE_SHIFT
        );
        assert!(SOURCE.contains(&line), "terrain.wesl must declare `{line}`");
        // Bits above the turns would add whole turns there: harmless, the sum is taken mod 4.
        assert!(SOURCE.contains("(random + (flags >> FLAG_TURNS_SHIFT)) & 3u"));
    }

    /// The far variant reads what is seen through a fluid as the far mesher packs it.
    #[test]
    fn the_shader_reads_the_bottom_the_mesher_packs() {
        for (name, value) in [
            ("BOTTOM_TINT_SHIFT", SeenBottom::TINT_SHIFT.to_string()),
            ("BOTTOM_TINT_BITS", SeenBottom::TINT_BITS.to_string()),
            ("BOTTOM_SKY_SHIFT", SeenBottom::SKY_SHIFT.to_string()),
            ("BOTTOM_KNOWN", format!("{:#x}", SeenBottom::KNOWN)),
        ] {
            let line = format!("const {name}: u32 = {value}u;");
            assert!(SOURCE.contains(&line), "terrain.wesl must declare `{line}`");
        }
        // Every layer number fits, and a bottom is never the word of an unknown one.
        assert_eq!(SeenBottom::TINT_SHIFT, crate::terrain::vertex::NUMBER_BITS);
        let bottom = SeenBottom {
            layer: 0xabc,
            tint: [255, 0, 8],
            sky_light: 12,
        };
        let bits = u32::from_le_bytes(bottom.pack());
        assert_eq!(bits, 1 << 31 | 12 << 27 | (31 | 1 << 10) << 12 | 0xabc);
    }

    /// The packed vertex (ADR 0022 amendment of 2026-12-21): the vertex stage reads it at its
    /// location and unpacks it through `vertex.wesl`; the main pass takes each block's tint from
    /// the table at its binding and lights the surface with the vertex's AO and light.
    #[test]
    fn the_vertex_stage_unpacks_the_packed_vertex() {
        let input = format!(
            "@location({}) packed: vec3<u32>,",
            super::TERRAIN_VERTEX_LOCATION
        );
        assert!(SOURCE.contains(&input), "terrain.wesl lost `{input}`");
        assert!(
            SOURCE.contains("var data = unpack_vertex(packed);"),
            "terrain.wesl does not unpack the vertex"
        );
        let binding = format!("@binding({TINTS_BINDING})\nvar<storage, read> tints: array<u32>;");
        assert!(SOURCE.replace("\r\n", "\n").contains(&binding));
        for part in [
            "out.place = vec4<f32>(world_position, data.ao);",
            "look.tint = tints[data.tint];",
            "var light = varyings.light;",
            "shade_lit(pbr_input, varyings.place.w, light, shading_look, frame_light)",
        ] {
            assert!(SOURCE.contains(part), "terrain.wesl lost `{part}`");
        }
        assert_eq!(
            VERTEX_SHADER
                .strip_prefix("embedded://")
                .and_then(|path| path.strip_suffix(".wesl"))
                .map(|path| path.replace('/', "::")),
            Some("game_client::terrain::vertex".to_owned())
        );
    }

    #[test]
    fn shader_converts_the_srgb_tint() {
        for part in [
            "import bevy_render::color_operations::srgb_to_linear;",
            "srgb_to_linear(tint_srgb(face.tint))",
        ] {
            assert!(SOURCE.contains(part), "terrain.wesl lost `{part}`");
        }
    }

    /// The `pinned:` table above the shader's port of `random_quarter_turns` holds the values
    /// of the Rust reference (the same table as its pinned test in `game_voxel`).
    #[test]
    fn shader_hash_table_matches_the_rust_reference() {
        let pinned: Vec<&str> = SOURCE
            .lines()
            .filter_map(|line| line.trim().strip_prefix("// pinned: "))
            .collect();
        assert_eq!(pinned.len(), 14, "{pinned:?}");
        for line in pinned {
            let (position, turns) = line.split_once(" -> ").unwrap();
            let [x, y, z]: [i32; 3] = position
                .trim_matches(['(', ')'])
                .split(", ")
                .map(|c| c.parse::<i32>().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            assert_eq!(
                random_quarter_turns(BlockPos::new(x, y, z)),
                turns.parse::<u8>().unwrap(),
                "{line}"
            );
        }
    }

    /// The shader's `face_block` along the normal, mirrored here: the
    /// plane rounded to a sixteenth, a face looking +axis belonging to the block below its plane,
    /// one looking -axis to the block above. A slab's top at half height (an interior face)
    /// belongs to the slab's cell, where rounding the plane minus a whole block would go to the
    /// even neighbour half the time; boundary faces keep their block; far from the origin too.
    #[test]
    fn a_face_inside_its_cell_belongs_to_that_cell() {
        fn along(plane: f32, positive: bool) -> i32 {
            let plane = (plane * 16.0).round() / 16.0;
            (if positive {
                plane.ceil() - 1.0
            } else {
                plane.floor()
            }) as i32
        }
        for y in [-3, 0, 4, 5, 32_767 - 1] {
            let y_f = y as f32;
            assert_eq!(along(y_f + 0.5, true), y, "a bottom slab's top in cell {y}");
            assert_eq!(
                along(y_f + 0.5, false),
                y,
                "a top slab's bottom in cell {y}"
            );
            assert_eq!(along(y_f + 1.0, true), y, "a cube's top");
            assert_eq!(along(y_f, false), y, "a cube's bottom");
            assert_eq!(along(y_f + 1.0 / 16.0, true), y, "a thin plate's top");
            // A few f32 ulps off (the interpolated world position): the same block.
            assert_eq!(along(y_f + 0.5 + 0.002, true), y);
            assert_eq!(along(y_f + 1.0 - 0.002, true), y);
        }
        for part in [
            "let plane = round(world * 16.0) / 16.0;",
            "let along = select(floor(plane), ceil(plane) - vec3<f32>(1.0), n > zero);",
            "return select(in_plane, vec3<i32>(along), n != zero);",
        ] {
            assert!(SOURCE.contains(part), "terrain.wesl lost `{part}`");
        }
    }

    /// The port uses the reference's constants and shifts (`game_voxel/src/appearance.rs`).
    #[test]
    fn shader_hash_uses_the_reference_constants() {
        for part in [
            "p.x * 0x9e3779b1u",
            "p.y * 0x85ebca77u",
            "p.z * 0xc2b2ae3du",
            "h *= 0x85ebca6bu;",
            "h *= 0xc2b2ae35u;",
            "h ^= h >> 16u;",
            "h ^= h >> 13u;",
            "return block_hash(block) >> 30u;",
            "bitcast<vec3<u32>>(block)",
        ] {
            assert!(SOURCE.contains(part), "terrain.wesl lost `{part}`");
        }
    }
}
