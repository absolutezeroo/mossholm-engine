//! Blocks on their way (ADR 0045 amendment of 2026-12-22): the client's picture of a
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
use game_sim::{Blocks, TICK_DURATION, VoxelWorld};
use game_voxel::{
    BlockId, BlockPos, Cell, ChunkPos, Face, LocalPos,
    light::{Light, MAX_LIGHT_LEVEL},
    mesher::ShownCell,
};

use super::copies::KeptCopies;
use super::{FallSettings, PieceMeshes};
use crate::session::land::OfLand;
use crate::terrain::light::{LightWorker, TerrainLight};
use crate::terrain::meshing::MeshingSettings;

/// The most cells waiting for a block on its way, all falls and pushes together: past them a block
/// is where it landed at once, so a server never makes the client track more.
pub const MAX_LANDING_CELLS: usize = 4096;

/// The most copies meshed in one frame (each a chunk's box of one fall or push at most, the frame
/// waiting for those that no kept mesh draws, [`super::copies`]): the blocks past them are where
/// they landed at once.
pub const MAX_DROP_PIECES: usize = 32;

/// The most copies on their way: the blocks past them are where they landed at once, so a server
/// never makes the client draw more, however long it says they take.
pub const MAX_DROPS: usize = 512;

/// The most chunks meshed in one frame, while it waits, for the blocks that leave, and for those that
/// get there: a copy and the block it stands for change places in one frame, which a mesh made off
/// the frame cannot do. As many as one edit shows on. Blocks past them are where they landed at once,
/// or wait where they got for the next frame.
pub const MAX_DROP_CHUNKS: usize = 8;

/// How long what got there waits, at most, for a frame in which no more than [`MAX_DROP_CHUNKS`]
/// chunks are meshed in all, those of the blocks that leave with it. The server tells what leaves
/// once a tick: a frame without any comes before the next, but on a slow machine.
const MAX_LATE: Duration = TICK_DURATION;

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

impl Way {
    /// Where a block that was at `from` gets.
    fn end(self, from: BlockPos) -> BlockPos {
        match self {
            Self::Down(cells) => BlockPos {
                y: from.y.saturating_sub(i32::from(cells)),
                ..from
            },
            Self::Side(side) => side.neighbor(from),
        }
    }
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
    /// The chunks to mesh in this frame, for the blocks that leave ([`Self::leaving`]).
    leaving: BTreeSet<ChunkPos>,
    /// The copies due by then got there, and their cells show it.
    landed: Duration,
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
    /// are. Before the changes that follow are applied to `world`.
    pub fn open(&mut self, columns: &[FallenColumn], world: &VoxelWorld, by: &DropContext<'_>) {
        let light = |pos| by.light.light(pos);
        let (now, settings) = (by.time.elapsed(), &*by.settings);
        for column in columns {
            self.open_column(*column, columns, world, light, now, settings);
        }
    }

    /// One of the `columns` of a message.
    pub(super) fn open_column(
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
            .filter_map(|up| Some((at(up), self.cell(world, at(up))?)))
            .filter(|(_, cell)| cell.first != BlockId::AIR)
            .collect();
        if distance == 0 {
            return;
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
            return;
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
            self.awaits(shown, going.trip);
        }
        let landed = blocks.iter().map(|&(pos, cell)| {
            let y = pos.y.saturating_sub(i32::from(distance));
            (BlockPos { y, ..pos }, cell)
        });
        self.follow(blocks.iter().map(|&(pos, _)| pos), landed);
        self.copy(going, lit);
    }

    /// The chunks to mesh in this frame, once the changes are applied: those of the blocks whose
    /// copies leave.
    pub fn leaving(&self) -> &BTreeSet<ChunkPos> {
        &self.leaving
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
        let mut leaving = self.leaving.clone();
        for &(_, pos, _) in &blocks {
            leaving.extend(pos.chunks_to_remesh());
            leaving.extend(way.end(pos).chunks_to_remesh());
            if leaving.len() > MAX_DROP_CHUNKS {
                return None;
            }
        }
        let fits = self.pieces.len() + new.len() <= MAX_DROP_PIECES
            && self.ends.len() + new.len() <= MAX_DROPS;
        fits.then(|| {
            self.leaving = leaving;
            Going { trip, blocks }
        })
    }

