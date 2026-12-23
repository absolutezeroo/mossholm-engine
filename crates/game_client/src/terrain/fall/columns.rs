//! Blocks on their way (step K13, ADR 0045 amendment of 2026-12-22): the client's picture of a
//! `WorldToClient::ColumnsFell`, and what [`super::pushes`] draws a push with. The changes sent
//! after it put the blocks where they landed at once, for collision, aim and edits alike; until
//! their copies get there ([`Drops`]), every chunk mesh draws the cells they landed in as they
//! were before ([`Drops::around`]), and the copies, meshed as a falling structure's cells are,
//! come down ever faster. What broke where it landed comes down the same way, then is gone.
//! Several falls and pushes told before their changes follow each other, each from where the last
//! left the blocks. Which parts of a chunk see each other (cave culling) follows the blocks, not
//! the picture.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_protocol::{FallenColumn, MAX_FALLEN_CELLS};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockId, BlockPos, Cell, ChunkPos, Face, Light, LocalPos, MAX_LIGHT_LEVEL, ShownCell,
};

use super::{FallSettings, PieceMeshes, fall_meshes};
use crate::terrain::light::{LightWorker, TerrainLight};

/// The most cells waiting for a block on its way, all falls and pushes together: past them a block
/// is where it landed at once, so a server never makes the client track more.
pub const MAX_LANDING_CELLS: usize = 4096;

/// The most copies meshed in one frame (each a chunk's box of one fall or push at most, on the
/// main thread): the blocks past them are where they landed at once.
pub const MAX_DROP_PIECES: usize = 32;

/// The most copies on their way: the blocks past them are where they landed at once, so a server
/// never makes the client draw more, however long it says they take.
pub const MAX_DROPS: usize = 512;

/// The most cells followed through the falls and pushes told before their changes.
const MAX_AHEAD: usize = 2 * MAX_LANDING_CELLS;

/// A block that leaves again before its copy got there goes once it did: one that would wait for
/// more than this many of the longest falls is where it landed at once.
const MAX_WAITING_FALLS: u32 = 8;

/// A cell a block landed in, its copy not there yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Landing {
    /// How it is drawn until then.
    pub shown: ShownCell,
    pub until: Duration,
}

/// Where a copy goes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Way {
    /// Down this many cells, ever faster.
    Down(u16),
    /// One cell to this side, at one speed.
    Side(Face),
}

/// Where a copy goes, and when.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Trip {
    pub way: Way,
    pub start: Duration,
    pub duration: Duration,
}

/// Blocks about to go, each with when its copy is first drawn.
#[derive(Debug)]
pub(super) struct Going {
    pub trip: Trip,
    blocks: Vec<(Duration, BlockPos, Cell)>,
}

/// Blocks of one chunk that go together.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DropPiece {
    /// As they were, where they left.
    pub cells: Vec<(BlockPos, Cell)>,
    /// The brightest light on their way.
    pub light: Light,
    pub trip: Trip,
    /// When it is first drawn: at once where the blocks stood, or once their last copy got there.
    pub seen: Duration,
}

/// The blocks on their way. Times count from the app's start.
#[derive(Resource, Default, Debug)]
pub struct Drops {
    /// Never an empty entry: what [`Self::is_calm`] and every mesh look at first.
    landing: BTreeMap<ChunkPos, BTreeMap<LocalPos, Landing>>,
    /// Entries of `landing`.
    cells: usize,
    /// Copies to mesh this frame: by the chunk they leave, where they go and when, and when they
    /// are first drawn.
    pieces: BTreeMap<(ChunkPos, Trip, Duration), DropPiece>,
    /// When each copy on its way is there.
    ends: Vec<Duration>,
    /// What the falls and pushes told so far leave in the cells they touch, until the changes that
    /// follow are applied ([`Self::told_all`]).
    ahead: BTreeMap<BlockPos, Cell>,
}

/// What a fall or a push is drawn by when its message comes.
#[derive(SystemParam)]
pub struct DropContext<'w> {
    pub(super) time: Res<'w, Time>,
    pub(super) light: Res<'w, TerrainLight>,
    pub(super) settings: Res<'w, FallSettings>,
}

impl Drops {
    /// `columns` came down: copies them, and has the cells they are to land in drawn as they
    /// are. Before the changes that follow are applied to `world`. The chunks to mesh again.
    pub fn open(
        &mut self,
        columns: &[FallenColumn],
        world: &VoxelWorld,
        by: &DropContext<'_>,
    ) -> BTreeSet<ChunkPos> {
        let light = |pos| by.light.light(pos);
        let (now, settings) = (by.time.elapsed(), &*by.settings);
        columns
            .iter()
            .flat_map(|column| self.open_column(*column, columns, world, light, now, settings))
            .collect()
    }

