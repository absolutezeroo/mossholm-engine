//! The terrain material: Bevy's `StandardMaterial` (shadows, fog, and the reference PBR
//! lighting) extended with the block texture array (ADR 0022) and the shared toon lighting's
//! [`ToonLook`] (step P7, `crate::toon::lighting`). One instance shared by every chunk's
//! opaque faces, so draws batch, and one more, `AlphaMode::Mask`, shared by every chunk's
//! cutout faces (ADR 0022 stage D, amendment of 2026-12-20: leaves), with its own prepass
//! fragment (`terrain_prepass.wesl`) that discards the holes the main pass discards.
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

use super::chunks::{Appearances, ChunkMaterial, CutoutMaterial};
use super::textures::BlockTextures;
use super::vertex::{
    BlockTints, TERRAIN_VERTEX, TERRAIN_VERTEX_LOCATION, TINT_ENTRIES, tint_table,
};
use crate::toon::ToonLook;
use crate::toon::held_light::{HeldLightBuffer, held_light_buffer};
use bevy::render::storage::ShaderBuffer;

/// `terrain.wesl`, embedded in the binary: shaders are engine code, not pack content (the
/// asset server's default source is the content folder).
const SHADER: &str = "embedded://game_client/terrain/terrain.wesl";

/// `terrain_prepass.wesl`: the prepass and shadow fragment of both terrain materials.
const PREPASS_SHADER: &str = "embedded://game_client/terrain/terrain_prepass.wesl";

/// `block_uv.wesl`, imported by both terrain shaders as `game_client::terrain::block_uv`.
const BLOCK_UV_SHADER: &str = "embedded://game_client/terrain/block_uv.wesl";

/// `vertex.wesl`, imported by both terrain shaders as `game_client::terrain::vertex`: the
/// packed vertex's unpacking (ADR 0022 amendment of 2026-12-21).
const VERTEX_SHADER: &str = "embedded://game_client/terrain/vertex.wesl";

/// The binding of the tint table (`vertex::BlockTints`): `TerrainExtension::tints`'s, mirrored
/// by `terrain.wesl` (checked by a test).
#[cfg(test)]
const TINTS_BINDING: u32 = 112;

/// The alpha below which a cutout texel is a hole (`AlphaMode::Mask`), mirrored by
/// `terrain_prepass.wesl`'s `ALPHA_CUTOFF` (checked by a test).
pub const CUTOUT_ALPHA_CUTOFF: f32 = 0.5;

/// Keeps `block_uv.wesl` and `vertex.wesl` loaded: they are only ever imported, never a
/// pipeline's own shader (as `toon::lighting` keeps its module).
#[derive(Resource, Debug)]
struct ShaderLibraries(
    #[expect(dead_code, reason = "held only to keep the shader libraries loaded")]
    [Handle<Shader>; 2],
);

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// The extension's bindings start at 100, after `StandardMaterial`'s (Bevy example).
/// Not `#[bindless]`: the one shared instance batches anyway, and a bindless array texture
/// would need the bindless indexing path in the shader.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TerrainExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    /// At `toon::lighting::TOON_LOOK_BINDING`, written by `toon::lighting::sync_materials`.
    #[uniform(110)]
    pub toon: ToonLook,
    /// The local held light (ADR 0042 step L6), at `toon::held_light::HELD_LIGHT_BINDING`:
    /// written in place by `toon::held_light::follow_held_light`, never through the material.
    #[storage(111, read_only)]
    pub held_light: Handle<ShaderBuffer>,
    /// Every block id's tint (`vertex::BlockTints`, at [`TINTS_BINDING`]): written in place by
    /// `follow_tints` when the appearances change, never through the material.
    #[storage(112, read_only)]
    pub tints: Handle<ShaderBuffer>,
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

    /// The terrain's prepass and shadow vertex stage: it unpacks the packed vertex too.
    fn prepass_vertex_shader() -> ShaderRef {
        PREPASS_SHADER.into()
    }

    /// The terrain's prepass and shadow fragment (ADR 0022 stage D): Bevy's samples
    /// `StandardMaterial`'s base colour texture, not the block texture array.
    fn prepass_fragment_shader() -> ShaderRef {
        PREPASS_SHADER.into()
    }

    /// The vertex layout of every terrain pipeline (main pass, prepass, shadow pass): the one
    /// packed attribute at [`TERRAIN_VERTEX_LOCATION`]. Bevy lays out only the attributes it
    /// knows (none of a chunk mesh's), so the layout is replaced whole.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let ours = descriptor
            .vertex
            .shader
            .path()
            .is_some_and(|path| [SHADER, PREPASS_SHADER].contains(&path.to_string().as_str()));
        if !ours {
            return Ok(());
        }
        let packed = layout
            .0
            .get_layout(&[TERRAIN_VERTEX.at_shader_location(TERRAIN_VERTEX_LOCATION)])?;
        descriptor.vertex.buffers = vec![packed];
        Ok(())
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "terrain.wesl");
    embedded_asset!(app, "terrain_prepass.wesl");
    embedded_asset!(app, "block_uv.wesl");
    embedded_asset!(app, "vertex.wesl");
    let server = app.world().resource::<AssetServer>();
    let libraries = [server.load(BLOCK_UV_SHADER), server.load(VERTEX_SHADER)];
    let tints = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| buffers.add(ShaderBuffer::from(vec![0_u32; TINT_ENTRIES])));
    if let Some(tints) = tints {
        app.insert_resource(BlockTints(tints));
    }
    app.insert_resource(ShaderLibraries(libraries))
        .add_plugins(MaterialPlugin::<TerrainMaterial>::default())
        .add_systems(Startup, create_material)
        .add_systems(PostUpdate, follow_tints);
}

