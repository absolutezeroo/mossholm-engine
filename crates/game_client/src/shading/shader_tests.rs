//! Every shader of the client compiled as the game compiles it, without a graphics card: the
//! whole client on `wgpu`'s noop device, with one thing drawn per material. The pipelines are
//! Bevy's own, so the imports, the shader definitions, the vertex layouts and the bindings are the
//! game's, and `naga` checks each shader against them. What a driver makes of it and how it looks
//! still need a card (`terrain::gpu_tests`).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use bevy::camera::RenderTarget;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::error_handler::RenderErrorHandler;
use bevy::render::render_resource::{
    CachedPipelineState, PipelineCache, PipelineDescriptor, TextureFormat,
};
use bevy::render::settings::{WgpuFeatures, WgpuLimits};
use bevy::shader::{Shader, ShaderCacheError, ShaderDefVal};
use game_content::appearance::MAX_TEXTURE_LAYERS;
use game_voxel::Face;

use crate::character::material::{CharacterExtension, CharacterMaterial};
use crate::debug_options::DebugAction;
use crate::debug_options::shown::Entry;
use crate::net::players::Character;
use crate::shading::ShadingLook;
use crate::shading::frame_light::{FrameLightBuffer, frame_light_buffer};
use crate::shading::particles::ParticleDrawing;
use crate::shading::sky::clouds::CloudsMaterial;
use crate::shading::sky::falling::{self, FallsMaterial, Strip};
use crate::terrain::chunks::{ChunkMaterial, CutoutMaterial, TranslucentMaterial};
use crate::terrain::far::FarMaterial;
use crate::terrain::material::{
    FAR_VIEW_SHADER_DEF, LIGHT_VERTEX_SHADER_DEF, TRIANGLE_HEAT_SHADER_DEF, TerrainMaterial,
};
use crate::terrain::vertex::{TERRAIN_VERTEX, TerrainVertex};
use crate::test_app::{noop_renderer, whole_client};
use crate::video_options::{AntiAliasing, VideoSettings};

/// The top face of a block, in the terrain's packed layout.
fn terrain_face() -> Mesh {
    let corners = [(0, 0), (0, 16), (16, 16), (16, 0)].map(|(x, z)| {
        let vertex = TerrainVertex {
            sixteenths: [x, 16, z],
            face: Face::PosY,
            ao: 3,
            flags: 0,
            layer: 0,
            tint: 0,
            light: [0, 0, 0, 255],
        };
        vertex.pack()
    });
    let corners = VertexAttributeValues::Uint32x3(corners.to_vec());
    Mesh::new(PrimitiveTopology::TriangleList, default())
        .with_inserted_attribute(TERRAIN_VERTEX, corners)
        .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

/// Puts in the scene one thing per material of ours: the terrain's four buckets, an item in a
/// hand, a player (whose model loads from the pack), and the debug graphs.
fn draw_everything(app: &mut App) {
    let world = app.world_mut();
    let image = Image::new_target_texture(64, 64, TextureFormat::Bgra8UnormSrgb, None);
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let camera = world
        .query_filtered::<Entity, With<Camera3d>>()
        .single(world)
        .unwrap();
    world.entity_mut(camera).insert((
        RenderTarget::Image(target.into()),
        bevy::ui::IsDefaultUiCamera,
    ));

    let terrain = [
        world.resource::<ChunkMaterial>().0.clone(),
        world.resource::<CutoutMaterial>().0.clone(),
        world.resource::<TranslucentMaterial>().0.clone(),
        world.resource::<FarMaterial>().0.clone(),
    ];
    let face = world.resource_mut::<Assets<Mesh>>().add(terrain_face());
    let mut materials = world.resource_mut::<Assets<TerrainMaterial>>();
    let mut heat = materials.get(&terrain[0]).unwrap().clone();
    heat.extension.heat = true;
    let heat = materials.add(heat);
    for material in terrain.into_iter().chain([heat]) {
        // The packed vertices give Bevy no bounds to cull by.
        world.spawn((
            Mesh3d(face.clone()),
            MeshMaterial3d(material),
            NoFrustumCulling,
        ));
    }

    let frame_light = frame_light_buffer(world.get_resource::<FrameLightBuffer>());
    let item = world
        .resource_mut::<Assets<CharacterMaterial>>()
        .add(CharacterMaterial {
            base: StandardMaterial::default(),
            extension: CharacterExtension {
                shading: ShadingLook::default(),
                frame_light,
            },
        });
    let cube = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::default().mesh().build());
    world.spawn((Mesh3d(cube.clone()), MeshMaterial3d(item), NoFrustumCulling));
    // No session, so no sky of a pack: a cloud of its own.
    let clouds = world.resource::<CloudsMaterial>().0.clone();
    world.spawn((Mesh3d(cube), MeshMaterial3d(clouds), NoFrustumCulling));
    // Nor anything that falls: a strip of its own.
    let strip = Strip {
        foot: Vec3::ZERO,
        height: 1.0,
        across: Vec2::X,
        lean: Vec2::ZERO,
        kind: 0,
        picture: Vec2::ZERO,
        phase: 0.0,
    };
    let strip = falling::mesh(&[strip], &[], 4.0).unwrap();
    let strip = world.resource_mut::<Assets<Mesh>>().add(strip);
    let falls = world.resource::<FallsMaterial>().0.clone();
    world.spawn((Mesh3d(strip), MeshMaterial3d(falls), NoFrustumCulling));
    // Particles are hidden while there are none: something seen, of each kind.
    let square = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::default().mesh().build());
    for material in world.resource::<ParticleDrawing>().materials.clone() {
        world.spawn((
            Mesh3d(square.clone()),
            MeshMaterial3d(material),
            NoFrustumCulling,
        ));
    }

    world.spawn((Character, Transform::default(), Visibility::default()));
    world.write_message(DebugAction::Toggle(Entry::FrameGraph));
}

