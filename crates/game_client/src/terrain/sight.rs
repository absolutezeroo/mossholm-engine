//! Cave culling (roadmap P8, caves step C5 of `docs/specs/caves.md`; Tommaso Checchi's
//! "Advanced Cave Culling", 2014): chunk meshes no sight line from the camera can reach are
//! hidden. Each chunk's [`FaceConnectivity`] (which of its faces see each other through its
//! cells, computed with its mesh, off the main thread) is kept in [`ChunkSight`]; when the
//! camera changes chunk (at once) or chunks changed (at most every
//! `MeshingSettings::sight_rewalk_ms`: while streaming they change every frame, and a walk at
//! view distance 32 cost 4.5 ms by look-ups), a walk from the camera's chunk
//! crosses into a neighbour through a face only if the chunk it leaves connects the face it
//! entered by to that one, and never back toward a direction already taken; the chunk entities
//! it does not reach are hidden. The camera's own chunk and its face neighbours are always
//! reached. From a chunk nothing is known of (above or below the world, past the loaded chunks,
//! not meshed yet) sight may go anywhere: nothing is hidden. The walk is done in the frame, so that
//! a chunk just come into sight is drawn at once; it reads the chunks laid flat in a box
//! ([`Around`]), not by look-ups. The same walk hides what is only
//! drawn up to a distance (a chunk's free models, [`DrawnUntil`]). Client only: nothing is sent or
//! decided.

use std::time::Duration;

use bevy::platform::collections::HashMap;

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

/// How far from the camera's chunk a walk goes, in chunks each way: past the largest view distance
/// (32) and what the server keeps beyond it, with the player seen from a free camera. Farther than
/// that, nothing is hidden.
const FARTHEST_WALKED: i32 = 48;

/// In [`Around`], a chunk nothing is known of: no [`FaceConnectivity`] has this bit.
const UNKNOWN: u16 = 1 << 15;

/// The bit of [`Seen`]'s chunks that says the walk began there: no face has it.
const START: u8 = 1 << 7;

/// A box of chunks laid flat, one value a chunk: a walk looks at each chunk up to six times, and a
/// place in a list costs far less than a look-up by position.
struct Around<T> {
    low: ChunkPos,
    /// Chunks along x, y and z.
    size: [i32; 3],
    values: Vec<T>,
}

impl<T: Copy> Around<T> {
    /// The box from `low` to `high`, both in it, all `value`.
    fn filled(low: ChunkPos, high: ChunkPos, value: T) -> Self {
        let size = [high.x - low.x + 1, high.y - low.y + 1, high.z - low.z + 1];
        let volume = size
            .iter()
            .map(|&side| usize::try_from(side).unwrap_or(0))
            .product();
        Self {
            low,
            size,
            values: vec![value; volume],
        }
    }

    /// The place of `pos` in the list; `None` outside the box.
    fn index(&self, pos: ChunkPos) -> Option<usize> {
        let [x, y, z] = [pos.x - self.low.x, pos.y - self.low.y, pos.z - self.low.z];
        let [width, height, depth] = self.size;
        let inside = (0..width).contains(&x) && (0..height).contains(&y) && (0..depth).contains(&z);
        inside
            .then(|| usize::try_from(x + width * (z + depth * y)).ok())
            .flatten()
    }

    /// From a chunk's place to that of the chunk across `face`, inside the box.
    fn step(&self, face: Face) -> isize {
        let [dx, dy, dz] = face.offset();
        let [width, _, depth] = self.size;
        // At most a layer of the box: it fits.
        isize::try_from(dx + width * (dz + depth * dy)).unwrap_or(0)
    }

    fn get(&self, pos: ChunkPos) -> Option<T> {
        self.values.get(self.index(pos)?).copied()
    }
}

/// The chunks a walk reached ([`reachable`]).
pub struct Seen {
    start: ChunkPos,
    /// By which faces each chunk was entered: 0, not reached.
    reached: Around<u8>,
}

