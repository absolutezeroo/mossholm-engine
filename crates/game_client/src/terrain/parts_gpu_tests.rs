//! The shipped blocks drawn by their parts (ADR 0059: switches) or by a free model (ADR 0076:
//! plants made of sheets), and the water under a ceiling, into pictures to look at, without a window. The tests themselves only
//! check that they draw. Ignored by default:
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use game_content::test_support::shipped_registry;
use game_voxel::{
    BlockId, BlockPos, ChunkPos, ChunkStorage,
    appearance::{BlockAppearances, MovingRender, Offset},
    mesher::{Neighbourhood, PaddedChunk, mesh_greedy},
};

use super::chunks::{ChunkMaterial, CutoutMaterial, TranslucentMaterial, bucket_mesh};
use super::fluid_gpu_tests::{app, looks, picture};
use super::models::ModelMesh;
use super::moving::passages::LiveParts;
use super::moving::quads::PartQuads;

/// Draws the chunk where `cell` names each block and fluid (`""`: none) as `view` sees it.
fn draw(name: &str, view: Transform, cell: impl Fn(BlockPos) -> (&'static str, &'static str)) {
    let looks = looks(&shipped_registry());
    draw_with(looks, name, view, cell);
}

/// [`draw`] with other looks of the shipped blocks.
fn draw_with(
    looks: BlockAppearances,
    name: &str,
    view: Transform,
    cell: impl Fn(BlockPos) -> (&'static str, &'static str),
) {
    let registry = shipped_registry();
    let id = |name: &str| -> BlockId {
        if name.is_empty() {
            return BlockId::AIR;
        }
        let name = format!("mossholm_survival:{name}");
        let state = registry.id_of(&name).or_else(|| {
            let block = registry.type_of(&name)?;
            registry.default_state(block)
        });
        state.unwrap_or_else(|| panic!("no block {name}"))
    };
    let layer = |second: bool| {
        Neighbourhood::collect(ChunkPos::new(0, 0, 0), |chunk| {
            Some(ChunkStorage::from_fn(|local| {
                let (block, fluid) = cell(chunk.block(local));
                id(if second { fluid } else { block })
            }))
        })
    };
    let padded = PaddedChunk::from_neighbourhood(&layer(false).borrowed())
        .with_fluids(&layer(true).borrowed());
    let buckets = mesh_greedy(&padded, &registry, &looks).split_buckets(&registry, &looks);
    let live = LiveParts::default();
    let meshes = [
        (buckets.opaque, MovingRender::Opaque),
        (buckets.cutout, MovingRender::Cutout),
        (buckets.translucent, MovingRender::Translucent),
    ]
    .map(|(mesh, render)| {
        let parts = PartQuads::new(&buckets.moving, render, &live, &looks);
        bucket_mesh(mesh, parts, &looks)
    });
    let [opaque, cutout, translucent] = meshes;
    let models = ModelMesh::new(&buckets.models, &looks).map(|models| models.mesh);
    let meshes = [opaque, cutout, translucent, models];
    let mut app = app(looks);
    let materials = [
        app.world().resource::<ChunkMaterial>().0.clone(),
        app.world().resource::<CutoutMaterial>().0.clone(),
        app.world().resource::<TranslucentMaterial>().0.clone(),
        app.world().resource::<CutoutMaterial>().0.clone(),
    ];
    for (mesh, material) in meshes.into_iter().zip(materials) {
        let Some(mesh) = mesh else {
            continue;
        };
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        app.world_mut()
            .spawn((Mesh3d(mesh), MeshMaterial3d(material), NoFrustumCulling));
    }
    picture(
        &mut app,
        name,
        UVec2::new(1280, 720),
        (Projection::default(), view),
    );
}

#[test]
#[ignore = "needs a GPU"]
fn plants_and_switches() {
    let back = [
        "tube_coral",
        "brain_coral",
        "bubble_coral",
        "fire_coral",
        "horn_coral",
        "cobweb",
    ];
    let front = [
        "tube_coral_fan",
        "horn_coral_fan",
        "seagrass",
        "tall_seagrass_lower",
        "kelp_plant",
        "fire_coral_fan",
    ];
    let wall = [
        "stone_button[facing=south,mount=behind,pressed=false]",
        "stone_button[facing=south,mount=behind,pressed=true]",
        "lever[facing=south,mount=behind,pressed=false]",
        "lever[facing=south,mount=behind,pressed=true]",
    ];
    let floor = [
        "stone_pressure_plate[pressed=false]",
        "stone_pressure_plate[pressed=true]",
    ];
    let every_other = |x: i32, row: &[&'static str]| {
        let x = usize::try_from(x - 2).ok()?;
        (x.is_multiple_of(2)).then(|| row.get(x / 2).copied())?
    };
    let view = Transform::from_xyz(8.0, 8.6, 14.5).looking_at(Vec3::new(8.0, 4.8, 5.0), Vec3::Y);
    draw("plants_and_switches", view, |p| {
        let block = match (p.y, p.z) {
            (..4, _) => Some("sand"),
            (4..7, 3) if (0..16).contains(&p.x) => Some("oak_planks"),
            (5, 4) => every_other(p.x, &wall),
            (4, 5) if p.x >= 11 => every_other(p.x - 9, &floor),
            (4, 7) => every_other(p.x, &back),
            (4, 9) => every_other(p.x, &front),
            (5, 9) if p.x == 8 => Some("tall_seagrass_upper"),
            (5, 9) if p.x == 10 => Some("kelp"),
            _ => None,
        };
        (block.unwrap_or_default(), "")
    });
}