/// Writes every block's tint into the table when the appearances change (a new server's
/// registry, step N8-6): in place, the buffer's size never changing.
fn follow_tints(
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
        && let Some(slots) = buffer.cast_slice_mut::<u32>()
        && slots.len() == table.len()
    {
        slots.copy_from_slice(&table);
    }
}

/// Uploads the texture array and creates the shared materials (opaque and cutout). The CPU copy of the textures
/// is dropped once uploaded (`RenderAssetUsages::RENDER_WORLD`) and the [`BlockTextures`]
/// resource removed: a startup system that reads it runs `.before(create_material)`.
pub fn create_material(
    mut commands: Commands<'_, '_>,
    textures: Res<'_, BlockTextures>,
    device: Option<Res<'_, RenderDevice>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut materials: ResMut<'_, Assets<TerrainMaterial>>,
    held_light: Option<Res<'_, HeldLightBuffer>>,
    tints: Option<Res<'_, BlockTints>>,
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
    let opaque = TerrainMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            reflectance: 0.1,
            ..default()
        },
        extension: TerrainExtension {
            textures: array,
            // `toon::lighting::sync_materials` writes the current look on the first frame.
            toon: ToonLook::default(),
            held_light: held_light_buffer(held_light.as_deref()),
            tints: tints.map_or_else(
                || {
                    error!("no block tint table: the terrain cannot be drawn");
                    Handle::default()
                },
                |tints| tints.0.clone(),
            ),
        },
    };
    let mut cutout = opaque.clone();
    cutout.base.alpha_mode = AlphaMode::Mask(CUTOUT_ALPHA_CUTOFF);
    commands.insert_resource(ChunkMaterial(materials.add(opaque)));
    commands.insert_resource(CutoutMaterial(materials.add(cutout)));
    commands.remove_resource::<BlockTextures>();
}

/// Shader errors only show at runtime (no WGSL validator among the dependencies), so these
/// tests check what the shader shares with `game_voxel` as text.
#[cfg(test)]
mod tests {
    use game_voxel::{BlockPos, FaceFlags, random_quarter_turns};

    use super::{
        BLOCK_UV_SHADER, CUTOUT_ALPHA_CUTOFF, PREPASS_SHADER, TINTS_BINDING, VERTEX_SHADER,
    };

    /// The terrain shader with the module it imports (`block_uv.wesl`): what its tests read.
    const SOURCE: &str = concat!(include_str!("terrain.wesl"), include_str!("block_uv.wesl"));
    const PREPASS: &str = include_str!("terrain_prepass.wesl");

