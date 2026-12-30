//! The faces of a chunk that look away from the eye are not sent to the graphics card: an eye west
//! of a chunk sees none of its east sides. The card would leave them out by itself, but only once
//! it has worked out their corners, and the terrain costs its corners (`DESIGN.md`, "What a vertex
//! hands on"). The picture is the same ([`VideoSettings::skip_turned`] turns it off).
//!
//! A chunk stays one mesh and one entity. Its indices are put so that what an eye can see is one
//! run of them ([`order`]), and here the render world is told which: Bevy keeps, for every mesh it
//! draws, where its indices begin and how many there are ([`MeshInputUniform`]), from which the
//! card writes its own table of draws. Bevy writes the whole mesh there each time it extracts the
//! entity; [`show_runs`] then puts the run in its place, for the chunks extracted in the frame and,
//! when an eye goes from a chunk to the next, for those whose run that changes.
//!
//! A chunk this misses is drawn whole, some faces twice: slower, and the same picture. So only
//! opaque and cutout faces are put so, never what is blended; and only while the card builds the
//! instances itself, or nothing would choose a run.

pub mod order;

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoCpuCulling;
use bevy::mesh::MeshTag;
use bevy::pbr::{
    MeshInputUniform, MeshUniform, MeshesToReextractNextFrame, PreviousGlobalTransform,
    RenderMeshInstances, collect_meshes_for_gpu_building,
};
use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::BatchedInstanceBuffers;
use bevy::render::mesh::allocator::MeshAllocator;
use bevy::render::sync_world::{MainEntity, MainEntityHashMap, MainEntityHashSet};
use bevy::render::view::ExtractedView;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use game_voxel::{CHUNK_SIZE, ChunkPos};

use self::order::{Runs, Seen};
use crate::video_options::VideoSettings;

/// The meshes of the chunks are put in runs. Absent without a window, and when the player turned
/// it off before the game started.
#[derive(Resource, Clone, Copy, Debug)]
pub struct SkipsTurned;

/// On the entity of a chunk's mesh whose indices are in runs: where each ends.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub chunk: ChunkPos,
    pub runs: Runs,
}

impl Sides {
    fn seen_by(&self, eyes: Eyes) -> Seen {
        let ChunkPos { x, y, z } = self.chunk;
        Seen::of(eyes.low, eyes.high, [x, y, z])
    }
}

/// The chunks the cameras are in: the lowest and the highest along each axis, one camera as a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Eyes {
    low: [i32; 3],
    high: [i32; 3],
}

impl Eyes {
    /// One that sees every side of everything.
    const EVERYWHERE: Self = Self {
        low: [i32::MIN; 3],
        high: [i32::MAX; 3],
    };

    fn at(place: Vec3) -> Self {
        // A number too large stays at the end of the range, one that is none is 0.
        let chunk = (place / CHUNK_SIZE as f32).floor().to_array();
        let chunk = chunk.map(|c| c as i32);
        Self {
            low: chunk,
            high: chunk,
        }
    }

    fn of(view: &ExtractedView) -> Self {
        // In a view without perspective a side can be seen from behind its plane.
        if view.clip_from_view.w_axis.w == 1.0 {
            return Self::EVERYWHERE;
        }
        Self::at(view.world_from_view.translation())
    }

    fn and(self, other: Self) -> Self {
        Self {
            low: std::array::from_fn(|axis| self.low[axis].min(other.low[axis])),
            high: std::array::from_fn(|axis| self.high[axis].max(other.high[axis])),
        }
    }
}

/// The render world's: every chunk whose indices are in runs.
#[derive(Resource, Default)]
struct Turned {
    sides: MainEntityHashMap<Sides>,
    /// Those whose run is to be given.
    stale: MainEntityHashSet,
    /// Where the eyes were when the others got theirs.
    eyes: Option<Eyes>,
}

impl Turned {
    /// The eyes are at `eyes`: what they see otherwise than before is to be given its run again.
    fn look_from(&mut self, eyes: Eyes) {
        let before = self.eyes.replace(eyes);
        if before == Some(eyes) {
            return;
        }
        for (&entity, sides) in &self.sides {
            if before.is_none_or(|before| sides.seen_by(before) != sides.seen_by(eyes)) {
                self.stale.insert(entity);
            }
        }
    }
}

