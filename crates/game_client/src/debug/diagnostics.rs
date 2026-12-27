//! Client metrics in Bevy's `DiagnosticsStore`, under `client/...`, sampled once per frame:
//! the history the debug graphs plot and the agent channel's telemetry records.
//!
//! Bytes in/out are not measured yet: lightyear 0.31 counts them only with its `metrics`
//! feature, whose recorder is process-global (client and integrated server would mix in the
//! `game` binary, `research_notes/Debug tooling/agent_debug_channel.md`).
//!
//! GPU time per render pass comes from Bevy's `RenderDiagnosticsPlugin`, added by
//! `debug::plugin` when `DebugSettings::gpu_timings` is set, under `render/<pass>/elapsed_gpu`
//! (and `elapsed_cpu`) in ms.

use bevy::camera::primitives::{Aabb, Frustum};
use bevy::diagnostic::{Diagnostic, DiagnosticPath, Diagnostics, RegisterDiagnostic};
use bevy::prelude::*;
use game_profiler::PoolSnapshot;
use game_sim::VoxelWorld;
use lightyear::prelude::Link;
use lightyear::prelude::client::Client;

use super::DebugSettings;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::far::FarTiles;
use crate::terrain::material::TerrainMaterial;
use crate::terrain::meshing::{Ending, MESH_POOL, MESHES, MeshQueue, Reason, thrown_away};