    /// ADR 0022 stage D: the prepass discards below the cutout material's own cutoff, turns
    /// the texture with the main pass's function, and marks cutout faces for no outline.
    #[test]
    fn the_prepass_cuts_the_holes_the_main_pass_cuts() {
        assert!(PREPASS.contains(&format!(
            "const ALPHA_CUTOFF: f32 = {CUTOUT_ALPHA_CUTOFF:?};"
        )));
        for part in [
            "import game_client::terrain::block_uv::{face_turns, turn};",
            "if alpha < ALPHA_CUTOFF {",
            "@if(MAY_DISCARD)\n    outlined = 0.0;",
            "@binding(100)\nvar block_textures: texture_2d_array<f32>;",
            "@binding(101)\nvar block_sampler: sampler;",
        ] {
            assert!(
                PREPASS.replace("\r\n", "\n").contains(part),
                "terrain_prepass.wesl lost `{part}`"
            );
        }
        assert!(
            SOURCE.contains("face_turns(in.world_position.xyz, in.world_normal, in_block, flags)"),
            "the main pass turns through the shared function"
        );
        assert_eq!(
            PREPASS_SHADER.strip_prefix("embedded://game_client/"),
            Some("terrain/terrain_prepass.wesl")
        );
        assert_eq!(
            BLOCK_UV_SHADER
                .strip_prefix("embedded://")
                .and_then(|path| path.strip_suffix(".wesl"))
                .map(|path| path.replace('/', "::")),
            Some("game_client::terrain::block_uv".to_owned())
        );
    }

    #[test]
    fn shader_flags_are_the_face_flags() {
        for (name, flag) in [
            ("FLAG_TINTED", FaceFlags::TINTED),
            ("FLAG_RANDOM_ROTATION", FaceFlags::RANDOM_ROTATION),
            ("FLAG_OVERLAY", FaceFlags::OVERLAY),
        ] {
            let line = format!("const {name}: u32 = {}u;", flag.0);
            assert!(SOURCE.contains(&line), "terrain.wesl must declare `{line}`");
        }
        // The fixed quarter turns (step B1-9): bits 3 and 4 of the flags, read by a shift.
        let line = format!(
            "const FLAG_TURNS_SHIFT: u32 = {}u;",
            FaceFlags::QUARTER_TURNS_SHIFT
        );
        assert!(SOURCE.contains(&line), "terrain.wesl must declare `{line}`");
        // Bits above the turns would add whole turns there: harmless, the sum is taken mod 4.
        assert!(SOURCE.contains("(random + (flags >> FLAG_TURNS_SHIFT)) & 3u"));
    }

    /// The packed vertex (ADR 0022 amendment of 2026-12-21): both vertex stages read it at its
    /// location and unpack it through `vertex.wesl`; the main pass takes each block's tint from
    /// the table at its binding and lights the surface with the vertex's AO and light.
    #[test]
    fn both_vertex_stages_unpack_the_packed_vertex() {
        let input = format!(
            "@location({}) packed: vec3<u32>,",
            super::TERRAIN_VERTEX_LOCATION
        );
        for (name, shader) in [("terrain.wesl", SOURCE), ("terrain_prepass.wesl", PREPASS)] {
            assert!(shader.contains(&input), "{name} lost `{input}`");
            assert!(
                shader.contains("let data = unpack_vertex(vertex.packed);"),
                "{name} does not unpack the vertex"
            );
        }
        let binding = format!("@binding({TINTS_BINDING})\nvar<storage, read> tints: array<u32>;");
        assert!(SOURCE.replace("\r\n", "\n").contains(&binding));
        for part in [
            "out.color = vec4<f32>(tint_srgb(tints[data.block]), data.ao);",
            "toon_shade_lit(pbr_input, varyings.color.a, varyings.light, toon_look, held_light)",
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
            "srgb_to_linear(varyings.color.rgb)",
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

    /// Step B3-4 (audit D06): the shader's `face_block` along the normal, mirrored here: the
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
            "return h >> 30u;",
            "bitcast<vec3<u32>>(block)",
        ] {
            assert!(SOURCE.contains(part), "terrain.wesl lost `{part}`");
        }
    }
}