    /// One of the `columns` of a message. The chunks to mesh again.
    pub(super) fn open_column(
        &mut self,
        column: FallenColumn,
        columns: &[FallenColumn],
        world: &VoxelWorld,
        light: impl Fn(BlockPos) -> Option<Light>,
        now: Duration,
        settings: &FallSettings,
    ) -> BTreeSet<ChunkPos> {
        let mut remesh = BTreeSet::new();
        let height = i32::from(column.height.min(MAX_FALLEN_CELLS));
        let distance = column.distance.min(MAX_FALLEN_CELLS);
        let at = |up: i32| BlockPos {
            y: column.bottom.y.saturating_add(up),
            ..column.bottom
        };
        let blocks: Vec<(BlockPos, Cell)> = (0..height)
            .filter_map(|up| Some((at(up), self.cell(world, at(up))?)))
            .filter(|(_, cell)| cell.first != BlockId::AIR)
            .collect();
        if distance == 0 {
            return remesh;
        }
        let (way, duration) = (Way::Down(distance), drop_time(distance, settings));
        let Some(going) = self.plan(
            &blocks,
            usize::from(column.height),
            way,
            duration,
            now,
            settings,
        ) else {
            return remesh;
        };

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

        for up in 0..height {
            let pos = at(up - i32::from(distance));
            let left = leaves(pos).then_some(Cell::single(BlockId::AIR));
            let Some(shown) = self.shown_at(pos, left, world, &light, lit) else {
                continue;
            };
            if self.awaits(shown, going.trip) {
                remesh.extend(pos.chunks_to_remesh());
            }
        }
        let landed = blocks.iter().map(|&(pos, cell)| {
            let y = pos.y.saturating_sub(i32::from(distance));
            (BlockPos { y, ..pos }, cell)
        });
        self.follow(blocks.iter().map(|&(pos, _)| pos), landed);
        self.copy(going, lit);
        remesh
    }

    /// What is at `pos` once the falls and pushes told so far are done.
    pub(super) fn cell(&self, world: &VoxelWorld, pos: BlockPos) -> Option<Cell> {
        self.ahead.get(&pos).copied().or_else(|| world.cell(pos))
    }

    /// How `pos`, which a block comes to, is drawn until its copy is there: as `left` when what goes
    /// at the same time leaves that, or as an earlier fall or push left it, lit by `lit`; else as it
    /// is in `world`. `None` where the client holds no chunk.
    pub(super) fn shown_at(
        &self,
        pos: BlockPos,
        left: Option<Cell>,
        world: &VoxelWorld,
        light: &impl Fn(BlockPos) -> Option<Light>,
        lit: Light,
    ) -> Option<ShownCell> {
        let (cell, fluid) = (world.cell(pos)?, world.fluid(pos)?);
        let left = left.or_else(|| self.ahead.get(&pos).copied());
        Some(match left {
            Some(cell) => ShownCell {
                pos,
                cell,
                fluid: BlockId::AIR,
                light: lit,
            },
            None => ShownCell {
                pos,
                cell,
                fluid,
                light: light(pos).unwrap_or(lit),
            },
        })
    }

    /// The blocks that were at `from` are at `to` for what is told next. Past [`MAX_AHEAD`] cells,
    /// they are where the client's world has them.
    pub(super) fn follow(
        &mut self,
        from: impl ExactSizeIterator<Item = BlockPos>,
        to: impl ExactSizeIterator<Item = (BlockPos, Cell)>,
    ) {
        if self.ahead.len() + from.len() + to.len() > MAX_AHEAD {
            return;
        }
        let air = Cell::single(BlockId::AIR);
        self.ahead.extend(from.map(|pos| (pos, air)));
        self.ahead.extend(to);
    }

    /// The changes the last falls and pushes told of come now: the client's world says where the
    /// blocks are.
    pub fn told_all(&mut self) {
        self.ahead.clear();
    }

