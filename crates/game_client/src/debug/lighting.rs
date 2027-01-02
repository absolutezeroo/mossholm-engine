//! The light around the camera: its level on the ground wherever one can stand, and a panel that says of the cell aimed
//! at where its light comes from, what takes some of it on the way and what stops it at each side
//! (`game_voxel`'s `LitCells`). Each is there when the player wants it ([`Seen`]).
//!
//! What is read is the light kept for the meshes ([`TerrainLight`]), so the one that is drawn. Creatures go by another,
//! which the server works out by itself: the panel has it beside, in single player
//! ([`BlockReports::light`]).
//!
//! The numbers are lines kept by the graphics card ([`GizmoAsset`]), made again when a mesh near the camera is, or when
//! the camera has gone a few blocks.

pub mod numbers;
pub mod report;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::time::Real;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::light::{LightCheck, LitCells, light_cell};
use game_voxel::raycast::RayHit;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos};

use super::block_reports::BlockReports;
use super::panel::panel;
use super::refresh::Refresh;
use super::seen::{Seen, visibility};
use crate::coords::{block_at, block_min};
use crate::debug_options::shown::Entry;
use crate::debug_options::{DebugSettings, LightRead};
use crate::player::aim::TargetedBlock;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::light::{LightWorker, TerrainLight, WorldChunks};

use report::{CellLight, Told, report_lines};

/// Toward the camera, so that a number is not cut by the ground it lies on.
const DEPTH_BIAS: f32 = -0.001;
/// How far apart the places are that the numbers are written around, in blocks: walking, they are made again this
/// often.
const STEP: i32 = 4;
/// How far from the cell told of the panel checks the light, in blocks.
const CHECKED: i32 = 3;

#[derive(Component)]
pub(super) struct Panel;

/// The numbers written on the ground.
#[derive(Component)]
pub(super) struct Numbers;

/// What the numbers were made from: where, which way is up for who reads them in quarter turns, and the meshes.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Written {
    center: BlockPos,
    quarter: i32,
    settings: (u32, LightRead, f32, f32),
    meshes: Vec<(ChunkPos, [u64; 4])>,
}

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, spawn_panel).add_systems(
        Update,
        (
            write_numbers,
            show_panel,
            tell.run_if(|seen: Seen<'_>| seen.has(Entry::Light)),
        )
            .chain()
            .in_set(crate::schedule::ClientSet::Debug)
            .after(crate::sounds::subtitles::follow)
            // The panel of merging, then the others, show and write texts of their own.
            .before(super::merging::look_around),
    );
}

fn spawn_panel(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    let place = Node {
        // The corner of the sounds: who looks for a light does not look for a sound.
        bottom: px(4),
        left: px(4),
        ..default()
    };
    commands.spawn((Panel, panel(&settings, place)));
}

/// The blocks and their light as the client has them, for who asks about a cell.
#[derive(SystemParam)]
pub struct Lit<'w> {
    world: Res<'w, VoxelWorld>,
    light: Res<'w, TerrainLight>,
    /// Absent before the handshake installs the registry.
    blocks: Option<Res<'w, Blocks>>,
    worker: Option<Res<'w, LightWorker>>,
}

impl Lit<'_> {
    /// What `ask` makes of the cells; `None` without blocks.
    fn ask<T>(&self, ask: impl FnOnce(&mut LitCells<'_>, &BlockRegistry) -> T) -> Option<T> {
        let registry: &BlockRegistry = self.blocks.as_ref()?;
        let chunks = WorldChunks(&self.world);
        let light = |at| self.light.light(at);
        Some(ask(&mut LitCells::new(&chunks, registry, &light), registry))
    }

    /// Why the cell `at` has its light; `None` where its light is not known.
    pub fn of(&self, at: BlockPos) -> Option<CellLight> {
        let light = self.light.light(at)?;
        self.ask(|cells, registry| CellLight::of(at, light, cells, (&*self.world, registry)))?
    }

    /// Whether the cells as far as `radius` from `at` have the light that their blocks give, the first `most` that do
    /// not told.
    pub fn check(&self, at: BlockPos, radius: i32, most: usize) -> Option<LightCheck> {
        self.ask(|cells, _| cells.check(at, radius, most))
    }

    /// Changes of blocks whose light is still worked out: what is around them may not be right yet.
    pub fn awaited(&self) -> u64 {
        self.worker.as_ref().map_or(0, |worker| worker.backlog())
    }

    /// The cell whose light the face hit by `hit` is drawn with: the one before it, or the block's own where the block
    /// does not hide that side whole.
    fn before(&self, hit: &RayHit) -> BlockPos {
        let BlockPos { x, y, z } = hit.block;
        let hidden = self.blocks.as_ref().zip(hit.face).filter(|(blocks, face)| {
            let cell = self.world.cell(hit.block);
            let cell = cell.map(|cell| light_cell(blocks, cell, BlockId::AIR));
            cell.is_some_and(|cell| cell.occludes & (1 << *face as u8) != 0)
        });
        hidden.map_or(hit.block, |(_, face)| {
            let [dx, dy, dz] = face.offset();
            BlockPos::new(x + dx, y + dy, z + dz)
        })
    }
}

