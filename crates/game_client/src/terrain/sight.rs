//! Cave culling (roadmap P8, caves step C5 of `docs/specs/caves.md`; Tommaso Checchi's
//! "Advanced Cave Culling", 2014): chunk meshes no sight line from the camera can reach are
//! hidden. Each chunk's [`FaceConnectivity`] (which of its faces see each other through its
//! cells, computed with its mesh, off the main thread) is kept in [`ChunkSight`]; when the
//! camera changes chunk (at once) or chunks changed (at most every
//! `MeshingSettings::sight_rewalk_ms`: while streaming they change every frame, and a walk at
//! view distance 32 cost 4.5 ms), a walk from the camera's chunk
//! crosses into a neighbour through a face only if the chunk it leaves connects the face it
//! entered by to that one, and never back toward a direction already taken; the chunk entities
//! it does not reach are hidden. The camera's own chunk and its face neighbours are always
//! reached. From a chunk nothing is known of (above or below the world, past the loaded chunks,
//! not meshed yet) sight may go anywhere: nothing is hidden. The same walk hides what is only
//! drawn up to a distance (a chunk's free models, [`DrawnUntil`]). Client only: nothing is sent or
//! decided.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::platform::collections::{HashMap, HashSet};

use bevy::camera::CameraUpdateSystems;
use bevy::prelude::*;
use game_sim::VoxelWorld;
use game_voxel::{
    BlockRegistry, ChunkPos, Face,
    chunk::{FaceConnectivity, face_connectivity},
};

use super::chunks::ChunkEntities;
use super::models::DrawnUntil;

/// Each chunk's connectivity, as its mesh was last built: only looked up, never iterated for
/// output. A chunk without an entry (loaded but not meshed yet, or not loaded) stops the walk.
#[derive(Resource, Default, Debug)]
pub struct ChunkSight {
    faces: HashMap<ChunkPos, FaceConnectivity>,
    /// Bumped by every change: the walk runs again only then or when the camera changes chunk.
    revision: u64,
    /// The camera's chunk and the revision of the last walk.
    walked: Option<(ChunkPos, u64)>,
    /// Chunk entities changed since the last walk (spawned ones show until it runs again).
    entities_changed: bool,
    /// When the last walk ran (real time since start-up).
    last_walk: Duration,
}

/// The view distance, in chunks, from which the chunks beside the player's are drawn: a chunk is
/// meshed once its 26 neighbours are loaded, and the server sends a disc of that radius (the
/// neighbours of the chunk at (1, 1) go up to (2, 2), √8 chunks away).
const NEIGHBOURS_DRAWN_FROM: u8 = 3;

/// Whether to walk now: at once when the camera's chunk is not the last walk's, else when the
/// connectivities or the chunk entities changed and `interval` has passed since the last walk.
fn should_walk(
    walked: Option<(ChunkPos, u64)>,
    start: ChunkPos,
    revision: u64,
    entities_changed: bool,
    since_last: Duration,
    interval: Duration,
) -> bool {
    match walked {
        None => true,
        Some((from, _)) if from != start => true,
        Some((_, walked_revision)) => {
            (walked_revision != revision || entities_changed) && since_last >= interval
        }
    }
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

    /// Whether the land around a player in chunk `center` is in the scene: its chunk and the 26
    /// around it, each with its mesh or found to need none (an entry here says exactly that), or
    /// outside the world. At a view distance of `view` chunks under
    /// [`NEIGHBOURS_DRAWN_FROM`], the chunks beside it never get a mesh: its column alone.
    pub fn is_drawn_around(&self, center: ChunkPos, view: u8) -> bool {
        center
            .neighbourhood()
            .into_iter()
            .filter(|pos| view >= NEIGHBOURS_DRAWN_FROM || (pos.x, pos.z) == (center.x, center.z))
            .all(|pos| !pos.is_in_world() || self.faces.contains_key(&pos))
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
/// crossed from its open end. Keying the visits by (chunk, entry face) loses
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
    app.init_resource::<ChunkSight>()
        .init_resource::<super::meshing::MeshingSettings>()
        .add_systems(
            PostUpdate,
            hide_unseen_chunks
                .before(TransformSystems::Propagate)
                // That writes the cameras' sizes and matrices; this reads which one is active.
                .ambiguous_with(CameraUpdateSystems),
        );
    crate::session::reset_on_leave::<ChunkSight>(app);
}

/// Walks from the active 3D camera's chunk when [`should_walk`] says so, and shows exactly the
/// chunk entities the walk reaches; all of them when nothing is known of the camera's chunk. Never
/// one farther than it is drawn.
pub(crate) fn hide_unseen_chunks(
    mut sight: ResMut<'_, ChunkSight>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<Camera3d>>,
    entities: Res<'_, ChunkEntities>,
    settings: Res<'_, super::meshing::MeshingSettings>,
    time: Res<'_, Time<Real>>,
    // Never the interface's.
    mut visibility: Query<'_, '_, (&mut Visibility, Option<&DrawnUntil>), Without<Node>>,
) {
    if entities.is_changed() {
        sight.entities_changed = true;
    }
    let Some((_, camera)) = cameras.iter().find(|(camera, _)| camera.is_active) else {
        return;
    };
    let eye = camera.translation().floor();
    let start = game_voxel::BlockPos::new(eye.x as i32, eye.y as i32, eye.z as i32).chunk();
    let now = time.elapsed();
    let walk = should_walk(
        sight.walked,
        start,
        sight.revision,
        sight.entities_changed,
        now.saturating_sub(sight.last_walk),
        Duration::from_millis(u64::from(settings.sight_rewalk_ms)),
    );
    if !walk {
        return;
    }
    sight.walked = Some((start, sight.revision));
    sight.entities_changed = false;
    sight.last_walk = now;
    let seen = sight
        .get(start)
        .map(|_| reachable(start, |pos| sight.get(pos)));
    for (pos, entity) in entities.entities() {
        let Ok((mut current, until)) = visibility.get_mut(entity) else {
            continue;
        };
        let reached = seen.as_ref().is_none_or(|seen| seen.contains(&pos))
            && until.is_none_or(|until| until.reaches(pos, start));
        let wanted = if reached {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *current != wanted {
            *current = wanted;
        }
    }
}

#[cfg(test)]
mod tests;