/// Chunks in the mesh queue: pending, being meshed, meshed and waiting for upload.
pub const MESH_QUEUE: DiagnosticPath = DiagnosticPath::const_new("client/mesh/queue");
/// The same by state: waiting for a neighbour, ready for a thread, given to one, meshed and waiting
/// for upload.
pub const MESH_WAITING: DiagnosticPath = DiagnosticPath::const_new("client/mesh/waiting");
pub const MESH_READY: DiagnosticPath = DiagnosticPath::const_new("client/mesh/ready");
pub const MESH_IN_FLIGHT: DiagnosticPath = DiagnosticPath::const_new("client/mesh/in_flight");
pub const MESH_FINISHED: DiagnosticPath = DiagnosticPath::const_new("client/mesh/finished");
/// How much of the mesh threads' time was spent meshing over the last [`BUSY_WINDOW`], in percent.
pub const MESH_BUSY: DiagnosticPath = DiagnosticPath::const_new("client/mesh/busy");
/// Meshes put on screen, meshes made for nothing, and those shown again only because the light changed,
/// since the start (`meshing::MESHES`). Running totals.
pub const MESH_SHOWN: DiagnosticPath = DiagnosticPath::const_new("client/mesh/shown");
pub const MESH_THROWN_AWAY: DiagnosticPath = DiagnosticPath::const_new("client/mesh/thrown_away");
pub const MESH_RELIT: DiagnosticPath = DiagnosticPath::const_new("client/mesh/relit");
/// The shortest time the busy share is measured over: a frame is too short to say anything.
const BUSY_WINDOW: std::time::Duration = std::time::Duration::from_millis(100);
/// Meshes uploaded this frame (`meshing::MeshingSettings`: a time budget between a floor and
/// a ceiling of uploads).
pub const MESH_UPLOADS: DiagnosticPath = DiagnosticPath::const_new("client/mesh/uploads");
/// Main-thread milliseconds `run_meshing` spent on this frame's uploads (asset insert and
/// entity spawn: the Bevy mesh is built in the task; the GPU copy happens later, in the render
/// world).
pub const MESH_UPLOAD_MS: DiagnosticPath = DiagnosticPath::const_new("client/mesh/upload_ms");
/// Chunks found empty without a mesh task since the start (`meshing::known_empty`: all air,
/// buried opaque, outside the world), on the async and edit paths. A running total, so
/// sampled telemetry loses none.
pub const MESH_SKIPPED: DiagnosticPath = DiagnosticPath::const_new("client/mesh/skipped");
/// Vertices and triangles of every chunk mesh in the scene (drawn or not), kept by
/// `ChunkEntities` as meshes are put in the scene or removed.
pub const MESH_VERTICES: DiagnosticPath = DiagnosticPath::const_new("client/mesh/vertices");
pub const MESH_TRIANGLES: DiagnosticPath = DiagnosticPath::const_new("client/mesh/triangles");
/// What those meshes are made of (`chunks::Makeup`, ADR 0090): vertices on the grid of the blocks,
/// meshes that have others too, indices, and those of them that take 4 bytes.
pub const MESH_ON_THE_GRID: DiagnosticPath = DiagnosticPath::const_new("client/mesh/on_the_grid");
pub const MESH_MIXED: DiagnosticPath = DiagnosticPath::const_new("client/mesh/mixed");
pub const MESH_INDICES: DiagnosticPath = DiagnosticPath::const_new("client/mesh/indices");
pub const MESH_WIDE_INDICES: DiagnosticPath = DiagnosticPath::const_new("client/mesh/wide_indices");
pub const CHUNKS_LOADED: DiagnosticPath = DiagnosticPath::const_new("client/chunks/loaded");
/// Chunks with a mesh entity (chunks with no visible face have none).
pub const CHUNKS_MESHED: DiagnosticPath = DiagnosticPath::const_new("client/chunks/meshed");
/// Chunk mesh entities visible (`ViewVisibility`) whose bounding box meets the frustum of an
/// active 3D camera, tested a slice per frame and published once per
/// `DebugSettings::visible_chunks_frames` frames (so the count mixes those frames). Tested here because chunks opt out of Bevy's CPU culling when
/// the GPU culls them (`terrain::culling`): their `ViewVisibility` then only says they are not
/// hidden. The camera alone, not the shadow cascades, which see more (until P3 this counted
/// chunks visible from any view, cascades included).
pub const CHUNKS_VISIBLE: DiagnosticPath = DiagnosticPath::const_new("client/chunks/visible");
/// Far view tiles held (ADR 0046), meshed (their mesh in the scene, with or without faces),
/// slice entities and the vertices of their meshes: counters kept by `FarTiles`, no walk.
pub const FAR_TILES: DiagnosticPath = DiagnosticPath::const_new("client/far/tiles");
pub const FAR_MESHED: DiagnosticPath = DiagnosticPath::const_new("client/far/meshed");
pub const FAR_ENTITIES: DiagnosticPath = DiagnosticPath::const_new("client/far/entities");
pub const FAR_VERTICES: DiagnosticPath = DiagnosticPath::const_new("client/far/vertices");
/// Round-trip time and jitter of the link to the server (lightyear `Link::stats`), in ms.
pub const RTT: DiagnosticPath = DiagnosticPath::const_new("client/net/rtt");
pub const JITTER: DiagnosticPath = DiagnosticPath::const_new("client/net/jitter");

pub fn plugin(app: &mut App) {
    let history = app.world().resource::<DebugSettings>().graph_history;
    for (path, suffix) in [
        (MESH_QUEUE, ""),
        (MESH_WAITING, ""),
        (MESH_READY, ""),
        (MESH_IN_FLIGHT, ""),
        (MESH_FINISHED, ""),
        (MESH_BUSY, " %"),
        (MESH_SHOWN, ""),
        (MESH_THROWN_AWAY, ""),
        (MESH_RELIT, ""),
        (MESH_UPLOADS, ""),
        (MESH_UPLOAD_MS, " ms"),
        (MESH_SKIPPED, ""),
        (MESH_VERTICES, ""),
        (MESH_TRIANGLES, ""),
        (MESH_ON_THE_GRID, ""),
        (MESH_MIXED, ""),
        (MESH_INDICES, ""),
        (MESH_WIDE_INDICES, ""),
        (CHUNKS_LOADED, ""),
        (CHUNKS_MESHED, ""),
        (CHUNKS_VISIBLE, ""),
        (FAR_TILES, ""),
        (FAR_MESHED, ""),
        (FAR_ENTITIES, ""),
        (FAR_VERTICES, ""),
        (RTT, " ms"),
        (JITTER, " ms"),
    ] {
        app.register_diagnostic(
            Diagnostic::new(path)
                .with_suffix(suffix)
                .with_max_history_length(history),
        );
    }
    app.add_systems(Update, measure.in_set(crate::schedule::ClientSet::Debug))
        // `Last`: after this frame's mesh inserts (`Update`) and visibility and bounds
        // (`PostUpdate`).
        .add_systems(Last, measure_chunk_meshes);
}