impl Seen {
    /// Whether sight reaches chunk `pos`, or may: a chunk too far to have been walked to.
    pub fn contains(&self, pos: &ChunkPos) -> bool {
        self.reached.get(*pos).map_or_else(
            || !is_walked(self.start, *pos),
            |entered_by| entered_by != 0,
        )
    }
}

/// Whether a walk from `start` goes as far as `pos` ([`FARTHEST_WALKED`]).
fn is_walked(start: ChunkPos, pos: ChunkPos) -> bool {
    [pos.x - start.x, pos.y - start.y, pos.z - start.z]
        .iter()
        .all(|away| away.abs() <= FARTHEST_WALKED)
}

/// The chunks a sight line from `start` can reach through the chunks of `known`, each with its
/// connectivity: `start` and every chunk reached by crossing a face the chunk left connects
/// to the face it was entered by, never in the direction opposite to one already taken.
///
/// A chunk is crossed once per face it is entered by, not once in all: what it lets through
/// depends on that face, so a tunnel first reached through its closed side must still be
/// crossed from its open end. Keying the visits by (chunk, entry face) loses
/// nothing: since sight never turns back, each axis is taken in one sign only, so the
/// directions taken on the way to a chunk follow from its offset to `start`.
pub fn reachable(
    start: ChunkPos,
    known: impl Iterator<Item = (ChunkPos, FaceConnectivity)> + Clone,
) -> Seen {
    let known = known.filter(|&(pos, _)| is_walked(start, pos));
    let (mut low, mut high) = (start, start);
    for (pos, _) in known.clone() {
        low = ChunkPos::new(low.x.min(pos.x), low.y.min(pos.y), low.z.min(pos.z));
        high = ChunkPos::new(high.x.max(pos.x), high.y.max(pos.y), high.z.max(pos.z));
    }
    // One more all around: what sight reaches past the last chunk known is seen, not crossed.
    let (low, high) = (low.offset(-1, -1, -1), high.offset(1, 1, 1));
    let mut faces = Around::filled(low, high, UNKNOWN);
    for (pos, connectivity) in known {
        if let Some(place) = faces.index(pos).and_then(|at| faces.values.get_mut(at)) {
            *place = connectivity.bits();
        }
    }
    // The faces each chunk was entered by, as `1 << Face`; `start`, entered by none, has a bit of
    // its own. A chunk with a bit is seen.
    let mut reached = Around::filled(low, high, 0_u8);
    let steps = Face::ALL.map(|face| (face, reached.step(face)));
    // (the place of the chunk, the face it was entered by, the directions taken so far as
    // `1 << Face`). The order says nothing: what is taken on the way to a chunk is always the same.
    let mut left = Vec::new();
    if let Some(at) = reached.index(start) {
        reached.values[at] = START;
        left.push((at, None::<Face>, 0_u8));
    }
    while let Some((at, entered, taken)) = left.pop() {
        let bits = faces.values[at];
        // Only a chunk known is crossed, and the box holds what is around each of them: a step from
        // one stays in it.
        if bits == UNKNOWN {
            continue;
        }
        let faces = FaceConnectivity::from_bits(bits);
        for (face, step) in steps {
            let entry = face.opposite();
            if taken & (1 << entry as u8) != 0
                || entered.is_some_and(|entered| !faces.connects(entered, face))
            {
                continue;
            }
            let next = at.wrapping_add_signed(step);
            let entered_by = &mut reached.values[next];
            if *entered_by & (1 << entry as u8) == 0 {
                *entered_by |= 1 << entry as u8;
                left.push((next, Some(entry), taken | 1 << face as u8));
            }
        }
    }
    Seen { start, reached }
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
    crate::session::land::reset_with_land::<ChunkSight>(app);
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
    let seen = sight.get(start).map(|_| {
        let known = sight.faces.iter().map(|(&pos, &faces)| (pos, faces));
        reachable(start, known)
    });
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