/// The plants moved and turned by where they stand (`offset`), each otherwise: on the sand or a
/// little in it, never over it.
#[test]
#[ignore = "needs a GPU"]
fn plants_stand_by_their_position() {
    let registry = shipped_registry();
    let offset = Offset {
        sideways: 4,
        down: 2,
        up: 0,
        step: 1,
        rotate: true,
        column: false,
    };
    let offsets = registry.ids().map(|id| {
        let plant = registry.name(id).is_some_and(|name| name.contains("coral"));
        (plant && registry.collision(id).is_empty()).then_some(offset)
    });
    let looks = looks(&registry).with_offsets(offsets.collect());
    let view = Transform::from_xyz(8.0, 9.0, 15.0).looking_at(Vec3::new(8.0, 4.5, 7.0), Vec3::Y);
    draw_with(looks, "plants_stand_by_their_position", view, |p| {
        let block = match (p.y, p.z) {
            (..4, _) => "sand",
            (4, 4..=10) if (3..=13).contains(&p.x) && (p.x + p.z) % 2 == 0 => {
                if p.x < 8 {
                    "horn_coral_fan"
                } else {
                    "tube_coral"
                }
            }
            _ => "",
        };
        (block, "")
    });
}

/// The switches on a wall, on the floor and under a ceiling, as placed by someone looking north.
#[test]
#[ignore = "needs a GPU"]
fn switches_on_every_side() {
    let view = Transform::from_xyz(8.0, 6.0, 11.5).looking_at(Vec3::new(8.0, 6.0, 4.0), Vec3::Y);
    let switches = |x: i32, [out, pushed, up, down]: [&'static str; 4]| match x {
        5 => out,
        7 => pushed,
        9 => up,
        11 => down,
        _ => "",
    };
    draw("switches_on_every_side", view, |p| {
        let block = match (p.y, p.z) {
            (..4, _) => "sand",
            (4..8, 3) | (8, 3..8) => "oak_planks",
            (6, 4) => switches(
                p.x,
                [
                    "stone_button[facing=south,mount=behind,pressed=false]",
                    "stone_button[facing=south,mount=behind,pressed=true]",
                    "lever[facing=south,mount=behind,pressed=false]",
                    "lever[facing=south,mount=behind,pressed=true]",
                ],
            ),
            (4, 6) => switches(
                p.x,
                [
                    "stone_button[facing=north,mount=below,pressed=false]",
                    "stone_button[facing=north,mount=below,pressed=true]",
                    "lever[facing=north,mount=below,pressed=false]",
                    "lever[facing=north,mount=below,pressed=true]",
                ],
            ),
            (7, 6) => switches(
                p.x,
                [
                    "stone_button[facing=north,mount=above,pressed=false]",
                    "stone_button[facing=north,mount=above,pressed=true]",
                    "lever[facing=north,mount=above,pressed=false]",
                    "lever[facing=north,mount=above,pressed=true]",
                ],
            ),
            _ => "",
        };
        (block, "")
    });
}

/// A wide block of coral over a sea floor, seen from under water.
#[test]
#[ignore = "needs a GPU"]
fn water_under_a_ceiling() {
    let view = Transform::from_xyz(8.0, 5.2, 17.5).looking_at(Vec3::new(8.0, 6.6, 8.0), Vec3::Y);
    draw("water_under_a_ceiling", view, |p| {
        let inside = (5..12).contains(&p.x) && (5..12).contains(&p.z);
        match p.y {
            ..4 => ("sand", ""),
            4..7 if (p.x, p.z) == (8, 8) => ("brain_coral_block", ""),
            7..9 if inside => ("brain_coral_block", ""),
            4..14 => ("", "water"),
            _ => ("", ""),
        }
    });
}