pub(super) fn measure(
    mut diagnostics: Diagnostics<'_, '_>,
    queue: Res<'_, MeshQueue>,
    world: Res<'_, VoxelWorld>,
    chunk_entities: Res<'_, ChunkEntities>,
    far: Option<Res<'_, FarTiles>>,
    links: Query<'_, '_, &Link, With<Client>>,
    mut pool: Local<'_, Option<PoolSnapshot>>,
) {
    let (pending, in_flight, finished) = queue.counts();
    diagnostics.add_measurement(&MESH_QUEUE, || (pending + in_flight + finished) as f64);
    for (path, chunks) in [
        (&MESH_WAITING, queue.waiting_len()),
        (&MESH_READY, pending),
        (&MESH_IN_FLIGHT, in_flight),
        (&MESH_FINISHED, finished),
    ] {
        diagnostics.add_measurement(path, || chunks as f64);
    }
    diagnostics.add_measurement(&MESH_SHOWN, || MESHES.ended_as(Ending::Shown as u8) as f64);
    diagnostics.add_measurement(&MESH_THROWN_AWAY, || thrown_away() as f64);
    diagnostics.add_measurement(&MESH_RELIT, || {
        MESHES.counted(Reason::Light as u8, Ending::Shown as u8) as f64
    });
    let counts = MESH_POOL.counts();
    let since = pool.as_ref().map(|older| counts.since(older));
    if since
        .as_ref()
        .is_none_or(|since| u128::from(since.at) >= BUSY_WINDOW.as_nanos())
    {
        if let Some(since) = since {
            diagnostics.add_measurement(&MESH_BUSY, || since.busy_share() * 100.0);
        }
        *pool = Some(counts);
    }
    diagnostics.add_measurement(&MESH_UPLOADS, || queue.last_uploads() as f64);
    diagnostics.add_measurement(&MESH_UPLOAD_MS, || {
        queue.last_upload_time().as_secs_f64() * 1000.0
    });
    diagnostics.add_measurement(&MESH_SKIPPED, || queue.skipped() as f64);
    diagnostics.add_measurement(&CHUNKS_LOADED, || world.len() as f64);
    diagnostics.add_measurement(&CHUNKS_MESHED, || chunk_entities.len() as f64);
    if let Some(far) = far {
        diagnostics.add_measurement(&FAR_TILES, || far.len() as f64);
        diagnostics.add_measurement(&FAR_MESHED, || far.meshed() as f64);
        diagnostics.add_measurement(&FAR_ENTITIES, || far.entities() as f64);
        diagnostics.add_measurement(&FAR_VERTICES, || far.totals().vertices as f64);
    }
    if let Ok(link) = links.single() {
        diagnostics.add_measurement(&RTT, || link.stats.rtt.as_secs_f64() * 1000.0);
        diagnostics.add_measurement(&JITTER, || link.stats.jitter.as_secs_f64() * 1000.0);
    }
}

/// The `client/chunks/visible` count in progress: the frame within the cycle, and the chunks
/// of the slices tested so far found in view.
#[derive(Default, Debug)]
struct VisibleCount {
    frame: u32,
    partial: u64,
}

