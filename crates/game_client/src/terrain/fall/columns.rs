//! Blocks coming down (step K13, ADR 0045 amendment of 2026-12-22): the client's picture of a
//! `WorldToClient::ColumnsFell`. The changes sent after it put the blocks where they landed at
//! once, for collision, aim and edits alike; until their copies get there ([`Drops`]), every
//! chunk mesh draws the cells they landed in as they were before ([`Drops::around`]), and the
//! copies, meshed as a falling structure's cells are, come down ever faster. What broke where it
//! landed comes down the same way, then is gone. A block that comes down twice in one tick is
//! drawn doing so the first time only: what it left the second time was never in the client's world. Which parts of a chunk see each other (cave
//! culling) follows the blocks, not the picture.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_protocol::{FallenColumn, MAX_FALLEN_CELLS};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, Cell, ChunkPos, Light, LocalPos, MAX_LIGHT_LEVEL, ShownCell};

use super::{FallSettings, PieceMeshes, fall_meshes};
use crate::terrain::light::{LightWorker, TerrainLight};

/// The most cells waiting for a block on its way down, all falls together: past them a column is
/// where it landed at once, so a server's falls never make the client track more.
pub const MAX_LANDING_CELLS: usize = 4096;

/// The most copies meshed in one frame (each a chunk's box of one fall at most, on the main
/// thread): the columns past them are where they landed at once.
pub const MAX_DROP_PIECES: usize = 32;

/// A block that comes down again before its copy got there leaves once it did: one that would
/// wait for more than this many of the longest falls is where it landed at once.
const MAX_WAITING_FALLS: u32 = 8;

/// A cell a block landed in, its copy not there yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Landing {
    /// How it is drawn until then.
    shown: ShownCell,
    until: Duration,
}

/// Blocks of one chunk that come down together: as many cells, over the same time.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DropPiece {
    /// As they were, where they left.
    pub cells: Vec<(BlockPos, Cell)>,
    /// The brightest light their columns were in.
    pub light: Light,
    pub distance: u16,
    pub start: Duration,
    pub duration: Duration,
}

/// The blocks coming down. Times count from the app's start.
#[derive(Resource, Default, Debug)]
pub struct Drops {
    /// Never an empty entry: what [`Self::is_calm`] and every mesh look at first.
    landing: BTreeMap<ChunkPos, BTreeMap<LocalPos, Landing>>,
    /// Entries of `landing`.
    cells: usize,
    /// Copies to mesh this frame: by the chunk they leave, how far they go and when.
    pieces: BTreeMap<(ChunkPos, u16, Duration), DropPiece>,
}

/// What a fall is drawn by when its message comes.
#[derive(SystemParam)]
pub struct DropContext<'w> {
    time: Res<'w, Time>,
    light: Res<'w, TerrainLight>,
    settings: Res<'w, FallSettings>,
}

impl Drops {
    /// `columns` came down: copies them, and has the cells they are to land in drawn as they
    /// are. Before the changes that follow are applied to `world`.
    pub fn open(&mut self, columns: &[FallenColumn], world: &VoxelWorld, by: &DropContext<'_>) {
        let light = |pos| by.light.light(pos);
        for column in columns {
            self.open_column(
                *column,
                columns,
                world,
                light,
                by.time.elapsed(),
                &by.settings,
            );
        }
    }

