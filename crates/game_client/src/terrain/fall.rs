//! Structures falling (ADR 0045, forests stage X2): the client's animation of a collapse. The
//! server removes a structure's cells in one event (`WorldToClient::StructureCollapsed`, then
//! `BlocksChanged`); before applying the changes, `net::world_sync` copies the cells they take
//! away ([`StructureFell`]), and here those cells are meshed in a task with the terrain's mesher
//! (lit as the cell above the cut), then turned about the cut toward the side the server chose,
//! with the pull of a fall, then taken away. The world never waits for it: the cells are air on
//! the client as soon as the changes are applied, and leave the chunks' meshes as these are
//! rebuilt, off the frame too. No geometry travels and nothing collides: the fall is a picture.

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;
use std::time::Duration;

use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use game_sim::Blocks;
use game_voxel::{
    BlockAppearances, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, Cell, ChunkBuckets, ChunkMesh,
    ChunkPos, ChunkStorage, Face, FaceFlags, Light, LocalPos, MAX_LIGHT_LEVEL, Neighbourhood,
    PaddedChunk, mesh_greedy,
};

use super::chunks::{Appearances, ChunkMaterial, CutoutMaterial, to_bevy_mesh};
use super::light::TerrainLight;

/// The most cells one fall copies: a collapse's cap (4,096) and four owned cells per cell of
/// it, the server's bounds (more would be a server's mistake: the rest is removed unanimated).
pub const MAX_FALL_CELLS: usize = 4096 * 5;

/// A fall copies only the cells this far from its cut on each axis (a generated structure
/// reaches at most 32 sideways and 32 up: ADR 0015); farther ones are removed unanimated, so a
/// server's changes, scattered or not, never make the client mesh more than this box.
pub const FALL_REACH: i32 = 32;

/// The most 32³ boxes one fall meshes (the [`FALL_REACH`] box spans at most 27): the rest of
/// its cells are removed unanimated.
pub const MAX_FALL_BOXES: usize = 8;

/// The most falls whose meshing starts in one frame (each up to [`MAX_FALL_BOXES`] meshes, on the
/// threads the chunks' meshes share): more in one frame are removed unanimated.
pub const MAX_FALLS_PER_FRAME: usize = 2;

/// A structure fell: the cells its changes removed, as they were (stage X2).
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StructureFell {
    pub cut: BlockPos,
    pub toward: Face,
    pub seed: u32,
    pub cells: Vec<(BlockPos, Cell)>,
}

/// The fall's tunables (INV-22): `Default` is the code default, the `fall` section of
/// `client.ron` overrides it. Clamped where used.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct FallSettings {
    /// How long a structure takes to reach the ground, in milliseconds.
    pub fall_ms: u64,
    /// How long it lies there before it goes, in milliseconds.
    pub rest_ms: u64,
}

impl Default for FallSettings {
    /// About the time a tall structure takes to come down in games that animate it.
    fn default() -> Self {
        Self {
            fall_ms: 1600,
            rest_ms: 600,
        }
    }
}

/// What a fall turns about its cut (the parent of its pieces).
#[derive(Component, Debug)]
pub struct Falling {
    toward: Face,
    started: Duration,
}

/// The messages and settings, in every client (headless ones keep the copies to themselves).
pub fn plugin(app: &mut App) {
    app.add_message::<StructureFell>()
        .init_resource::<FallSettings>();
}

/// Drawing falls: the windowed client only (the materials exist there).
pub fn view_plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            (start_falls.run_if(resource_exists::<Blocks>), show_falls)
                .chain()
                .run_if(resource_exists::<ChunkMaterial>),
            animate_falls,
        )
            .chain()
            .in_set(crate::schedule::ClientSet::Scene)
            // Its own entities' transforms: a fixed order costs nothing.
            .after(crate::character::animate),
    );
}

/// One piece of a fall: a 32³ box of its cells, meshed, the box's lowest corner in the world.
pub struct FallPiece {
    pub origin: BlockPos,
    pub opaque: ChunkMesh,
    pub cutout: ChunkMesh,
}