    /// When `blocks` go on their `way`, which takes `duration`: now, or once the copy of one that is
    /// still on its way is there. `None` past the bounds, `landings` being the cells they come to:
    /// they are where they landed at once.
    pub(super) fn plan(
        &mut self,
        blocks: &[(BlockPos, Cell)],
        landings: usize,
        way: Way,
        duration: Duration,
        now: Duration,
        settings: &FallSettings,
    ) -> Option<Going> {
        if blocks.is_empty() || self.cells + landings > MAX_LANDING_CELLS {
            return None;
        }
        // A block at rest is drawn where it is at once, one on its way once it is there.
        let blocks: Vec<(Duration, BlockPos, Cell)> = blocks
            .iter()
            .map(|&(pos, cell)| {
                let seen = self.landing(pos).map_or(now, |landing| landing.until);
                (seen.max(now), pos, cell)
            })
            .collect();
        let start = blocks
            .iter()
            .map(|&(seen, ..)| seen)
            .fold(now, Duration::max);
        let longest = drop_time(MAX_FALLEN_CELLS, settings).max(duration);
        if start.saturating_sub(now) > longest * MAX_WAITING_FALLS {
            return None;
        }
        let trip = Trip {
            way,
            start,
            duration,
        };
        let new: BTreeSet<_> = blocks
            .iter()
            .map(|&(seen, pos, _)| (pos.chunk(), trip, seen))
            .filter(|key| !self.pieces.contains_key(key))
            .collect();
        self.ends.retain(|&end| end > now);
        let fits = self.pieces.len() + new.len() <= MAX_DROP_PIECES
            && self.ends.len() + new.len() <= MAX_DROPS;
        fits.then_some(Going { trip, blocks })
    }

    /// The cell of `shown` is drawn so until the end of `trip`. Whether that changes how it is
    /// drawn.
    pub(super) fn awaits(&mut self, shown: ShownCell, trip: Trip) -> bool {
        let until = trip.start + trip.duration;
        let (chunk, local) = shown.pos.split();
        match self.landing.entry(chunk).or_default().entry(local) {
            // Another came there, and left or is on its way: drawn so until this one, but for what
            // is gone since.
            Entry::Occupied(mut landing) => {
                let landing = landing.get_mut();
                landing.until = landing.until.max(until);
                let gone = shown.cell.first == BlockId::AIR && landing.shown != shown;
                if gone {
                    landing.shown = shown;
                }
                gone
            }
            Entry::Vacant(landing) => {
                landing.insert(Landing { shown, until });
                self.cells += 1;
                true
            }
        }
    }

    /// Copies the blocks of `going`, lit by `light`.
    pub(super) fn copy(&mut self, going: Going, light: Light) {
        let trip = going.trip;
        for (seen, pos, cell) in going.blocks {
            let piece = self
                .pieces
                .entry((pos.chunk(), trip, seen))
                .or_insert_with(|| {
                    self.ends.push(trip.start + trip.duration);
                    DropPiece {
                        cells: Vec::new(),
                        light,
                        trip,
                        seen,
                    }
                });
            piece.cells.push((pos, cell));
            piece.light = brightest(piece.light, light);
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

    /// As if the copies had been meshed.
    #[cfg(test)]
    pub(super) fn forget_pieces(&mut self) {
        self.pieces.clear();
    }

    pub(super) fn landing(&self, pos: BlockPos) -> Option<&Landing> {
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
    pub(super) fn land(&mut self, now: Duration) -> BTreeSet<ChunkPos> {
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

pub(super) fn brightest(a: Light, b: Light) -> Light {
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

/// A copy on its way.
#[derive(Component, Clone, Copy, Debug)]
pub struct Dropping {
    /// Where it left, in blocks.
    from: Vec3,
    trip: Trip,
    /// When it is first drawn.
    seen: Duration,
}

impl Dropping {
    /// Where it is at `now`: the way down grows as the square of the time (a fall's pull), the way
    /// to a side as the time. `None` once it got there.
    fn place(&self, now: Duration) -> Option<Vec3> {
        let elapsed = now.saturating_sub(self.trip.start);
        if elapsed >= self.trip.duration {
            return None;
        }
        let progress = elapsed.as_secs_f32() / self.trip.duration.as_secs_f32();
        let gone = match self.trip.way {
            Way::Down(cells) => Vec3::NEG_Y * f32::from(cells) * progress * progress,
            Way::Side(side) => {
                let [x, y, z] = side.offset().map(|one| one as f32);
                Vec3::new(x, y, z) * progress
            }
        };
        Some(self.from + gone)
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
                        from,
                        trip: drop.trip,
                        seen: drop.seen,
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

/// Moves each copy by its time, shown from when it is first drawn, gone once it got there.
pub(super) fn animate_drops(
    mut drops: Query<'_, '_, (Entity, &Dropping, &mut Transform, &mut Visibility)>,
    mut commands: Commands<'_, '_>,
    time: Res<'_, Time>,
) {
    let now = time.elapsed();
    for (entity, dropping, mut transform, mut visibility) in &mut drops {
        let Some(place) = dropping.place(now) else {
            commands.entity(entity).despawn();
            continue;
        };
        if dropping.seen <= now {
            transform.translation = place;
            visibility.set_if_neq(Visibility::Inherited);
        }
    }
}

#[cfg(test)]
mod tests;