    /// One of the `columns` of a message.
    fn open_column(
        &mut self,
        column: FallenColumn,
        columns: &[FallenColumn],
        world: &VoxelWorld,
        light: impl Fn(BlockPos) -> Option<Light>,
        now: Duration,
        settings: &FallSettings,
    ) {
        let height = i32::from(column.height.min(MAX_FALLEN_CELLS));
        let distance = column.distance.min(MAX_FALLEN_CELLS);
        let at = |up: i32| BlockPos {
            y: column.bottom.y.saturating_add(up),
            ..column.bottom
        };
        let blocks: Vec<(BlockPos, Cell)> = (0..height)
            .filter_map(|up| Some((at(up), world.cell(at(up))?)))
            .filter(|(_, cell)| cell.first != BlockId::AIR)
            .collect();
        if blocks.is_empty()
            || distance == 0
            || self.cells + usize::from(column.height) > MAX_LANDING_CELLS
        {
            return;
        }
        // A block still on its way down leaves from where it is going.
        let start = blocks
            .iter()
            .filter_map(|&(pos, _)| Some(self.landing(pos)?.until))
            .fold(now, Duration::max);
        let longest = drop_time(MAX_FALLEN_CELLS, settings);
        if start.saturating_sub(now) > longest * MAX_WAITING_FALLS {
            return;
        }
        let duration = drop_time(distance, settings);
        let key = |pos: BlockPos| (pos.chunk(), distance, start);
        let new: BTreeSet<_> = blocks
            .iter()
            .map(|&(pos, _)| key(pos))
            .filter(|key| !self.pieces.contains_key(key))
            .collect();
        if self.pieces.len() + new.len() > MAX_DROP_PIECES {
            return;
        }

        // The blocks themselves are dark inside: lit by what is over and under them, past the
        // others that leave with them.
        let leaves = |pos: BlockPos| {
            columns.iter().any(|other| {
                let up = i64::from(pos.y) - i64::from(other.bottom.y);
                (pos.x, pos.z) == (other.bottom.x, other.bottom.z)
                    && (0..i64::from(other.height.min(MAX_FALLEN_CELLS))).contains(&up)
            })
        };
        let past = |from: i32, step: i32| {
            (0..i32::from(MAX_FALLEN_CELLS))
                .map(|n| at(from + n * step))
                .find(|&pos| !leaves(pos))
        };
        let lit = [past(-1, -1), past(height, 1)]
            .into_iter()
            .flatten()
            .filter_map(|pos| {
                let landing = self.landing(pos).map(|landing| landing.shown.light);
                landing.or_else(|| light(pos))
            })
            .reduce(brightest)
            .unwrap_or([0, 0, 0, MAX_LIGHT_LEVEL]);

        let until = start + duration;
        for up in 0..height {
            let pos = at(up - i32::from(distance));
            let (Some(cell), Some(fluid)) = (world.cell(pos), world.fluid(pos)) else {
                continue;
            };
            let (chunk, local) = pos.split();
            match self.landing.entry(chunk).or_default().entry(local) {
                // Another came down there, and left or is on its way: open until this one.
                Entry::Occupied(mut landing) => {
                    let landing = landing.get_mut();
                    landing.until = landing.until.max(until);
                }
                Entry::Vacant(landing) => {
                    let shown = if leaves(pos) {
                        ShownCell {
                            pos,
                            cell: Cell::single(BlockId::AIR),
                            fluid: BlockId::AIR,
                            light: lit,
                        }
                    } else {
                        ShownCell {
                            pos,
                            cell,
                            fluid,
                            light: light(pos).unwrap_or(lit),
                        }
                    };
                    landing.insert(Landing { shown, until });
                    self.cells += 1;
                }
            }
        }
        for (pos, cell) in blocks {
            let piece = self.pieces.entry(key(pos)).or_insert_with(|| DropPiece {
                cells: Vec::new(),
                light: lit,
                distance,
                start,
                duration,
            });
            piece.cells.push((pos, cell));
            piece.light = brightest(piece.light, lit);
        }
    }

    /// Whether no cell waits for a block.
    #[must_use]
    pub fn is_calm(&self) -> bool {
        self.landing.is_empty()
    }

    /// The copies not meshed yet (a client that draws nothing never meshes them).
    #[cfg(test)]
    pub fn pieces(&self) -> impl Iterator<Item = &DropPiece> {
        self.pieces.values()
    }

    fn landing(&self, pos: BlockPos) -> Option<&Landing> {
        let (chunk, local) = pos.split();
        self.landing.get(&chunk)?.get(&local)
    }

    /// What the mesh of chunk `center` draws otherwise than its blocks: the cells still waiting
    /// for one, in it and the 26 around it.
    #[must_use]
    pub fn around(&self, center: ChunkPos) -> Vec<ShownCell> {
        if self.is_calm() {
            return Vec::new();
        }
        center
            .neighbourhood()
            .iter()
            .filter_map(|chunk| self.landing.get(chunk))
            .flat_map(BTreeMap::values)
            .map(|landing| landing.shown)
            .collect()
    }

