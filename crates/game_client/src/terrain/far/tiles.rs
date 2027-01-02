//! [`FarTiles`]: the far tiles the client holds (ADR 0046), each with its revision and
//! samples, its mesh task and the entities of its mesh's slices. Filled by `far::inbox`,
//! meshed by `far::meshing`, emptied with the session.
//!
//! A tile's mesh is replaced in place (the same mesh handles, slice by slice), so an updated
//! tile never flickers; a task's result for a revision the store no longer holds is dropped
//! ([`FarTiles::take_finished`]), and replacing or unloading a tile drops its running task
//! (dropping a `Task` cancels it).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use bevy::{
    camera::visibility::NoCpuCulling,
    prelude::*,
    tasks::{Task, futures::check_ready},
};
use game_voxel::{SurfaceTile, far::TileKey};

use crate::app_state::AppState;
use crate::coords::tile_slice_origin;
use crate::session::land::OfLand;
use crate::terrain::chunks::MeshSize;
use crate::terrain::culling::fixed_bounds;
use crate::terrain::material::TerrainMaterial;

pub fn plugin(app: &mut App) {
    // A session's tiles: a new store drops the tasks (cancelled); the entities carry
    // `DespawnOnExit(AppState::Session)`.
    app.init_resource::<FarTiles>();
    crate::session::land::reset_with_land::<FarTiles>(app);
}

/// Marks the entity of one vertical slice of a far tile's mesh.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct FarTileSlice {
    pub key: TileKey,
    pub slice: i32,
}

/// A tile's meshes as a task builds them: one per vertical slice holding a face, by slice.
pub type TileMeshes = Vec<(i32, Mesh)>;

/// The far tiles held, their mesh work and their entities.
#[derive(Resource, Default)]
pub struct FarTiles {
    tiles: HashMap<TileKey, FarTile>,
    /// Tiles waiting for a mesh task, in arrival order (the server sends the nearest first). A
    /// key may be stale (unloaded, or meshed since): [`Self::next_to_mesh`] skips it.
    pending: VecDeque<TileKey>,
    in_flight: Vec<InFlight>,
    finished: VecDeque<Finished>,
    /// Tiles whose mesh has been put in the scene at least once (with or without faces).
    meshed: usize,
    /// Slice entities in the scene.
    entities: usize,
    /// Vertices and triangles of every slice mesh in the scene.
    totals: MeshSize,
    /// Tiles refused since the session started (a bad payload, a block id outside the
    /// registry).
    dropped: u64,
}

/// One held tile.
struct FarTile {
    revision: u32,
    tile: Arc<SurfaceTile>,
    /// In [`FarTiles::pending`], not started yet.
    queued: bool,
    meshed: bool,
    slices: BTreeMap<i32, SliceEntity>,
}

/// One slice's entity and mesh.
struct SliceEntity {
    entity: Entity,
    /// The mesh asset, kept alive by this handle (replaced in place on an update).
    handle: Handle<Mesh>,
    size: MeshSize,
}

struct InFlight {
    key: TileKey,
    revision: u32,
    task: Task<TileMeshes>,
}

/// A task's result, waiting for its upload.
pub struct Finished {
    pub key: TileKey,
    pub revision: u32,
    pub meshes: TileMeshes,
}

/// Where a finished mesh goes when it is put in the scene: the shared far material (absent
/// headless) and whether the GPU culls meshes (`terrain::culling`).
pub struct SliceSpawn<'a> {
    pub material: Option<&'a Handle<TerrainMaterial>>,
    pub gpu_culling: bool,
}

impl FarTiles {
    /// Tiles held.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Whether tile `key` is held.
    pub fn holds(&self, key: TileKey) -> bool {
        self.tiles.contains_key(&key)
    }

    /// Tiles whose mesh is in the scene.
    pub fn meshed(&self) -> usize {
        self.meshed
    }

    /// Slice entities in the scene.
    pub fn entities(&self) -> usize {
        self.entities
    }

    /// Vertices and triangles of the slice meshes in the scene.
    pub fn totals(&self) -> MeshSize {
        self.totals
    }

    /// Tiles refused since the session started.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Mesh tasks running.
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// The revision held of tile `key`.
    pub fn revision(&self, key: TileKey) -> Option<u32> {
        self.tiles.get(&key).map(|tile| tile.revision)
    }

    /// The samples held of tile `key`.
    #[cfg(test)]
    pub fn tile(&self, key: TileKey) -> Option<&SurfaceTile> {
        self.tiles.get(&key).map(|tile| &*tile.tile)
    }

    /// The entities of tile `key`'s slices, by slice.
    #[cfg(test)]
    pub fn slice_entities(&self, key: TileKey) -> Vec<(i32, Entity)> {
        self.tiles.get(&key).map_or_else(Vec::new, |tile| {
            tile.slices
                .iter()
                .map(|(&slice, shown)| (slice, shown.entity))
                .collect()
        })
    }

    /// Counts a refused tile.
    pub fn count_dropped(&mut self) {
        self.dropped += 1;
    }

    /// Tile `key` at `revision` arrived valid: held, replacing the one held (the far channel
    /// is ordered, so a later message is always the newer one: no revision comparison could
    /// only wrongly keep an old tile), and queued for meshing. The same revision again is the
    /// same tile: nothing to do. A task meshing the replaced tile is dropped (cancelled); its
    /// mesh stays in the scene until the new one replaces it.
    pub fn receive(&mut self, key: TileKey, revision: u32, tile: SurfaceTile) {
        if self
            .tiles
            .get(&key)
            .is_some_and(|held| held.revision == revision)
        {
            return;
        }
        self.in_flight.retain(|running| running.key != key);
        let tile = Arc::new(tile);
        match self.tiles.entry(key) {
            Entry::Occupied(entry) => {
                let held = entry.into_mut();
                held.revision = revision;
                held.tile = tile;
                if !held.queued {
                    held.queued = true;
                    self.pending.push_back(key);
                }
            }
            Entry::Vacant(entry) => {
                entry.insert(FarTile {
                    revision,
                    tile,
                    queued: true,
                    meshed: false,
                    slices: BTreeMap::new(),
                });
                self.pending.push_back(key);
            }
        }
    }