/// The shader defs that make a variant of a shader: each one has code no other pipeline compiles.
/// The lighter vertices' is drawn by the client itself (`terrain::ready`).
const VARIANTS: [&str; 3] = [
    FAR_VIEW_SHADER_DEF,
    TRIANGLE_HEAT_SHADER_DEF,
    LIGHT_VERTEX_SHADER_DEF,
];

/// A shader a pipeline uses: its path, and which variant it is, if any.
type Used = (String, Option<&'static str>);

/// The pipelines asked for so far: those of ours that are ready, what is not ready yet, and the
/// errors.
#[derive(Default)]
struct Pipelines {
    ready: BTreeSet<Used>,
    waiting: Vec<String>,
    errors: Vec<String>,
}

/// `anti_aliasing` off, a pipeline drawing with several samples a pixel is not counted as ready:
/// it is the one of before the setting changed.
fn pipelines(app: &App, anti_aliasing: AntiAliasing) -> Pipelines {
    let mut found = Pipelines::default();
    let cache = app.sub_app(RenderApp).world().resource::<PipelineCache>();
    for pipeline in cache.pipelines() {
        let used = match &pipeline.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(render) => {
                let fragment = render.fragment.as_ref();
                let vertex = used(&render.vertex.shader, &render.vertex.shader_defs);
                let fragment = fragment.and_then(|stage| used(&stage.shader, &stage.shader_defs));
                [vertex, fragment]
            }
            PipelineDescriptor::ComputePipelineDescriptor(compute) => {
                [used(&compute.shader, &compute.shader_defs), None]
            }
            PipelineDescriptor::MeshPipelineDescriptor(_) => [None, None],
        };
        let of_before = anti_aliasing == AntiAliasing::Off
            && matches!(&pipeline.descriptor, PipelineDescriptor::RenderPipelineDescriptor(render)
                if render.multisample.count != 1);
        match &pipeline.state {
            CachedPipelineState::Ok(_) if of_before => {}
            CachedPipelineState::Ok(_) => found.ready.extend(used.into_iter().flatten()),
            // Bevy tries again: a shader or one of its imports still loads.
            state @ (CachedPipelineState::Err(
                ShaderCacheError::ShaderNotLoaded(_)
                | ShaderCacheError::ShaderImportNotYetAvailable,
            )
            | CachedPipelineState::Queued
            | CachedPipelineState::Creating(_)) => {
                found.waiting.push(format!("{used:?}: {state:?}"));
            }
            CachedPipelineState::Err(error) => found.errors.push(format!("{used:?}: {error}")),
        }
    }
    found
}

fn used(shader: &Handle<Shader>, defs: &[ShaderDefVal]) -> Option<Used> {
    let path = shader.path()?.to_string();
    let path = path.strip_prefix("embedded://game_client/")?.to_owned();
    let variant = VARIANTS
        .into_iter()
        .find(|&variant| defs.contains(&variant.into()));
    Some((path, variant))
}

