//! Cave culling (roadmap P8, caves step C5 of `docs/specs/caves.md`; Tommaso Checchi's
//! "Advanced Cave Culling", 2014): chunk meshes no sight line from the camera can reach are
//! hidden. Each chunk's [`FaceConnectivity`] (which of its faces see each other through its
//! cells, computed with its mesh, off the main thread) is kept in [`ChunkSight`]; when the
//! camera changes chunk or a chunk's connectivity changes, a walk from the camera's chunk
//! crosses into a neighbour through a face only if the chunk it leaves connects the face it
//! entered by to that one, and never back toward a direction already taken; the chunk entities
//! it does not reach are hidden. The camera's own chunk and its face neighbours are always
//! reached. Client only: nothing is sent or decided.

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::prelude::*;
use game_sim::VoxelWorld;
use game_voxel::{BlockRegistry, ChunkPos, Face, FaceConnectivity, face_connectivity};

use super::chunks::ChunkEntities;

/// Each chunk's connectivity, as its mesh was last built: only looked up, never iterated for
/// output. A chunk without an entry (loaded but not meshed yet, or not loaded) stops the walk.
#[derive(Resource, Default, Debug)]
pub struct ChunkSight {
    faces: HashMap<ChunkPos, FaceConnectivity>,
    /// Bumped by every change: the walk runs again only then or when the camera changes chunk.
    revision: u64,
    /// The camera's chunk and the revision of the last walk.
    walked: Option<(ChunkPos, u64)>,
}

impl ChunkSight {
    /// Chunk `pos` now has connectivity `faces` (`None`: removed, unloaded).
    pub fn set(&mut self, pos: ChunkPos, faces: Option<FaceConnectivity>) {
        let changed = match faces {
            Some(faces) => self.faces.insert(pos, faces) != Some(faces),
            None => self.faces.remove(&pos).is_some(),
        };
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The connectivity of chunk `pos`, if known.
    pub fn get(&self, pos: ChunkPos) -> Option<FaceConnectivity> {
        self.faces.get(&pos).copied()
    }
}

/// The connectivity of a chunk that gets no mesh ([`super::meshing::known_empty`]): uniform,
/// so answered from its palette at once; a chunk not held (outside the world) is air.
pub fn sight_of_unmeshed(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: ChunkPos,
) -> FaceConnectivity {
    world.chunk(pos).map_or(FaceConnectivity::ALL, |chunk| {
        face_connectivity(
            chunk,
            world.second_layer(pos).map(|layer| &**layer),
            registry,
        )
    })
}

/// The chunks a sight line from `start` can reach through chunks whose connectivity
/// `faces_of` knows: `start` and every chunk reached by crossing a face the chunk left connects
/// to the face it was entered by, never in the direction opposite to one already taken.
///
/// A chunk is crossed once per face it is entered by, not once in all: what it lets through
/// depends on that face, so a tunnel first reached through its closed side must still be
/// crossed from its open end (audit V5 §1). Keying the visits by (chunk, entry face) loses
/// nothing: since sight never turns back, each axis is taken in one sign only, so the
/// directions taken on the way to a chunk follow from its offset to `start`.
pub fn reachable(
    start: ChunkPos,
    faces_of: impl Fn(ChunkPos) -> Option<FaceConnectivity>,
) -> HashSet<ChunkPos> {
    let mut seen = HashSet::from([start]);
    // The faces each chunk was already entered by, as `1 << Face`.
    let mut entries: HashMap<ChunkPos, u8> = HashMap::new();
    // (chunk, the face it was entered by, the directions taken so far as `1 << Face`).
    let mut queue = VecDeque::from([(start, None::<Face>, 0_u8)]);
    while let Some((pos, entered, taken)) = queue.pop_front() {
        let Some(faces) = faces_of(pos) else {
            continue;
        };
        for face in Face::ALL {
            if taken & (1 << face.opposite() as u8) != 0 {
                continue;
            }
            if let Some(entered) = entered
                && !faces.connects(entered, face)
            {
                continue;
            }
            let next = pos.adjacent(face);
            let entry = face.opposite();
            seen.insert(next);
            let entered_by = entries.entry(next).or_default();
            if *entered_by & (1 << entry as u8) == 0 {
                *entered_by |= 1 << entry as u8;
                queue.push_back((next, Some(entry), taken | 1 << face as u8));
            }
        }
    }
    seen
}

pub fn plugin(app: &mut App) {
    app.init_resource::<ChunkSight>().add_systems(
        PostUpdate,
        hide_unseen_chunks.before(TransformSystems::Propagate),
    );
    crate::session::reset_on_leave::<ChunkSight>(app);
}

/// Walks from the active 3D camera's chunk when it changed chunk or a connectivity changed,
/// and shows exactly the chunk entities the walk reaches.
fn hide_unseen_chunks(
    mut sight: ResMut<'_, ChunkSight>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<Camera3d>>,
    entities: Res<'_, ChunkEntities>,
    mut visibility: Query<'_, '_, &mut Visibility>,
) {
    let Some((_, camera)) = cameras.iter().find(|(camera, _)| camera.is_active) else {
        return;
    };
    let eye = camera.translation().floor();
    let start = game_voxel::BlockPos::new(eye.x as i32, eye.y as i32, eye.z as i32).chunk();
    let key = (start, sight.revision);
    if sight.walked == Some(key) && !entities.is_changed() {
        return;
    }
    sight.walked = Some(key);
    let seen = reachable(start, |pos| sight.get(pos));
    for (pos, entity) in entities.entities() {
        let wanted = if seen.contains(&pos) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if let Ok(mut current) = visibility.get_mut(entity)
            && *current != wanted
        {
            *current = wanted;
        }
    }
}

#[cfg(test)]
mod tests;