/// Totals over the chunk meshes, and how many are in the camera's view ([`CHUNKS_VISIBLE`]).
/// The totals are kept by `ChunkEntities` as meshes come and go (no walk). The view test is
/// spread over `DebugSettings::visible_chunks_frames` frames: each frame tests the chunk
/// entities whose index falls in that frame's slice, and the sum is published once every
/// slice has been tested (stage 3 of
/// `research_notes/Rendering performance/view_distance_scaling.md`: testing every chunk every
/// frame cost ~0.5 ms at view distance 32). The terrain entities are those drawn with the
/// terrain material (none headless).
fn measure_chunk_meshes(
    mut diagnostics: Diagnostics<'_, '_>,
    chunk_entities: Res<'_, ChunkEntities>,
    settings: Res<'_, DebugSettings>,
    chunks: Query<
        '_,
        '_,
        (&ViewVisibility, Option<&Aabb>, Option<&GlobalTransform>),
        With<MeshMaterial3d<TerrainMaterial>>,
    >,
    cameras: Query<'_, '_, (&Camera, &Frustum), With<Camera3d>>,
    mut visible: Local<'_, VisibleCount>,
) {
    let total = chunk_entities.totals();
    diagnostics.add_measurement(&MESH_VERTICES, || total.vertices as f64);
    diagnostics.add_measurement(&MESH_TRIANGLES, || total.triangles as f64);
    let makeup = chunk_entities.makeup();
    for (path, count) in [
        (&MESH_ON_THE_GRID, makeup.on_the_grid),
        (&MESH_MIXED, makeup.mixed),
        (&MESH_INDICES, makeup.indices),
        (&MESH_WIDE_INDICES, makeup.wide_indices),
    ] {
        diagnostics.add_measurement(path, || count as f64);
    }

    let slices = settings.visible_chunks_frames.max(1);
    let slice = visible.frame % slices;
    let frusta: Vec<&Frustum> = cameras
        .iter()
        .filter(|(camera, _)| camera.is_active)
        .map(|(_, frustum)| frustum)
        .collect();
    // Only this frame's slice of the chunk entities: never a walk of all of them (the
    // crate's rule; ~0.5 to 1 ms a frame at view distance 32).
    let this_slice = chunk_entities.slice(slice as usize, slices as usize);
    // An entity the query does not match (a chunk despawned this frame) is skipped.
    for (visibility, aabb, transform) in chunks.iter_many(this_slice).flatten() {
        visible.partial += u64::from(visibility.get() && in_view(&frusta, aabb, transform));
    }
    visible.frame = (slice + 1) % slices;
    if visible.frame == 0 {
        let count = std::mem::take(&mut visible.partial);
        diagnostics.add_measurement(&CHUNKS_VISIBLE, || count as f64);
    }
}

/// Whether a box meets one of `frusta`, by Bevy's own test (`check_visibility_cpu_culling`,
/// bevy_camera 0.20.1: near plane tested, far plane not). True when it cannot be told: no
/// camera (headless), or no bounds yet (`calculate_bounds` adds them in `PostUpdate`).
fn in_view(frusta: &[&Frustum], aabb: Option<&Aabb>, transform: Option<&GlobalTransform>) -> bool {
    let (Some(aabb), Some(transform)) = (aabb, transform) else {
        return true;
    };
    let world_from_local = transform.affine();
    frusta.is_empty()
        || frusta
            .iter()
            .any(|frustum| frustum.intersects_obb(aabb, &world_from_local, true, false))
}

#[cfg(test)]
mod tests {
    use bevy::camera::CameraProjection;
    use bevy::diagnostic::{DiagnosticsPlugin, DiagnosticsStore};

    use super::*;
    use crate::terrain::chunks::MeshSize;

    fn value(app: &App, path: &DiagnosticPath) -> Option<f64> {
        app.world()
            .resource::<DiagnosticsStore>()
            .get(path)
            .and_then(Diagnostic::value)
    }