/// The shaders of `folder` a pipeline can name (they have an entry point; the others are imported
/// by those), relative to the crate's `src`.
fn entry_shaders(folder: &Path, root: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entry_shaders(&path, root, found);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "wesl")
        {
            let source = fs::read_to_string(&path).unwrap();
            if ["@vertex", "@fragment", "@compute"].iter().any(|stage| {
                source
                    .lines()
                    .any(|line| line.trim_start().starts_with(stage))
            }) {
                let path = path.strip_prefix(root).unwrap().to_string_lossy();
                found.insert(path.replace('\\', "/"));
            }
        }
    }
}

/// Runs the client on a device offering `features` within `limits` until every shader of ours has
/// a pipeline, with anti-aliasing then without: the setting changes in the running game.
fn every_shader_compiles(features: WgpuFeatures, limits: WgpuLimits) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut expected = BTreeSet::new();
    entry_shaders(&src, &src, &mut expected);
    assert!(expected.contains("terrain/terrain.wesl"), "{expected:?}");
    let mut expected: BTreeSet<Used> = expected.into_iter().map(|path| (path, None)).collect();
    for variant in VARIANTS {
        expected.insert(("terrain/terrain.wesl".to_owned(), Some(variant)));
    }

    let mut app = whole_client(noop_renderer(features, limits));
    // Bevy stops drawing on an error, and this test would wait for nothing.
    app.insert_resource(RenderErrorHandler(|error, _, _| {
        panic!("{:?}: {}", error.ty, error.description)
    }));
    app.update();
    draw_everything(&mut app);
    for anti_aliasing in [AntiAliasing::Samples4, AntiAliasing::Off] {
        let mut video = app.world_mut().resource_mut::<VideoSettings>();
        video.anti_aliasing = anti_aliasing;
        wait_for_pipelines(&mut app, anti_aliasing, &expected);
    }
}

fn wait_for_pipelines(app: &mut App, anti_aliasing: AntiAliasing, expected: &BTreeSet<Used>) {
    // The shaders and the player's model load on other threads.
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        app.update();
        let found = pipelines(app, anti_aliasing);
        assert!(found.errors.is_empty(), "{:#?}", found.errors);
        if found.waiting.is_empty() && expected.is_subset(&found.ready) {
            // `wgpu` gives a pipeline it refused as if it were ready, and Bevy tells the error in a
            // later update (`RenderErrorHandler`): returning at once would miss it.
            for _ in 0..5 {
                app.update();
            }
            return;
        }
        let missing: Vec<&Used> = expected.difference(&found.ready).collect();
        assert!(
            Instant::now() < limit,
            "no pipeline for {missing:?} (path, variant), anti-aliasing {anti_aliasing:?}: a new \
             shader needs something drawn with it in `draw_everything`. Still waiting: {:#?}",
            found.waiting
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What every card the game is for takes (ADR 0022), and the packs may fill: `wgpu`'s own default is
/// the least of any device, 256, where the array of the blocks' pictures cannot be made.
fn layers_of_a_card() -> u32 {
    u32::try_from(MAX_TEXTURE_LAYERS).unwrap()
}

/// Failed to exist before: a broken shader passed every check and showed only in the game.
#[test]
fn every_shader_compiles_on_a_card_with_every_feature() {
    // The adapter's own list of formats: the noop backend's is empty, no texture could be made.
    let left_out = WgpuFeatures::all_experimental_mask()
        | WgpuFeatures::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    // What cards of today give past WebGPU's least, where Bevy looks at it: materials in arrays,
    // occlusion culling.
    let limits = WgpuLimits {
        max_texture_array_layers: layers_of_a_card(),
        max_bind_groups: 8,
        max_sampled_textures_per_shader_stage: 1_000_000,
        max_samplers_per_shader_stage: 1_000_000,
        max_storage_buffers_per_shader_stage: 1_000_000,
        max_storage_textures_per_shader_stage: 1_000_000,
        max_binding_array_elements_per_shader_stage: 500_000,
        max_binding_array_sampler_elements_per_shader_stage: 1000,
        max_immediate_size: 128,
        ..default()
    };
    every_shader_compiles(WgpuFeatures::all() - left_out, limits);
}

/// Bevy writes other bindings and draws another way on a card without the optional features.
#[test]
fn every_shader_compiles_on_a_card_with_no_optional_feature() {
    let limits = WgpuLimits {
        max_texture_array_layers: layers_of_a_card(),
        ..default()
    };
    every_shader_compiles(WgpuFeatures::empty(), limits);
}
