//! Running fluids drawn for real (ADR 0047), into an image, without a window: whether a
//! shader compiles, and which way a texture turns, show only on a GPU. Ignored by default;
//! after touching a terrain shader or the packed vertex:
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache, TextureFormat};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{RenderApp, RenderPlugin};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use game_content::test_support::{game_looks, shipped_registry};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, Face,
    appearance::{BlockAppearances, FaceFlags},
    mesher::{Neighbourhood, PaddedChunk, mesh_greedy},
};

use super::chunks::{Appearances, ChunkMaterial, TranslucentMaterial, to_bevy_mesh};
use super::vertex::{TERRAIN_VERTEX, TerrainVertex};
use crate::block_textures::TEXTURE_SIZE;

const SIDE: u32 = TEXTURE_SIZE;

/// An app that draws the terrain's materials into images, with the shipped looks.
pub(super) fn app(appearances: BlockAppearances) -> App {
    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let textures = crate::content::load_block_textures(content).unwrap();
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>(),
    )
    .insert_resource(textures)
    .insert_resource(Appearances(Arc::new(appearances)))
    .init_resource::<crate::shading::ShadingSettings>()
    .init_resource::<game_sim::Bodies>()
    .insert_resource(super::far::mask::DrawnMask::new(1))
    .add_plugins((
        crate::shading::frame_light::plugin,
        crate::shading::sky::triangle::plugin,
        crate::shading::lighting::plugin,
        super::far::mask::view_plugin,
        super::material::plugin,
    ));
    app.finish();
    app.cleanup();
    app.update();
    app
}

/// What `camera` sees once the pipelines are made, RGBA8 rows from the top, also saved as
/// `mossholm_gpu_tests/<name>.png` in the temporary folder, to look at.
pub(super) fn picture(
    app: &mut App,
    name: &str,
    size: UVec2,
    camera: (Projection, Transform),
) -> Vec<u8> {
    picture_with(app, name, size, camera, ())
}

