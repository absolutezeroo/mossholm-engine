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

use std::collections::HashMap;

use bevy::camera::primitives::{Aabb, Frustum};
use bevy::diagnostic::{Diagnostic, DiagnosticPath, Diagnostics, RegisterDiagnostic};
use bevy::prelude::*;
use game_sim::VoxelWorld;
use lightyear::prelude::Link;
use lightyear::prelude::client::Client;

use super::DebugSettings;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::grass::field::GrassField;
use crate::terrain::material::TerrainMaterial;
use crate::terrain::meshing::{MeshQueue, run_meshing};

/// Chunks in the mesh queue: pending, being meshed, meshed and waiting for upload.
pub const MESH_QUEUE: DiagnosticPath = DiagnosticPath::const_new("client/mesh/queue");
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
/// Vertices and triangles of every chunk mesh in the scene (drawn or not).
pub const MESH_VERTICES: DiagnosticPath = DiagnosticPath::const_new("client/mesh/vertices");
pub const MESH_TRIANGLES: DiagnosticPath = DiagnosticPath::const_new("client/mesh/triangles");
pub const CHUNKS_LOADED: DiagnosticPath = DiagnosticPath::const_new("client/chunks/loaded");
/// Chunks with a mesh entity (chunks with no visible face have none).
pub const CHUNKS_MESHED: DiagnosticPath = DiagnosticPath::const_new("client/chunks/meshed");
/// Chunk mesh entities visible (`ViewVisibility`) whose bounding box meets the frustum of an
/// active 3D camera this frame. Tested here because chunks opt out of Bevy's CPU culling when
/// the GPU culls them (`terrain::culling`): their `ViewVisibility` then only says they are not
/// hidden. The camera alone, not the shadow cascades, which see more (until P3 this counted
/// chunks visible from any view, cascades included).
pub const CHUNKS_VISIBLE: DiagnosticPath = DiagnosticPath::const_new("client/chunks/visible");
/// Vertices of every grass mesh in the scene (blades or cards, drawn or not,
/// `terrain::grass::field`), and the chunks that have one. Absent without grass (headless).
pub const GRASS_VERTICES: DiagnosticPath = DiagnosticPath::const_new("client/grass/vertices");
pub const GRASS_CHUNKS: DiagnosticPath = DiagnosticPath::const_new("client/grass/chunks");
/// Grass chunks whose blades their vertex budget cut (`GrassSettings::max_chunk_vertices`):
/// stacked grass layers. Above 0, that budget is what limits the grass.
pub const GRASS_CLAMPED: DiagnosticPath = DiagnosticPath::const_new("client/grass/clamped");
/// Grass meshes built since the start (a running total): within the frame of an edit or async.
/// A still camera over a still world keeps it flat; an edit adds one or two.
pub const GRASS_BUILDS: DiagnosticPath = DiagnosticPath::const_new("client/grass/builds");
/// Round-trip time and jitter of the link to the server (lightyear `Link::stats`), in ms.
pub const RTT: DiagnosticPath = DiagnosticPath::const_new("client/net/rtt");
pub const JITTER: DiagnosticPath = DiagnosticPath::const_new("client/net/jitter");

pub fn plugin(app: &mut App) {
    let history = app.world().resource::<DebugSettings>().graph_history;
    for (path, suffix) in [
        (MESH_QUEUE, ""),
        (MESH_UPLOADS, ""),
        (MESH_UPLOAD_MS, " ms"),
        (MESH_SKIPPED, ""),
        (MESH_VERTICES, ""),
        (MESH_TRIANGLES, ""),
        (CHUNKS_LOADED, ""),
        (CHUNKS_MESHED, ""),
        (CHUNKS_VISIBLE, ""),
        (GRASS_VERTICES, ""),
        (GRASS_CHUNKS, ""),
        (GRASS_CLAMPED, ""),
        (GRASS_BUILDS, ""),
        (RTT, " ms"),
        (JITTER, " ms"),
    ] {
        app.register_diagnostic(
            Diagnostic::new(path)
                .with_suffix(suffix)
                .with_max_history_length(history),
        );
    }
    app.add_systems(Update, measure.after(run_meshing))
        // `Last`: after this frame's mesh inserts (`Update`), their `AssetEvent`s (`PostUpdate`)
        // and visibility (`PostUpdate`), before the render world takes the vertex data.
        .add_systems(Last, measure_chunk_meshes);
}