    /// An app with only `measure_chunk_meshes`, the view counted over `frames` frames.
    fn app(frames: u32) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiagnosticsPlugin))
            .init_resource::<ChunkEntities>()
            .insert_resource(DebugSettings {
                visible_chunks_frames: frames,
                ..DebugSettings::default()
            })
            .register_diagnostic(Diagnostic::new(MESH_VERTICES))
            .register_diagnostic(Diagnostic::new(MESH_TRIANGLES))
            .register_diagnostic(Diagnostic::new(CHUNKS_VISIBLE))
            .add_systems(Last, measure_chunk_meshes);
        app
    }

    /// Spawns `bundle` as chunk `x`'s mesh entity, recorded in `ChunkEntities` as
    /// `ChunkMeshes::apply` does.
    fn spawn_chunk(app: &mut App, x: i32, bundle: impl Bundle) {
        let entity = app.world_mut().spawn(bundle).id();
        app.world_mut().resource_mut::<ChunkEntities>().insert(
            (
                game_voxel::ChunkPos::new(x, 0, 0),
                crate::terrain::chunks::Bucket::Opaque,
            ),
            entity,
            Handle::default(),
            MeshSize::default(),
        );
    }

    #[test]
    fn visible_counts_only_terrain_entities_that_are_visible() {
        let mut app = app(1);
        let terrain = MeshMaterial3d::<TerrainMaterial>(Handle::default());
        spawn_chunk(&mut app, 0, (terrain.clone(), ViewVisibility::VISIBLE));
        spawn_chunk(&mut app, 1, (terrain, ViewVisibility::HIDDEN));
        // Not a chunk (a character, say), even recorded by mistake: the query leaves it out.
        spawn_chunk(&mut app, 2, ViewVisibility::VISIBLE);
        app.update();
        assert_eq!(value(&app, &CHUNKS_VISIBLE), Some(1.0));
        assert_eq!(value(&app, &MESH_VERTICES), Some(0.0), "no chunk mesh yet");
    }

    /// Spread over 4 frames: nothing published before the 4th, then every chunk counted
    /// once, and the next cycle starts from zero.
    #[test]
    fn visible_chunks_are_counted_a_slice_per_frame() {
        let mut app = app(4);
        let terrain = MeshMaterial3d::<TerrainMaterial>(Handle::default());
        for x in 0..10 {
            spawn_chunk(&mut app, x, (terrain.clone(), ViewVisibility::VISIBLE));
        }
        for _ in 0..3 {
            app.update();
            assert_eq!(value(&app, &CHUNKS_VISIBLE), None);
        }
        app.update();
        assert_eq!(value(&app, &CHUNKS_VISIBLE), Some(10.0));
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(value(&app, &CHUNKS_VISIBLE), Some(10.0), "not accumulated");
    }

    /// With a 3D camera, a chunk behind it is not counted although its `ViewVisibility` says
    /// visible (as it always does under `NoCpuCulling`); with no active camera, the frustum
    /// cannot be told and `ViewVisibility` alone decides.
    #[test]
    fn visible_chunks_are_those_in_the_camera_frustum() {
        let mut app = app(1);
        // At the origin, looking north (-Z), Bevy's default perspective (45°, far 1000).
        let eye = Transform::default();
        let frustum = PerspectiveProjection::default().compute_frustum(&GlobalTransform::from(eye));
        let camera = app
            .world_mut()
            .spawn((Camera3d::default(), frustum, eye))
            .id();
        let chunk_box = Aabb::from_min_max(Vec3::ZERO, Vec3::splat(32.0));
        let terrain = MeshMaterial3d::<TerrainMaterial>(Handle::default());
        // Two chunks centred on the view axis, 80 blocks ahead and 80 behind.
        for (x, z) in [(0, -96.0), (1, 64.0)] {
            let at = Transform::from_xyz(-16.0, -16.0, z);
            spawn_chunk(
                &mut app,
                x,
                (
                    Mesh3d(Handle::default()),
                    terrain.clone(),
                    ViewVisibility::VISIBLE,
                    chunk_box,
                    at,
                    GlobalTransform::from(at),
                ),
            );
        }
        app.update();
        assert_eq!(value(&app, &CHUNKS_VISIBLE), Some(1.0));

        app.world_mut()
            .get_mut::<Camera>(camera)
            .expect("a Camera3d requires a Camera")
            .is_active = false;
        app.update();
        assert_eq!(
            value(&app, &CHUNKS_VISIBLE),
            Some(2.0),
            "no active camera: not told"
        );
    }
}