    /// The cell of `shown` is drawn so until the end of `trip`.
    pub(super) fn awaits(&mut self, shown: ShownCell, trip: Trip) {
        let until = trip.start + trip.duration;
        let (chunk, local) = shown.pos.split();
        match self.landing.entry(chunk).or_default().entry(local) {
            // Another came there, and left or is on its way: drawn so until this one, but for what
            // is gone since.
            Entry::Occupied(mut landing) => {
                let landing = landing.get_mut();
                landing.until = landing.until.max(until);
                if shown.cell.first == BlockId::AIR {
                    landing.shown = shown;
                }
            }
            Entry::Vacant(landing) => {
                landing.insert(Landing { shown, until });
                self.cells += 1;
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

    /// The copies due at `now` got there, the first due first and as many as
    /// [`MAX_DROP_CHUNKS`] lets, with the chunks of the blocks that leave in this frame: their
    /// cells are drawn as they are. The chunks to mesh in this frame for them. The copies of the
    /// others stay where they got.
    pub(super) fn land(&mut self, now: Duration) -> BTreeSet<ChunkPos> {
        let mut due: BTreeMap<Duration, BTreeSet<ChunkPos>> = BTreeMap::new();
        for (chunk, cells) in &self.landing {
            for (&local, landing) in cells {
                if landing.until <= now {
                    let chunks = chunk.block(local).chunks_to_remesh();
                    due.entry(landing.until).or_default().extend(chunks);
                }
            }
        }
        let mut remesh = BTreeSet::new();
        self.landed = now;
        for (until, chunks) in due {
            // The first ones once nothing leaves, or after a while: nothing waits for ever.
            let first = remesh.is_empty()
                && (self.leaving.is_empty() || now.saturating_sub(until) >= MAX_LATE);
            let mut all = &remesh | &chunks;
            all.extend(&self.leaving);
            if !first && all.len() > MAX_DROP_CHUNKS {
                self.landed = until.saturating_sub(Duration::from_nanos(1));
                break;
            }
            remesh.extend(chunks);
        }
        let through = self.landed;
        let mut landed = 0;
        self.landing.retain(|_, cells| {
            cells.retain(|_, landing| {
                let waits = landing.until > through;
                landed += usize::from(!waits);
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
    /// to a side as the time. It stays where it got.
    fn place(&self, now: Duration) -> Vec3 {
        let elapsed = now.saturating_sub(self.trip.start).min(self.trip.duration);
        let progress = elapsed.as_secs_f32() / self.trip.duration.as_secs_f32();
        let gone = match self.trip.way {
            Way::Down(cells) => Vec3::NEG_Y * f32::from(cells) * progress * progress,
            Way::Side(side) => {
                let [x, y, z] = side.offset().map(|one| one as f32);
                Vec3::new(x, y, z) * progress
            }
        };
        self.from + gone
    }
}

/// Before the frame's meshes, after the server's messages: the cells whose blocks got there show
/// them, in the frame [`animate_drops`] takes their copies away.
pub(super) fn land_drops(
    time: Res<'_, Time>,
    mut drops: ResMut<'_, Drops>,
    mut worker: ResMut<'_, LightWorker>,
) {
    let remesh = drops.land(time.elapsed());
    drops.leaving.clear();
    worker.show_copies(remesh);
}

/// Draws the frame's copies where they leave: at once, or when the last copy of their blocks got
/// there ([`animate_drops`]).
pub(super) fn spawn_drops(
    mut drops: ResMut<'_, Drops>,
    mut kept: ResMut<'_, KeptCopies>,
    blocks: Res<'_, Blocks>,
    (settings, time): (Res<'_, MeshingSettings>, Res<'_, Time>),
    mut pieces: PieceMeshes<'_>,
    mut commands: Commands<'_, '_>,
) {
    if blocks.is_changed() || pieces.appearances.is_changed() {
        kept.forget_all();
    }
    if drops.pieces.is_empty() {
        return;
    }
    let now = time.elapsed();
    let copies: Vec<DropPiece> = std::mem::take(&mut drops.pieces).into_values().collect();
    for copy in kept.draw(&copies, &blocks.0, !settings.smooth_light, &mut pieces) {
        let Some(drop) = copies.get(copy.number) else {
            continue;
        };
        let mut entity = commands.spawn((
            Dropping {
                from: copy.from,
                trip: drop.trip,
                seen: drop.seen,
            },
            copy.drawn.mesh,
            Transform::from_translation(copy.from),
            if drop.seen <= now {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            },
            (OfLand, DespawnOnExit(crate::app_state::AppState::Session)),
        ));
        if let Some(bounds) = copy.drawn.bounds {
            entity.insert(bounds);
        }
    }
}

/// Moves each copy by its time, shown from when it is first drawn, gone once its cell shows the
/// block it stands for.
pub(super) fn animate_drops(
    mut copies: Query<'_, '_, (Entity, &Dropping, &mut Transform, &mut Visibility)>,
    drops: Res<'_, Drops>,
    mut commands: Commands<'_, '_>,
    time: Res<'_, Time>,
) {
    let now = time.elapsed();
    for (entity, dropping, mut transform, mut visibility) in &mut copies {
        if dropping.trip.start + dropping.trip.duration <= drops.landed {
            commands.entity(entity).despawn();
            continue;
        }
        // One that waits for the last copy of its blocks is seen once that one is gone.
        if dropping.seen <= drops.landed {
            visibility.set_if_neq(Visibility::Inherited);
        }
        if *visibility != Visibility::Hidden {
            transform.translation = dropping.place(now);
        }
    }
}

#[cfg(test)]
mod tests;