/// [`picture`] by a camera that also has `more`, in place of what it has of the same type.
pub(super) fn picture_with(
    app: &mut App,
    name: &str,
    size: UVec2,
    camera: (Projection, Transform),
    more: impl Bundle,
) -> Vec<u8> {
    let image = Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.world_mut()
        .spawn((
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            bevy::core_pipeline::tonemapping::Tonemapping::None,
            camera,
        ))
        .insert(more);
    let shot = |app: &mut App| {
        let taken = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&taken);
        app.world_mut()
            .spawn(Screenshot::image(target.clone()))
            .observe(move |shot: On<'_, '_, ScreenshotCaptured>| {
                *slot.lock().unwrap() = shot.image.clone().try_into_dynamic().ok();
            });
        for _ in 0..200 {
            app.update();
            if let Some(image) = taken.lock().unwrap().take() {
                return image.into_rgba8().into_raw();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no picture");
    };
    // The shaders load on other threads: until something shows over the empty background.
    let shown = (0..100).any(|_| {
        for _ in 0..5 {
            app.update();
            std::thread::sleep(Duration::from_millis(10));
        }
        let picture = shot(app);
        let texels = picture.as_chunks::<4>().0;
        texels.iter().any(|texel| texel != &texels[0])
    });
    let broken: Vec<String> = app
        .sub_app(RenderApp)
        .world()
        .resource::<PipelineCache>()
        .pipelines()
        .filter_map(|pipeline| match &pipeline.state {
            CachedPipelineState::Err(error) => Some(error.to_string()),
            _ => None,
        })
        .collect();
    assert!(broken.is_empty(), "shader errors: {broken:#?}");
    assert!(shown, "the terrain never shows: see the log above");
    let picture = shot(app);
    let folder = std::env::temp_dir().join("mossholm_gpu_tests");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{name}.png"));
    image::save_buffer(path, &picture, size.x, size.y, image::ColorType::Rgba8).unwrap();
    picture
}

pub(super) fn looks(registry: &BlockRegistry) -> BlockAppearances {
    game_content::appearance::load_appearances(&[game_looks()], registry)
        .unwrap()
        .blocks
}

/// A texture painted running down the image runs towards +Z in direction 0, and a quarter of
/// a turn further each four directions: -X, -Z, +X.
#[test]
#[ignore = "needs a GPU"]
fn a_flow_texture_runs_where_the_flow_goes() {
    let registry = shipped_registry();
    let looks = looks(&registry);
    let name = "mossholm_survival:lava";
    let lava = registry
        .ids()
        .find(|&id| {
            registry.fluid(id).is_some() && registry.name(id).is_some_and(|n| n.starts_with(name))
        })
        .unwrap();
    let layer = looks.fluid(lava).flow.unwrap();
    let tint = looks.tint_number(lava);
    let mut app = app(looks);
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for x in 0..4_u16 {
        let first = vertices.len() as u32;
        for (dx, z) in [(0, 0), (0, 1), (1, 1), (1, 0)] {
            let vertex = TerrainVertex {
                sixteenths: [(x + dx) * 16, 16, z * 16],
                face: Face::PosY,
                ao: 3,
                flags: FaceFlags::default().with_flow(4 * x as u8).0,
                layer,
                tint,
                light: [0, 0, 0, 255],
            };
            vertices.push(vertex.pack());
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, default())
        .with_inserted_attribute(TERRAIN_VERTEX, VertexAttributeValues::Uint32x3(vertices))
        .with_inserted_indices(Indices::U32(indices));
    let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
    let material = app.world().resource::<ChunkMaterial>().0.clone();
    app.world_mut()
        .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    let middle = Vec3::new(2.0, 0.0, 0.5);
    let above = (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: 4.0,
                height: 1.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        // Seen from above, north (-Z) up: image right is +X, image down is +Z.
        Transform::from_translation(middle + Vec3::Y * 10.0).looking_at(middle, Vec3::NEG_Z),
    );
    let size = UVec2::new(4 * SIDE, SIDE);
    let picture = picture(&mut app, "flow_directions", size, above);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/mossholm_survival/assets/textures/blocks/lava_flow.png");
    // The strip plays (ADR 0022): one of its frames, the same in the four squares.
    let strip = image::open(path).unwrap().into_rgba8();
    let last = SIDE - 1;
    let mismatch = |frame: u32| {
        for (square, towards) in ["+Z", "-X", "-Z", "+X"].into_iter().enumerate() {
            for (row, column) in (0..SIDE).flat_map(|row| (0..SIDE).map(move |c| (row, c))) {
                let at = ((row * size.x + square as u32 * SIDE + column) * 4) as usize;
                // How far along the flow, and across it to the texture's right.
                let (along, across) = match towards {
                    "+Z" => (row, column),
                    "-X" => (last - column, row),
                    "-Z" => (last - row, last - column),
                    _ => (column, last - row),
                };
                let texel = strip.get_pixel(across, frame * SIDE + along).0;
                if (0..3).any(|c| texel[c].abs_diff(picture[at + c]) > 2) {
                    return Some(format!("{towards} at row {row}, column {column}"));
                }
            }
        }
        None
    };
    let mismatches: Vec<_> = (0..strip.height() / SIDE).map_while(mismatch).collect();
    assert!(
        (mismatches.len() as u32) < strip.height() / SIDE,
        "no frame of the strip runs the four ways: {mismatches:#?}"
    );
}

/// A picture to look at: a stream on a terrace falls over its edge and spreads below, beside a
/// lava pool. The test itself only checks that it draws.
#[test]
#[ignore = "needs a GPU"]
fn a_stream_falls_and_spreads() {
    let registry = shipped_registry();
    let looks = looks(&registry);
    let id = |name: &str| {
        let block = registry.type_of(&format!("mossholm_survival:{name}"));
        registry.default_state(block.unwrap()).unwrap()
    };
    let (stone, dirt) = (id("stone"), id("dirt"));
    let state = |name: &str, level: u8, falling: bool| -> BlockId {
        let source = id(name);
        registry
            .ids()
            .find(|&other| {
                registry.block_type(other) == registry.block_type(source)
                    && registry
                        .fluid(other)
                        .is_some_and(|fluid| (fluid.level, fluid.falling) == (level, falling))
            })
            .unwrap()
    };
    let water = |level, falling| state("water", level, falling);
    let cell = |p: BlockPos| -> (BlockId, BlockId) {
        let air = BlockId::AIR;
        let terrace = p.x < 12;
        match p.y {
            ..4 => return (dirt, air),
            4..7 if terrace => return (stone, air),
            _ => {}
        }
        if terrace {
            // A channel along +X at z = 12, from its source at x = 6.
            if p.y == 7 {
                return match (p.x, p.z) {
                    (6..12, 12) => (air, water((p.x - 6) as u8, false)),
                    (5, 12) | (5..12, 11 | 13) => (stone, air),
                    _ => (air, air),
                };
            }
            return (air, air);
        }
        // The fall, then what spreads around its foot.
        let away = (p.x - 12) + (p.z - 12).abs();
        match p.y {
            7 if (p.x, p.z) == (12, 12) => (air, water(6, false)),
            5..7 if (p.x, p.z) == (12, 12) => (air, water(0, true)),
            4 if away == 0 => (air, water(0, true)),
            4 if away < 8 => (air, water(away as u8, false)),
            4 if (17..22).contains(&p.x) && (20..24).contains(&p.z) => {
                (air, state("lava", ((p.x - 17) * 2).min(7) as u8, false))
            }
            _ => (air, air),
        }
    };
    let layer = |second: bool| {
        Neighbourhood::collect(ChunkPos::new(0, 0, 0), |chunk| {
            Some(ChunkStorage::from_fn(|local| {
                let (block, fluid) = cell(chunk.block(local));
                if second { fluid } else { block }
            }))
        })
    };
    let padded = PaddedChunk::from_neighbourhood(&layer(false).borrowed())
        .with_fluids(&layer(true).borrowed());
    let buckets = mesh_greedy(&padded, &registry, &looks).split_buckets(&registry, &looks);
    let meshes = [buckets.opaque, buckets.translucent].map(|mesh| to_bevy_mesh(mesh, &looks));
    let mut app = app(looks);
    let opaque = app.world().resource::<ChunkMaterial>().0.clone();
    let blended = app.world().resource::<TranslucentMaterial>().0.clone();
    for (mesh, material) in meshes.into_iter().zip([opaque, blended]) {
        let mesh = mesh.unwrap();
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        app.world_mut()
            .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    }
    let view = (
        Projection::default(),
        Transform::from_xyz(21.0, 12.5, 25.5).looking_at(Vec3::new(12.5, 4.5, 13.5), Vec3::Y),
    );
    picture(&mut app, "stream", UVec2::new(1280, 720), view);
}