type Cameras<'w, 's> = Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<Camera3d>>;

/// Around where the camera is, a few blocks one way or the other.
fn center_of(eye: Vec3) -> BlockPos {
    let BlockPos { x, y, z } = block_at(eye);
    let [x, y, z] = [x, y, z].map(|along| along.div_euclid(STEP) * STEP + STEP / 2);
    BlockPos::new(x, y, z)
}

/// Which way the camera looks: quarter turns to the left from the north.
fn quarter_of(camera: &GlobalTransform) -> i32 {
    let (yaw, _, _) = camera.rotation().to_euler(EulerRot::YXZ);
    ((yaw / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4)
}

/// The chunks that blocks as far as `radius` from `center` are in.
fn chunks_around(center: BlockPos, radius: u32) -> Vec<ChunkPos> {
    // A setting of a few tens of blocks.
    let radius = i32::try_from(radius).unwrap_or(0);
    let corner = |by: i32| BlockPos::new(center.x + by, center.y + by, center.z + by).chunk();
    let (low, high) = (corner(-radius), corner(radius));
    (low.x..=high.x)
        .flat_map(|x| (low.y..=high.y).map(move |y| (x, y)))
        .flat_map(|(x, y)| (low.z..=high.z).map(move |z| ChunkPos::new(x, y, z)))
        .collect()
}

/// Writes the light on the ground around the camera, again when something of it may have changed, and takes it back
/// once nobody looks.
pub(super) fn write_numbers(
    (seen, settings): (Seen<'_>, Res<'_, DebugSettings>),
    (lit, entities): (Lit<'_>, Res<'_, ChunkEntities>),
    cameras: Cameras<'_, '_>,
    drawn: Query<'_, '_, Entity, With<Numbers>>,
    assets: Option<ResMut<'_, Assets<GizmoAsset>>>,
    mut commands: Commands<'_, '_>,
    mut written: Local<'_, Option<Written>>,
) {
    let active = cameras.iter().find(|(camera, _)| camera.is_active);
    let wanted = active.filter(|_| seen.has(Entry::LightLevels));
    let wanted = wanted.map(|(_, camera)| {
        let center = center_of(camera.translation());
        let chunks = chunks_around(center, settings.light_radius).into_iter();
        Written {
            center,
            quarter: quarter_of(camera),
            settings: (
                settings.light_radius,
                settings.light_read,
                settings.light_size,
                settings.light_line,
            ),
            meshes: chunks
                .map(|chunk| (chunk, entities.versions_of(chunk)))
                .collect(),
        }
    });
    if *written == wanted {
        return;
    }
    for entity in &drawn {
        commands.entity(entity).despawn();
    }
    *written = wanted.clone();
    let (Some(wanted), Some(mut assets), Some(blocks)) = (wanted, assets, &lit.blocks) else {
        return;
    };
    let around = (wanted.center, settings.light_radius);
    let registry: &BlockRegistry = blocks;
    let found = numbers::around(
        around,
        settings.light_read,
        (&*lit.world, registry),
        &lit.light,
    );
    let gizmo = Gizmo {
        handle: assets.add(numbers::lines(
            &found,
            wanted.quarter,
            settings.light_size,
            &settings.light_colors,
        )),
        line_config: GizmoLineConfig {
            width: settings.light_line,
            ..default()
        },
        depth_bias: DEPTH_BIAS,
    };
    let place = Transform::from_translation(block_min(wanted.center));
    commands.spawn((Numbers, gizmo, place));
}

fn show_panel(seen: Seen<'_>, mut panels: Query<'_, '_, &mut Visibility, With<Panel>>) {
    for mut panel in &mut panels {
        panel.set_if_neq(visibility(seen.has(Entry::Light)));
    }
}

/// Of the cell before the face aimed at, else of the one the camera is in.
fn tell(
    (time, seen): (Res<'_, Time<Real>>, Seen<'_>),
    (lit, targeted): (Lit<'_>, Option<Res<'_, TargetedBlock>>),
    reports: Option<Res<'_, BlockReports>>,
    cameras: Cameras<'_, '_>,
    mut panels: Query<'_, '_, &mut Text, With<Panel>>,
    mut refresh: Local<'_, Refresh>,
) {
    if !refresh.is_due(time.elapsed(), seen.has_changed()) {
        return;
    }
    let target = targeted.and_then(|target| target.0);
    let eye = || {
        let active = cameras.iter().find(|(camera, _)| camera.is_active);
        active.map(|(_, camera)| block_at(camera.translation()))
    };
    let Some(at) = target.map(|hit| lit.before(&hit)).or_else(eye) else {
        return;
    };
    // The server is asked about the block aimed at.
    let creatures = target.and(reports).map(|reports| reports.light());
    let told = Told {
        cell: lit.of(at),
        creatures,
        check: lit.check(at, CHECKED, 1),
        awaited: lit.awaited(),
    };
    let text = report_lines(at, &told).join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}

#[cfg(test)]
mod tests;