/// Windowed app only: needs the render sub-app.
pub fn plugin(app: &mut App) {
    // Read once: a mesh keeps the order it was built in.
    let wanted = app
        .world()
        .get_resource::<VideoSettings>()
        .is_none_or(|settings| settings.skip_turned);
    if !wanted {
        return;
    }
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<Turned>()
        .add_systems(ExtractSchedule, extract_sides)
        .add_systems(
            Render,
            show_runs
                .in_set(RenderSystems::PrepareMeshes)
                .after(collect_meshes_for_gpu_building),
        );
    app.insert_resource(SkipsTurned);
}

/// What makes Bevy write a chunk's instance anew, whole (`extract_meshes_for_gpu_building`,
/// bevy_pbr 0.20.1), among what a chunk's entity has.
type Rewritten = Or<(
    Changed<Sides>,
    Changed<ViewVisibility>,
    Changed<GlobalTransform>,
    Changed<PreviousGlobalTransform>,
    Changed<Aabb>,
    Changed<Mesh3d>,
    Changed<MeshTag>,
    Changed<NoCpuCulling>,
)>;

fn extract_sides(
    mut turned: ResMut<'_, Turned>,
    rewritten: Extract<'_, '_, Query<'_, '_, (Entity, &Sides), Rewritten>>,
    all: Extract<'_, '_, Query<'_, '_, &Sides>>,
    mut gone: Extract<'_, '_, RemovedComponents<'_, '_, Sides>>,
    mut untagged: Extract<'_, '_, RemovedComponents<'_, '_, MeshTag>>,
) {
    let turned = &mut *turned;
    for entity in gone.read() {
        turned.sides.remove(&MainEntity::from(entity));
    }
    for (entity, &sides) in &rewritten {
        let entity = MainEntity::from(entity);
        turned.sides.insert(entity, sides);
        turned.stale.insert(entity);
    }
    for entity in untagged.read() {
        if all.contains(entity) {
            turned.stale.insert(MainEntity::from(entity));
        }
    }
}

/// See the module. Once Bevy has written the instances of the frame, before they go to the card.
fn show_runs(
    mut turned: ResMut<'_, Turned>,
    views: Query<'_, '_, &ExtractedView, With<Camera3d>>,
    instances: Res<'_, RenderMeshInstances>,
    allocator: Res<'_, MeshAllocator>,
    waiting: Option<Res<'_, MeshesToReextractNextFrame>>,
    buffers: Option<Res<'_, BatchedInstanceBuffers<MeshUniform, MeshInputUniform>>>,
) {
    let Some(eyes) = views.iter().map(Eyes::of).reduce(Eyes::and) else {
        return;
    };
    // Without them Bevy builds the instances on the processor, and no mesh is in runs.
    let (Some(waiting), Some(buffers)) = (waiting, buffers) else {
        return;
    };
    let turned = &mut *turned;
    turned.look_from(eyes);
    let sides = &turned.sides;
    // Kept for the next frame: those Bevy has not written yet.
    turned.stale.retain(|entity| {
        let Some(sides) = sides.get(entity) else {
            return false;
        };
        let later = waiting.contains(entity);
        // Hidden: extracted again once shown.
        let Some(instance) = instances.render_mesh_queue_data(*entity) else {
            return later;
        };
        // The mesh on the card may still be the one before.
        let Some(whole) = allocator
            .mesh_index_slice(&instance.mesh_asset_id())
            .map(|slice| slice.range)
            .filter(|range| range.len() == sides.runs.total() as usize)
        else {
            return true;
        };
        let run = sides.runs.shown(sides.seen_by(eyes));
        let input = &buffers.current_input_buffer;
        let index = instance.current_uniform_index.0;
        let mut uniform = input.get_unchecked(index);
        let (first, count) = (whole.start + run.start, run.end - run.start);
        if (uniform.first_index_index, uniform.index_count) != (first, count) {
            uniform.first_index_index = first;
            uniform.index_count = count;
            input.set(index, uniform);
        }
        later
    });
}

#[cfg(test)]
pub(super) mod gpu_tests;

#[cfg(test)]
mod tests;