    /// The copies due at `now` got there: their cells are drawn as they are. The chunks to mesh
    /// again.
    fn land(&mut self, now: Duration) -> BTreeSet<ChunkPos> {
        let mut remesh = BTreeSet::new();
        let mut landed = 0;
        self.landing.retain(|chunk, cells| {
            cells.retain(|&local, landing| {
                let waits = landing.until > now;
                if !waits {
                    landed += 1;
                    remesh.extend(chunk.block(local).chunks_to_remesh());
                }
                waits
            });
            !cells.is_empty()
        });
        self.cells = self.cells.saturating_sub(landed);
        remesh
    }
}

fn brightest(a: Light, b: Light) -> Light {
    std::array::from_fn(|channel| a[channel].max(b[channel]))
}

/// How long a block takes to come down `distance` cells: a fall's time grows as the square root
/// of its height, up to the longest the settings allow.
#[must_use]
pub fn drop_time(distance: u16, settings: &FallSettings) -> Duration {
    let one = Duration::from_millis(settings.drop_ms.clamp(20, 2_000));
    let longest = Duration::from_millis(settings.drop_max_ms.clamp(50, 10_000));
    one.mul_f64(f64::from(distance).sqrt()).min(longest)
}

/// A copy on its way down.
#[derive(Component, Clone, Copy, Debug)]
pub struct Dropping {
    /// Its height where it left, in blocks.
    from: f32,
    distance: f32,
    start: Duration,
    duration: Duration,
}

impl Dropping {
    /// Its height at `now`: the way down grows as the square of the time (a fall's pull). `None`
    /// once it got there.
    fn height(&self, now: Duration) -> Option<f32> {
        let elapsed = now.saturating_sub(self.start);
        if elapsed >= self.duration {
            return None;
        }
        let progress = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        Some(self.from - self.distance * progress * progress)
    }
}

/// Before the frame's meshes: the cells whose blocks got there show them, in the frame
/// [`animate_drops`] takes their copies away.
pub(super) fn land_drops(
    time: Res<'_, Time>,
    mut drops: ResMut<'_, Drops>,
    mut worker: ResMut<'_, LightWorker>,
) {
    if drops.is_calm() {
        return;
    }
    let remesh = drops.land(time.elapsed());
    worker.show_now(remesh);
}

/// Meshes the frame's copies where they leave; [`animate_drops`] shows them.
pub(super) fn spawn_drops(
    mut drops: ResMut<'_, Drops>,
    blocks: Res<'_, Blocks>,
    mut pieces: PieceMeshes<'_>,
    mut commands: Commands<'_, '_>,
) {
    if drops.pieces.is_empty() {
        return;
    }
    for drop in std::mem::take(&mut drops.pieces).into_values() {
        for piece in fall_meshes(&drop.cells, &blocks.0, pieces.looks(), drop.light) {
            let from = Vec3::new(
                piece.origin.x as f32,
                piece.origin.y as f32,
                piece.origin.z as f32,
            );
            for mesh in pieces.build(piece) {
                commands.spawn((
                    Dropping {
                        from: from.y,
                        distance: f32::from(drop.distance),
                        start: drop.start,
                        duration: drop.duration,
                    },
                    mesh,
                    Transform::from_translation(from),
                    Visibility::Hidden,
                    DespawnOnExit(crate::app_state::AppState::Session),
                ));
            }
        }
    }
}

/// Moves each copy down by its time, shown once it leaves, gone once it got there.
pub(super) fn animate_drops(
    mut drops: Query<'_, '_, (Entity, &Dropping, &mut Transform, &mut Visibility)>,
    mut commands: Commands<'_, '_>,
    time: Res<'_, Time>,
) {
    let now = time.elapsed();
    for (entity, dropping, mut transform, mut visibility) in &mut drops {
        let Some(height) = dropping.height(now) else {
            commands.entity(entity).despawn();
            continue;
        };
        if dropping.start <= now {
            transform.translation.y = height;
            visibility.set_if_neq(Visibility::Inherited);
        }
    }
}

#[cfg(test)]
mod tests;