fn measure(
    mut diagnostics: Diagnostics<'_, '_>,
    queue: Res<'_, MeshQueue>,
    world: Res<'_, VoxelWorld>,
    chunk_entities: Res<'_, ChunkEntities>,
    grass: Option<Res<'_, GrassField>>,
    links: Query<'_, '_, &Link, With<Client>>,
) {
    let (pending, in_flight, finished) = queue.counts();
    diagnostics.add_measurement(&MESH_QUEUE, || (pending + in_flight + finished) as f64);
    diagnostics.add_measurement(&MESH_UPLOADS, || queue.last_uploads() as f64);
    diagnostics.add_measurement(&MESH_UPLOAD_MS, || {
        queue.last_upload_time().as_secs_f64() * 1000.0
    });
    diagnostics.add_measurement(&MESH_SKIPPED, || queue.skipped() as f64);
    // ponytail: walks every loaded chunk each frame (a few µs for thousands); keep a count
    // in `VoxelWorld` if the loaded area grows much larger.
    diagnostics.add_measurement(&CHUNKS_LOADED, || world.chunk_positions().count() as f64);
    diagnostics.add_measurement(&CHUNKS_MESHED, || chunk_entities.len() as f64);
    if let Some(grass) = grass {
        diagnostics.add_measurement(&GRASS_VERTICES, || grass.vertices() as f64);
        diagnostics.add_measurement(&GRASS_CHUNKS, || grass.chunks() as f64);
        diagnostics.add_measurement(&GRASS_CLAMPED, || grass.clamped() as f64);
        diagnostics.add_measurement(&GRASS_BUILDS, || grass.builds() as f64);
    }
    if let Ok(link) = links.single() {
        diagnostics.add_measurement(&RTT, || link.stats.rtt.as_secs_f64() * 1000.0);
        diagnostics.add_measurement(&JITTER, || link.stats.jitter.as_secs_f64() * 1000.0);
    }
}

/// Size of one mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshSize {
    pub vertices: u64,
    pub triangles: u64,
}

impl MeshSize {
    /// `None` once the render world has taken the mesh's data: chunk meshes are
    /// `RenderAssetUsages::RENDER_WORLD` only, so the main world keeps no vertex after their
    /// extraction (`Mesh::take_gpu_data`, bevy_mesh 0.20.1).
    pub fn of(mesh: &Mesh) -> Option<Self> {
        let vertices = mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()?.len();
        let indices = mesh.try_indices_option().ok()?;
        // Chunk meshes are indexed triangle lists; a non-indexed list has one triangle per
        // three vertices.
        let triangles = indices.map_or(vertices, |indices| indices.len()) / 3;
        Some(Self {
            vertices: vertices as u64,
            triangles: triangles as u64,
        })
    }
}

/// The size of each mesh seen since it was added or last changed. The vertex data is gone
/// after extraction, so sizes are read on the frame of the `Added`/`Modified` event and kept.
#[derive(Default, Debug)]
pub struct MeshSizes(HashMap<AssetId<Mesh>, MeshSize>);

impl MeshSizes {
    /// Applies one asset event: (re)reads the size of an added or changed mesh, forgets a
    /// removed one. A mesh whose data is already gone keeps its last known size.
    pub fn apply(&mut self, event: &AssetEvent<Mesh>, meshes: &Assets<Mesh>) {
        match *event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                if let Some(size) = meshes.get(id).and_then(MeshSize::of) {
                    self.0.insert(id, size);
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                self.0.remove(&id);
            }
            AssetEvent::LoadedWithDependencies { .. } => {}
        }
    }

    pub fn get(&self, id: AssetId<Mesh>) -> Option<MeshSize> {
        self.0.get(&id).copied()
    }
}

