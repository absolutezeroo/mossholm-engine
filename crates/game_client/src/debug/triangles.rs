//! Where the triangles go: F3+T shows a panel of what is drawn, by distance, by pass and by block,
//! what merging saves and what shading keeps from merging; F3+Y colours each chunk by how much it
//! draws, blue to red. What makes a forest or a block heavy is then seen at once.
//!
//! The sizes of the meshes are known (`ChunkEntities`); which block draws what is counted apart, on
//! background threads, by meshing the chunks in view once more ([`ChunkCounter`]). No frame walks
//! every chunk: each takes a slice of them, and a report is told once they have all come
//! (`DebugSettings::triangle_frames`). So a report mixes those frames, and the blocks of a new view
//! come in over a few seconds; how many chunks are counted is told beside them.
//!
//! The heat is a number each chunk's entities carry (`MeshTag`), written when it changes, and a
//! variant of the terrain's pipelines (`TerrainExtension::heat`): off, neither the card nor the
//! chunks bear anything of it.

pub mod lines;
pub mod report;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bevy::camera::primitives::{Aabb, Frustum};
use bevy::diagnostic::{DiagnosticPath, DiagnosticsStore};
use bevy::math::{Affine3A, Vec3A};
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use bevy::tasks::{Task, futures::check_ready};
use game_sim::Blocks;
use game_voxel::{CHUNK_SIZE, ChunkPos};

use crate::coords::chunk_origin;
use crate::debug_options::{DebugAction, DebugSettings};
use crate::terrain::chunks::{
    ChunkCounter, ChunkEntities, ChunkMaterial, Counted, CutoutMaterial, MeshSize, TerrainChunk,
    TranslucentMaterial,
};
use crate::terrain::far::FarTiles;
use crate::terrain::material::TerrainMaterial;

use lines::report_lines;
use report::{Pass, Tally, TriangleReport};

/// The passes that draw the land, as the card's own counters name them (`render/<pass>/...`), the
/// first being `terrain::covered`'s, there only while it skips what is hidden.
const PASSES: [(&str, &str); 3] = [
    ("opaque, seen before", "opaque_pass_seen_before"),
    ("opaque, the others", "main_opaque_pass_3d"),
    ("blended", "main_transparent_pass_3d"),
];

/// A counter of the card older than this is one of a pass no longer drawn.
const STALE: Duration = Duration::from_secs(1);

/// The steps of the heat, 0 being a chunk without any.
const HEAT_STEPS: u64 = 255;

/// The triangles' panel and heat map, and what they have counted.
#[derive(Resource, Default)]
pub struct Triangles {
    shown: bool,
    heat: bool,
    /// By chunk, with the size of its meshes then: counted again once it changes.
    counted: HashMap<ChunkPos, (MeshSize, Counted)>,
    counting: Vec<Counting>,
    /// The slice of the chunks this frame takes, and what the ones before it found.
    slice: usize,
    tally: Tally,
    /// How many reports were made, so that each is written once.
    told: u64,
    report: Option<TriangleReport>,
}

/// A chunk being counted, whose meshes are of this size.
struct Counting {
    chunk: ChunkPos,
    size: MeshSize,
    task: Task<Counted>,
}

impl Triangles {
    /// The last report, while the panel is shown.
    pub fn report(&self) -> Option<&TriangleReport> {
        self.report.as_ref().filter(|_| self.shown)
    }

    /// Forgets all that was counted, and stops what is being counted (a task dropped is
    /// cancelled).
    fn forget(&mut self) {
        *self = Self {
            shown: self.shown,
            heat: self.heat,
            told: self.told + 1,
            ..Self::default()
        };
    }

    /// Takes in the chunks counted since the last frame.
    fn collect(&mut self) {
        let counted = &mut self.counted;
        self.counting.retain_mut(|counting| {
            let Some(blocks) = check_ready(&mut counting.task) else {
                return true;
            };
            counted.insert(counting.chunk, (counting.size, blocks));
            false
        });
    }
}

#[derive(Component)]
pub(super) struct Panel;