    /// Tile `key` left the far view: forgotten with its work; returns its slice entities to
    /// despawn. Nothing if it is not held (an unload is idempotent).
    #[must_use]
    pub fn unload(&mut self, key: TileKey) -> Vec<Entity> {
        self.in_flight.retain(|running| running.key != key);
        self.finished.retain(|done| done.key != key);
        let Some(held) = self.tiles.remove(&key) else {
            return Vec::new();
        };
        self.meshed -= usize::from(held.meshed);
        held.slices
            .into_values()
            .map(|shown| {
                self.entities -= 1;
                self.totals.subtract(shown.size);
                shown.entity
            })
            .collect()
    }

    /// The next tile to mesh, marked in flight by [`Self::start`]: its key, revision and
    /// samples (shared with the task, no copy). Stale keys are skipped.
    pub fn next_to_mesh(&mut self) -> Option<(TileKey, u32, Arc<SurfaceTile>)> {
        while let Some(key) = self.pending.pop_front() {
            if let Some(held) = self.tiles.get_mut(&key)
                && held.queued
            {
                held.queued = false;
                return Some((key, held.revision, Arc::clone(&held.tile)));
            }
        }
        None
    }

    /// Records the task meshing tile `key` at `revision`.
    pub fn start(&mut self, key: TileKey, revision: u32, task: Task<TileMeshes>) {
        self.in_flight.push(InFlight {
            key,
            revision,
            task,
        });
    }

    /// Moves the tasks that completed to the upload list, without waiting for the others.
    pub fn collect_finished(&mut self) {
        let finished = &mut self.finished;
        self.in_flight
            .retain_mut(|running| match check_ready(&mut running.task) {
                Some(meshes) => {
                    finished.push_back(Finished {
                        key: running.key,
                        revision: running.revision,
                        meshes,
                    });
                    false
                }
                None => true,
            });
    }

    /// Records a finished mesh without a task (tests, and the same path as
    /// [`Self::collect_finished`]).
    #[cfg(test)]
    pub fn finish(&mut self, done: Finished) {
        self.finished.push_back(done);
    }

    /// The next finished mesh of a tile still held at the revision it was built from; results
    /// of a replaced or unloaded tile are dropped on the way.
    pub fn take_finished(&mut self) -> Option<Finished> {
        while let Some(done) = self.finished.pop_front() {
            if self.revision(done.key) == Some(done.revision) {
                return Some(done);
            }
        }
        None
    }

    /// Puts `done`'s meshes in the scene as its tile's slices: a slice already shown gets the
    /// new mesh on its own handle (in place, no flicker), a new slice gets an entity, a slice
    /// that no longer has faces loses its entity. Only asset inserts and entity spawns or
    /// despawns: the meshes were built in the task.
    pub fn show(
        &mut self,
        done: Finished,
        meshes: &mut Assets<Mesh>,
        commands: &mut Commands<'_, '_>,
        spawn: &SliceSpawn<'_>,
    ) {
        let Some(held) = self.tiles.get_mut(&done.key) else {
            return;
        };
        if held.revision != done.revision {
            return;
        }
        if !held.meshed {
            held.meshed = true;
            self.meshed += 1;
        }
        let key = done.key;
        let fresh: BTreeMap<i32, Mesh> = done.meshes.into_iter().collect();
        // Slices gone from the new mesh.
        let gone: Vec<i32> = held
            .slices
            .keys()
            .copied()
            .filter(|slice| !fresh.contains_key(slice))
            .collect();
        for slice in gone {
            if let Some(shown) = held.slices.remove(&slice) {
                self.entities -= 1;
                self.totals.subtract(shown.size);
                commands.entity(shown.entity).despawn();
            }
        }
        for (slice, mesh) in fresh {
            // Built in the task, not extracted yet: the data is there.
            let size = MeshSize::of(&mesh).unwrap_or_default();
            let bounds = fixed_bounds(&mesh);
            if let Some(shown) = held.slices.get_mut(&slice) {
                self.totals.subtract(shown.size);
                self.totals.add(size);
                shown.size = size;
                // An `Index` id from `Assets::add` is always accepted.
                let _ = meshes.insert(shown.handle.id(), mesh);
                if let Some(bounds) = bounds {
                    commands.entity(shown.entity).try_insert(bounds);
                }
                continue;
            }
            let handle = meshes.add(mesh);
            let mut entity = commands.spawn((
                FarTileSlice { key, slice },
                (OfLand, DespawnOnExit(AppState::Session)),
                Mesh3d(handle.clone()),
                Transform {
                    translation: tile_slice_origin(key, slice),
                    // Blocks per sample: at most 16, exact.
                    scale: Vec3::splat(key.cell() as f32),
                    ..default()
                },
            ));
            if let Some(bounds) = bounds {
                entity.insert(bounds);
            }
            if let Some(material) = spawn.material {
                entity.insert(MeshMaterial3d(material.clone()));
            }
            // As chunks do (`terrain::culling`): in the spawn frame once the GPU is known to
            // cull, else afterwards.
            if spawn.gpu_culling {
                entity.insert(NoCpuCulling);
            }
            self.entities += 1;
            self.totals.add(size);
            held.slices.insert(
                slice,
                SliceEntity {
                    entity: entity.id(),
                    handle,
                    size,
                },
            );
        }
    }
}