/// Totals over the chunk mesh entities (those drawn with the terrain material; there are none
/// headless): vertices, triangles, and how many are in the camera's view ([`CHUNKS_VISIBLE`]).
fn measure_chunk_meshes(
    mut diagnostics: Diagnostics<'_, '_>,
    mut events: MessageReader<'_, '_, AssetEvent<Mesh>>,
    meshes: Res<'_, Assets<Mesh>>,
    chunks: Query<
        '_,
        '_,
        (
            &Mesh3d,
            &ViewVisibility,
            Option<&Aabb>,
            Option<&GlobalTransform>,
        ),
        With<MeshMaterial3d<TerrainMaterial>>,
    >,
    cameras: Query<'_, '_, (&Camera, &Frustum), With<Camera3d>>,
    mut sizes: Local<'_, MeshSizes>,
) {
    for event in events.read() {
        sizes.apply(event, &meshes);
    }
    let frusta: Vec<&Frustum> = cameras
        .iter()
        .filter(|(camera, _)| camera.is_active)
        .map(|(_, frustum)| frustum)
        .collect();
    let (mut total, mut visible) = (MeshSize::default(), 0_u64);
    for (mesh, visibility, aabb, transform) in &chunks {
        if let Some(size) = sizes.get(mesh.id()) {
            total.vertices += size.vertices;
            total.triangles += size.triangles;
        }
        visible += u64::from(visibility.get() && in_view(&frusta, aabb, transform));
    }
    diagnostics.add_measurement(&MESH_VERTICES, || total.vertices as f64);
    diagnostics.add_measurement(&MESH_TRIANGLES, || total.triangles as f64);
    diagnostics.add_measurement(&CHUNKS_VISIBLE, || visible as f64);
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
    use bevy::asset::RenderAssetUsages;
    use bevy::camera::CameraProjection;
    use bevy::diagnostic::{DiagnosticsPlugin, DiagnosticsStore};
    use bevy::mesh::Indices;
    use bevy::render::render_resource::PrimitiveTopology;

    use super::*;

    /// A chunk-like mesh: `quads` quads, 4 vertices and 6 indices each.
    fn quads(quads: usize) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0_f32; 3]; 4 * quads])
        .with_inserted_indices(Indices::U32(vec![0; 6 * quads]))
    }

    #[test]
    fn mesh_size_counts_vertices_and_triangles_until_extraction() {
        let mut mesh = quads(3);
        assert_eq!(
            MeshSize::of(&mesh),
            Some(MeshSize {
                vertices: 12,
                triangles: 6
            })
        );
        // What the render world's extraction does to a `RENDER_WORLD` mesh.
        mesh.take_gpu_data().unwrap();
        assert_eq!(MeshSize::of(&mesh), None);
    }

    #[test]
    fn sizes_follow_asset_events_and_survive_extraction() {
        let mut meshes = Assets::<Mesh>::default();
        let handle = meshes.add(quads(2));
        let id = handle.id();
        let mut sizes = MeshSizes::default();
        sizes.apply(&AssetEvent::Added { id }, &meshes);
        assert_eq!(sizes.get(id).map(|s| s.vertices), Some(8));

        // Extracted: the data is gone, the last size stays.
        meshes.get_mut(id).unwrap().take_gpu_data().unwrap();
        sizes.apply(&AssetEvent::Modified { id }, &meshes);
        assert_eq!(sizes.get(id).map(|s| s.vertices), Some(8));

        // Replaced in place (a remesh): read again.
        meshes.insert(id, quads(5)).unwrap();
        sizes.apply(&AssetEvent::Modified { id }, &meshes);
        assert_eq!(sizes.get(id).map(|s| s.triangles), Some(10));

        sizes.apply(&AssetEvent::Unused { id }, &meshes);
        assert_eq!(sizes.get(id), None);
    }

    fn value(app: &App, path: &DiagnosticPath) -> Option<f64> {
        app.world()
            .resource::<DiagnosticsStore>()
            .get(path)
            .and_then(Diagnostic::value)
    }

    #[test]
    fn chunk_totals_count_only_terrain_entities_and_visible_ones() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiagnosticsPlugin))
            .init_resource::<Assets<Mesh>>()
            .add_message::<AssetEvent<Mesh>>()
            .register_diagnostic(Diagnostic::new(MESH_VERTICES))
            .register_diagnostic(Diagnostic::new(MESH_TRIANGLES))
            .register_diagnostic(Diagnostic::new(CHUNKS_VISIBLE))
            .add_systems(Last, measure_chunk_meshes);
        let terrain = MeshMaterial3d::<TerrainMaterial>(Handle::default());
        let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
        let (a, b, other) = (
            meshes.add(quads(1)),
            meshes.add(quads(10)),
            meshes.add(quads(100)),
        );
        for handle in [&a, &b, &other] {
            app.world_mut()
                .write_message(AssetEvent::Added { id: handle.id() });
        }
        app.world_mut()
            .spawn((Mesh3d(a), terrain.clone(), ViewVisibility::VISIBLE));
        app.world_mut()
            .spawn((Mesh3d(b), terrain, ViewVisibility::HIDDEN));
        // Not a chunk (a character, say): left out.
        app.world_mut()
            .spawn((Mesh3d(other), ViewVisibility::VISIBLE));
        app.update();
        assert_eq!(value(&app, &MESH_VERTICES), Some(44.0));
        assert_eq!(value(&app, &MESH_TRIANGLES), Some(22.0));
        assert_eq!(value(&app, &CHUNKS_VISIBLE), Some(1.0));
    }

    /// With a 3D camera, a chunk behind it is not counted although its `ViewVisibility` says
    /// visible (as it always does under `NoCpuCulling`); with no active camera, the frustum
    /// cannot be told and `ViewVisibility` alone decides.
    #[test]
    fn visible_chunks_are_those_in_the_camera_frustum() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiagnosticsPlugin))
            .init_resource::<Assets<Mesh>>()
            .add_message::<AssetEvent<Mesh>>()
            .register_diagnostic(Diagnostic::new(MESH_VERTICES))
            .register_diagnostic(Diagnostic::new(MESH_TRIANGLES))
            .register_diagnostic(Diagnostic::new(CHUNKS_VISIBLE))
            .add_systems(Last, measure_chunk_meshes);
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
        for z in [-96.0, 64.0] {
            let at = Transform::from_xyz(-16.0, -16.0, z);
            app.world_mut().spawn((
                Mesh3d(Handle::default()),
                terrain.clone(),
                ViewVisibility::VISIBLE,
                chunk_box,
                at,
                GlobalTransform::from(at),
            ));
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