/// The meshes of `cells` (each as it was), cut into 32³ boxes from their lowest corner, lit
/// everywhere by `light`, without random texture turns (the shader draws them from the world
/// position, which a moving piece changes every frame).
#[must_use]
pub fn fall_meshes(
    cells: &[(BlockPos, Cell)],
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    light: Light,
) -> Vec<FallPiece> {
    let Some(min) = cells
        .iter()
        .map(|&(pos, _)| pos)
        .reduce(|a, b| BlockPos::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)))
    else {
        return Vec::new();
    };
    let mut boxes: std::collections::BTreeMap<[i32; 3], Vec<(BlockPos, BlockId)>> =
        std::collections::BTreeMap::new();
    for &(pos, cell) in cells {
        let key = [
            (pos.x - min.x).div_euclid(CHUNK_SIZE),
            (pos.y - min.y).div_euclid(CHUNK_SIZE),
            (pos.z - min.z).div_euclid(CHUNK_SIZE),
        ];
        boxes.entry(key).or_default().push((pos, cell.first));
    }
    boxes
        .into_iter()
        .take(MAX_FALL_BOXES)
        .filter_map(|(key, blocks)| {
            let origin = BlockPos::new(
                min.x + key[0] * CHUNK_SIZE,
                min.y + key[1] * CHUNK_SIZE,
                min.z + key[2] * CHUNK_SIZE,
            );
            let at: std::collections::BTreeMap<(i32, i32, i32), BlockId> = blocks
                .into_iter()
                .map(|(pos, block)| {
                    (
                        (pos.x - origin.x, pos.y - origin.y, pos.z - origin.z),
                        block,
                    )
                })
                .collect();
            let storage = ChunkStorage::from_fn(|local: LocalPos| {
                let [x, y, z] = [local.x(), local.y(), local.z()].map(i32::from);
                at.get(&(x, y, z)).copied().unwrap_or(BlockId::AIR)
            });
            // The box alone, as the centre of an otherwise empty neighbourhood.
            let center = ChunkPos::new(0, 0, 0);
            let hood = Neighbourhood::collect(center, |pos| (pos == center).then_some(&storage));
            let padded = PaddedChunk::from_neighbourhood(&hood).with_light(center, |_| light);
            // No fluid falls with a structure: the box has no fluid layer.
            let ChunkBuckets {
                mut opaque,
                mut cutout,
                ..
            } = mesh_greedy(&padded, registry, appearances).split_buckets(registry, appearances);
            for mesh in [&mut opaque, &mut cutout] {
                for texture in &mut mesh.textures {
                    texture.flags = FaceFlags(texture.flags.0 & !FaceFlags::RANDOM_ROTATION.0);
                }
            }
            (!opaque.is_empty() || !cutout.is_empty()).then_some(FallPiece {
                origin,
                opaque,
                cutout,
            })
        })
        .collect()
}

/// The turn of a structure falling toward `toward` (a side), `progress` of the way down (0 to
/// 1): a quarter turn about the horizontal axis across that side, the angle growing as the
/// square of the time (a fall's pull). Upright for a vertical `toward`.
#[must_use]
pub fn fall_rotation(toward: Face, progress: f32) -> Quat {
    let [x, y, z] = toward.offset();
    let side = Vec3::new(x as f32, y as f32, z as f32);
    let axis = Vec3::Y.cross(side);
    if axis.length_squared() < 0.5 {
        return Quat::IDENTITY;
    }
    let progress = progress.clamp(0.0, 1.0);
    Quat::from_axis_angle(axis.normalize(), FRAC_PI_2 * progress * progress)
}

/// A fall whose pieces are being meshed, off the frame: nothing shows yet ([`show_falls`]).
#[derive(Component)]
struct FallMeshing {
    toward: Face,
    pieces: Task<Vec<MeshedPiece>>,
}

/// A [`FallPiece`] as the scene takes it.
struct MeshedPiece {
    origin: BlockPos,
    opaque: Option<Mesh>,
    cutout: Option<Mesh>,
}