pub fn plugin(app: &mut App) {
    app.init_resource::<Triangles>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                toggle,
                paint,
                walk.run_if(|triangles: Res<'_, Triangles>| triangles.shown || triangles.heat),
                tell.run_if(|triangles: Res<'_, Triangles>| triangles.shown),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                // The graphs, the overlay and the capture's line, in that order, show and write
                // texts of their own.
                .before(super::graph::toggle_graphs),
        );
    crate::session::reset_on_leave::<Triangles>(app);
}

fn spawn_panel(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    commands.spawn((
        Panel,
        // The default font (`ui::font`) is monospace.
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(settings.graph_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(settings.overlay_background),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(4),
            right: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

/// F3+T and F3+Y. The panel follows [`Triangles::shown`], which leaving a session resets.
pub(super) fn toggle(
    mut actions: MessageReader<'_, '_, DebugAction>,
    settings: Res<'_, DebugSettings>,
    mut triangles: ResMut<'_, Triangles>,
    mut panels: Query<'_, '_, (&mut Visibility, &mut Text), With<Panel>>,
) {
    for action in actions.read() {
        match action {
            DebugAction::Triangles => {
                triangles.shown = !triangles.shown;
                triangles.forget();
            }
            DebugAction::TriangleHeat => {
                triangles.heat = !triangles.heat;
                info!(
                    "triangle heat map {}: red from {} triangles in a chunk",
                    if triangles.heat { "on" } else { "off" },
                    settings.triangle_heat
                );
            }
            _ => {}
        }
    }
    let wanted = if triangles.shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for (mut visibility, mut text) in &mut panels {
        if *visibility != wanted {
            *visibility = wanted;
            "Triangles: counting".clone_into(&mut text.0);
        }
    }
}

/// Gives the terrain's materials the variant that shows the heat, or takes it back. The far view
/// has none: its tiles are no chunks.
fn paint(
    triangles: Res<'_, Triangles>,
    materials: Option<ResMut<'_, Assets<TerrainMaterial>>>,
    (opaque, cutout, translucent): (
        Option<Res<'_, ChunkMaterial>>,
        Option<Res<'_, CutoutMaterial>>,
        Option<Res<'_, TranslucentMaterial>>,
    ),
) {
    let Some(mut materials) = materials else {
        return;
    };
    let handles = [
        opaque.as_ref().map(|material| &material.0),
        cutout.as_ref().map(|material| &material.0),
        translucent.as_ref().map(|material| &material.0),
    ];
    for handle in handles.into_iter().flatten() {
        // Read first: `get_mut` says that it changed, and every chunk's pipeline is looked up again.
        if materials
            .get(handle)
            .is_some_and(|material| material.extension.heat != triangles.heat)
            && let Some(mut material) = materials.get_mut(handle)
        {
            material.extension.heat = triangles.heat;
        }
    }
}

/// The heat of a chunk that draws `triangles`, 1 to 255, the most from `top` on.
pub fn heat_level(triangles: u64, top: u64) -> u32 {
    let steps = HEAT_STEPS - 1;
    // At most 255.
    (1 + (triangles.saturating_mul(steps) / top.max(1)).min(steps)) as u32
}

/// Whether chunk `pos` is in the view `frustum`, by its whole box: true when there is no camera.
fn in_view(frustum: Option<&Frustum>, pos: ChunkPos) -> bool {
    let half = Vec3A::splat(CHUNK_SIZE as f32 / 2.0);
    let cube = Aabb {
        center: half,
        half_extents: half,
    };
    let place = Affine3A::from_translation(chunk_origin(pos));
    frustum.is_none_or(|frustum| frustum.intersects_obb(&cube, &place, true, false))
}

/// Takes this frame's slice of the chunks: adds up those in view, sends some to be counted, the
/// nearest first, and gives each its heat. The last slice makes the report.
fn walk(
    mut commands: Commands<'_, '_>,
    mut triangles: ResMut<'_, Triangles>,
    settings: Res<'_, DebugSettings>,
    entities: Res<'_, ChunkEntities>,
    mut counter: ChunkCounter<'_, '_>,
    cameras: Query<'_, '_, (&Camera, &Frustum, &GlobalTransform), With<Camera3d>>,
    drawn: Query<'_, '_, (&ViewVisibility, Option<&MeshTag>), With<TerrainChunk>>,
    (blocks, far): (Option<Res<'_, Blocks>>, Option<Res<'_, FarTiles>>),
    diagnostics: Res<'_, DiagnosticsStore>,
) {
    let triangles = &mut *triangles;
    triangles.collect();
    let camera = cameras.iter().find(|(camera, ..)| camera.is_active);
    let eye = camera.map_or(Vec3::ZERO, |(.., place)| place.translation());
    let frustum = camera.map(|(_, frustum, _)| frustum);
    let slices = settings.triangle_frames.max(1) as usize;

    let mut uncounted: Vec<(f32, ChunkPos, MeshSize)> = Vec::new();
    for pos in entities.chunks_in_slice(triangles.slice, slices) {
        let mut size = MeshSize::default();
        let mut visible = Vec::new();
        for (bucket, entity, of_bucket) in entities.meshes_of(pos) {
            size.add(of_bucket);
            // Hidden: no sight line reaches it (`terrain::sight`). Not found: spawned this frame.
            if drawn.get(entity).is_ok_and(|(seen, _)| seen.get()) {
                visible.push((bucket, of_bucket));
            }
        }
        if triangles.heat {
            let heat = MeshTag::new(heat_level(size.triangles, settings.triangle_heat));
            for (_, entity, _) in entities.meshes_of(pos) {
                if drawn.get(entity).is_ok_and(|(_, tag)| tag != Some(&heat)) {
                    commands.entity(entity).try_insert(heat.clone());
                }
            }
        }
        if !triangles.shown || visible.is_empty() || !in_view(frustum, pos) {
            continue;
        }
        let size_of_chunk = CHUNK_SIZE as f32;
        let middle = chunk_origin(pos) + Vec3::splat(size_of_chunk / 2.0);
        let away = eye.distance(middle) / size_of_chunk;
        // Counted again once its meshes are of another size.
        let counted = triangles.counted.get(&pos);
        let counted = counted
            .filter(|(of, _)| *of == size)
            .map(|(_, blocks)| blocks);
        if counted.is_none() {
            uncounted.push((away, pos, size));
        }
        let rings = &settings.triangle_rings;
        triangles.tally.add(pos, away, rings, &visible, counted);
    }
    uncounted.sort_by(|(one, ..), (other, ..)| one.total_cmp(other));
    for (_, chunk, size) in uncounted {
        if triangles.counting.len() >= settings.triangle_counts {
            break;
        }
        if triangles.counting.iter().any(|one| one.chunk == chunk) {
            continue;
        }
        if let Some(task) = counter.count(chunk) {
            triangles.counting.push(Counting { chunk, size, task });
        }
    }

    triangles.slice = (triangles.slice + 1) % slices;
    if triangles.slice != 0 || !triangles.shown {
        return;
    }
    // Chunks left behind are forgotten now and then, not looked for each time.
    if triangles.counted.len() > entities.len() {
        let counted = &mut triangles.counted;
        counted.retain(|&pos, _| entities.meshes_of(pos).next().is_some());
    }
    let registry = blocks.as_ref().map(|blocks| &blocks.0);
    let tally = std::mem::take(&mut triangles.tally);
    triangles.told += 1;
    triangles.report = Some(TriangleReport {
        loaded: entities.totals().triangles,
        far_view: far.map_or(0, |far| far.totals().triangles),
        passes: passes(&diagnostics),
        ..tally.report(&settings.triangle_rings, registry)
    });
}

/// What the card counted of each pass that draws the land.
fn passes(diagnostics: &DiagnosticsStore) -> Vec<Pass> {
    let counter = |pass: &str, field: &str| {
        let path = DiagnosticPath::from_components(["render", pass, field]);
        let last = diagnostics.get(&path)?.measurement()?;
        let is_now = Instant::now().saturating_duration_since(last.time) < STALE;
        // A count: whole and not negative.
        is_now.then_some(last.value as u64)
    };
    PASSES
        .into_iter()
        .filter_map(|(name, pass)| {
            Some(Pass {
                name,
                sent: counter(pass, "clipper_invocations")?,
                on_screen: counter(pass, "clipper_primitives_out")?,
            })
        })
        .collect()
}

/// Writes each report once.
fn tell(
    triangles: Res<'_, Triangles>,
    settings: Res<'_, DebugSettings>,
    mut panels: Query<'_, '_, &mut Text, With<Panel>>,
    mut last: Local<'_, u64>,
) {
    let Some(report) = triangles.report().filter(|_| *last != triangles.told) else {
        return;
    };
    *last = triangles.told;
    let text = report_lines(report, settings.triangle_blocks).join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}

#[cfg(test)]
mod tests;