/// Starts meshing each fall on the `AsyncComputeTaskPool`, under one entity at the bottom of its
/// cut.
fn start_falls(
    mut fell: MessageReader<'_, '_, StructureFell>,
    mut commands: Commands<'_, '_>,
    blocks: Res<'_, Blocks>,
    appearances: Res<'_, Appearances>,
    light: Res<'_, TerrainLight>,
    mut registry: Local<'_, Option<Arc<BlockRegistry>>>,
) {
    // Shared by the tasks; copied when the session installs it, never in a fall's frame.
    if blocks.is_changed() {
        *registry = None;
    }
    let registry = registry.get_or_insert_with(|| Arc::new(blocks.0.clone()));
    for fall in fell.read().take(MAX_FALLS_PER_FRAME) {
        // Lit as the cell above the cut: where the structure stood, under its own cover.
        let above = Face::PosY.neighbor(fall.cut);
        let lit = light.light(above).unwrap_or([0, 0, 0, MAX_LIGHT_LEVEL]);
        let (cells, registry) = (fall.cells.clone(), Arc::clone(registry));
        let looks = Arc::clone(&appearances.0);
        let pieces = AsyncComputeTaskPool::get().spawn(async move {
            fall_meshes(&cells, &registry, &looks, lit)
                .into_iter()
                .map(|piece| MeshedPiece {
                    origin: piece.origin,
                    opaque: to_bevy_mesh(piece.opaque, &looks),
                    cutout: to_bevy_mesh(piece.cutout, &looks),
                })
                .collect()
        });
        commands.spawn((
            FallMeshing {
                toward: fall.toward,
                pieces,
            },
            Transform::from_translation(pivot(fall.cut)),
            Visibility::default(),
            DespawnOnExit(crate::app_state::AppState::Session),
        ));
    }
}

/// What a fall turns about: the bottom of its cut, in the middle of the cell.
fn pivot(cut: BlockPos) -> Vec3 {
    Vec3::new(cut.x as f32 + 0.5, cut.y as f32, cut.z as f32 + 0.5)
}

/// Shows the pieces of the falls meshed since the last frame, turned by [`animate_falls`] from
/// now on: a fall starts when it is seen.
fn show_falls(
    mut falls: Query<'_, '_, (Entity, &mut FallMeshing, &Transform)>,
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    opaque_material: Res<'_, ChunkMaterial>,
    cutout_material: Option<Res<'_, CutoutMaterial>>,
    time: Res<'_, Time>,
) {
    for (parent, mut fall, at) in &mut falls {
        let Some(pieces) = check_ready(&mut fall.pieces) else {
            continue;
        };
        if pieces.is_empty() {
            commands.entity(parent).despawn();
            continue;
        }
        for piece in pieces {
            let origin = piece.origin;
            let offset =
                Vec3::new(origin.x as f32, origin.y as f32, origin.z as f32) - at.translation;
            let materials = [
                (piece.opaque, Some(&opaque_material.0)),
                (
                    piece.cutout,
                    cutout_material.as_ref().map(|material| &material.0),
                ),
            ];
            for (mesh, material) in materials {
                let (Some(mesh), Some(material)) = (mesh, material) else {
                    continue;
                };
                commands.spawn((
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(material.clone()),
                    Transform::from_translation(offset),
                    ChildOf(parent),
                ));
            }
        }
        commands
            .entity(parent)
            .remove::<FallMeshing>()
            .insert(Falling {
                toward: fall.toward,
                started: time.elapsed(),
            });
    }
}

/// Turns each fall by its time, then takes it away once it rested.
fn animate_falls(
    mut falls: Query<'_, '_, (Entity, &Falling, &mut Transform)>,
    mut commands: Commands<'_, '_>,
    settings: Res<'_, FallSettings>,
    time: Res<'_, Time>,
) {
    let fall = Duration::from_millis(settings.fall_ms.clamp(100, 10_000));
    let rest = Duration::from_millis(settings.rest_ms.min(10_000));
    for (entity, falling, mut transform) in &mut falls {
        let elapsed = time.elapsed().saturating_sub(falling.started);
        if elapsed >= fall + rest {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = elapsed.as_secs_f32() / fall.as_secs_f32();
        transform.rotation = fall_rotation(falling.toward, progress);
    }
}

#[cfg(test)]
mod tests;
