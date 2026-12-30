//! Debug graphs: a bar graph of any `DiagnosticPath` history, with a fixed vertical scale,
//! horizontal budget lines and a min/avg/p99 label. F3+1 shows the frame time, F3+2 the
//! integrated server's tick time (single player: one bar per sample read, the slowest tick
//! since the previous one; "no data" against a remote server), F3+4 the mesh pipeline (queue
//! length, uploads per frame). F3+3 (network) is a later step. Graphs sit in the top-right
//! corner and stay toggled while the overlay is closed; hidden graphs cost a visibility check
//! each.
//!
//! The widget is adapted from Bevy 0.20.1's frame-time graph
//! (`bevy_dev_tools/src/frame_time_graph/mod.rs`, Copyright (c) Bevy contributors, MIT OR
//! Apache-2.0): a `UiMaterial` whose storage buffer holds the samples, rewritten each frame
//! for visible graphs. Bevy's version only reads the frame time, on a log scale.

use bevy::{
    asset::embedded_asset,
    diagnostic::{DiagnosticPath, DiagnosticsStore, FrameTimeDiagnosticsPlugin},
    prelude::*,
    render::{
        render_resource::{AsBindGroup, ShaderType},
        storage::ShaderBuffer,
    },
    shader::ShaderRef,
    time::Real,
};

use super::diagnostics::{MESH_QUEUE, MESH_UPLOADS};
use super::refresh::Refresh;
use super::server_metrics::TICK_MS;
use crate::debug_options::{DebugAction, DebugSettings, GraphScale};
use crate::terrain::meshing::MeshingSettings;

/// `graph.wesl`, embedded in the binary like the terrain shader.
const SHADER: &str = "embedded://game_client/debug/graph.wesl";

/// One graph: plots `path`, shown or hidden by the `toggle` chord.
#[derive(Component)]
pub struct Graph {
    title: &'static str,
    path: DiagnosticPath,
    unit: &'static str,
    top: f32,
    toggle: DebugAction,
    material: Handle<GraphMaterial>,
    label: Entity,
}

/// The shader's `Config` (field order and types match `graph.wesl`).
#[derive(ShaderType, Clone, Copy, Debug)]
pub struct GraphUniform {
    top: f32,
    budget_low: f32,
    budget_high: f32,
    capacity: u32,
    bar_low: Vec4,
    bar_high: Vec4,
    line: Vec4,
    background: Vec4,
}

impl GraphUniform {
    fn new(scale: &GraphScale, settings: &DebugSettings) -> Self {
        let linear = |color: Color| color.to_linear().to_vec4();
        let budget = |i: usize| scale.budgets.get(i).copied().unwrap_or(0.0);
        let [bar_low, bar_high] = settings.bar_colors;
        Self {
            top: scale.max,
            budget_low: budget(0),
            budget_high: budget(1),
            capacity: u32::try_from(settings.graph_history).unwrap_or(u32::MAX),
            bar_low: linear(bar_low),
            bar_high: linear(bar_high),
            line: linear(settings.budget_line_color),
            background: linear(settings.graph_background),
        }
    }
}

#[derive(AsBindGroup, Asset, TypePath, Debug, Clone)]
pub struct GraphMaterial {
    /// The samples, oldest first (`Vec<f32>`, never empty).
    #[storage(0, read_only)]
    values: Handle<ShaderBuffer>,
    #[uniform(1)]
    config: GraphUniform,
}

impl UiMaterial for GraphMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "graph.wesl");
    app.add_plugins(UiMaterialPlugin::<GraphMaterial>::default())
        .add_systems(Startup, spawn_graphs)
        .add_systems(
            Update,
            (toggle_graphs, update_graphs)
                .chain()
                .in_set(crate::schedule::ClientSet::Debug),
        );
}

/// The uploads graph's scale: its own lines, or else the floor and the ceiling of the
/// effective meshing settings (never the code defaults: `client.ron` may change them).
fn upload_scale(scale: &GraphScale, meshing: Option<&MeshingSettings>) -> GraphScale {
    if !scale.budgets.is_empty() {
        return scale.clone();
    }
    GraphScale {
        max: scale.max,
        budgets: meshing.map_or_else(Vec::new, |meshing| {
            vec![
                meshing.min_uploads_per_frame as f32,
                meshing.max_uploads_per_frame as f32,
            ]
        }),
    }
}

fn spawn_graphs(
    mut commands: Commands<'_, '_>,
    settings: Res<'_, DebugSettings>,
    meshing: Option<Res<'_, MeshingSettings>>,
    mut materials: ResMut<'_, Assets<GraphMaterial>>,
    mut buffers: ResMut<'_, Assets<ShaderBuffer>>,
) {
    let root = commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(4),
            right: px(4),
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
            ..default()
        })
        .id();
    let uploads = upload_scale(&settings.mesh_upload_graph, meshing.as_deref());
    let graphs = [
        (
            "Frame time",
            FrameTimeDiagnosticsPlugin::FRAME_TIME,
            " ms",
            &settings.frame_graph,
            DebugAction::FrameGraph,
        ),
        (
            "Server tick",
            TICK_MS,
            " ms",
            &settings.server_tick_graph,
            DebugAction::ServerGraph,
        ),
        (
            "Mesh queue",
            MESH_QUEUE,
            "",
            &settings.mesh_queue_graph,
            DebugAction::MeshGraph,
        ),
        (
            "Mesh uploads/frame",
            MESH_UPLOADS,
            "",
            &uploads,
            DebugAction::MeshGraph,
        ),
    ];
    for (title, path, unit, scale, toggle) in graphs {
        let material = materials.add(GraphMaterial {
            values: buffers.add(ShaderBuffer::from(vec![0.0_f32])),
            config: GraphUniform::new(scale, &settings),
        });
        let label = commands
            .spawn((
                Text::new(title),
                TextFont {
                    font_size: FontSize::Px(settings.graph_font_size),
                    ..default()
                },
                TextColor(Color::WHITE),
            ))
            .id();
        let bars = commands
            .spawn((
                MaterialNode(material.clone()),
                Node {
                    width: px(settings.graph_size.x),
                    height: px(settings.graph_size.y),
                    ..default()
                },
            ))
            .id();
        commands
            .spawn((
                Graph {
                    title,
                    path,
                    unit,
                    top: scale.max,
                    toggle,
                    material,
                    label,
                },
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(2)),
                    ..default()
                },
                BackgroundColor(settings.graph_background),
                Visibility::Hidden,
                ChildOf(root),
            ))
            .add_children(&[label, bars]);
    }
}

pub(super) fn toggle_graphs(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut graphs: Query<'_, '_, (&Graph, &mut Visibility)>,
) {
    for &action in actions.read() {
        for (graph, mut visibility) in &mut graphs {
            if graph.toggle == action {
                *visibility = if *visibility == Visibility::Hidden {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
            }
        }
    }
}

/// Copies each visible graph's history into its buffer, each frame, and refreshes its label a few
/// times a second, at once when the graph has just been shown.
pub(super) fn update_graphs(
    graphs: Query<'_, '_, (&Graph, Ref<'_, Visibility>)>,
    (store, time): (Res<'_, DiagnosticsStore>, Res<'_, Time<Real>>),
    mut materials: ResMut<'_, Assets<GraphMaterial>>,
    mut buffers: ResMut<'_, Assets<ShaderBuffer>>,
    mut texts: Query<'_, '_, &mut Text>,
    mut refresh: Local<'_, Refresh>,
) {
    let is_due = refresh.is_due(time.elapsed(), false);
    for (graph, visibility) in &graphs {
        if *visibility == Visibility::Hidden {
            continue;
        }
        let Some(diagnostic) = store.get(&graph.path) else {
            // Not registered: the server graph without an integrated server. Written once
            // (reading does not mark the text changed, so no relayout every frame).
            let no_data = label(graph.title, graph.unit, graph.top, None);
            if let Ok(mut text) = texts.get_mut(graph.label)
                && text.0 != no_data
            {
                text.0 = no_data;
            }
            continue;
        };
        // Mutable access marks the material changed, so its bind group picks up the new
        // buffer (as Bevy's frame-time graph does).
        let Some(mut material) = materials.get_mut(&graph.material) else {
            continue;
        };
        material.config.capacity =
            u32::try_from(diagnostic.get_max_history_length()).unwrap_or(u32::MAX);
        if let Some(mut buffer) = buffers.get_mut(&material.values) {
            buffer.clear();
            buffer.extend(diagnostic.values().map(|&v| v as f32));
            if diagnostic.history_len() == 0 {
                // A zero-sized storage buffer is invalid.
                buffer.extend([0.0_f32]);
            }
        }
        if (is_due || visibility.is_changed())
            && let Ok(mut text) = texts.get_mut(graph.label)
        {
            text.0 = label(
                graph.title,
                graph.unit,
                graph.top,
                stats(diagnostic.values().copied()),
            );
        }
    }
}

/// Window statistics of a graph. `p99` is the nearest-rank 99th percentile: the smallest
/// sample with at least 99 % of the window at or below it (not the mean of the worst 1 %).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub min: f64,
    pub avg: f64,
    pub p99: f64,
}

/// Statistics of the finite samples, `None` if there are none.
pub fn stats(values: impl Iterator<Item = f64>) -> Option<Stats> {
    let mut sorted: Vec<f64> = values.filter(|v| v.is_finite()).collect();
    sorted.sort_by(f64::total_cmp);
    let rank = (sorted.len() * 99).div_ceil(100);
    Some(Stats {
        min: *sorted.first()?,
        avg: sorted.iter().sum::<f64>() / sorted.len() as f64,
        p99: *sorted.get(rank.checked_sub(1)?)?,
    })
}

/// `Frame time  min 6.9  avg 7.1  p99 9.8 ms  (scale 50)`.
pub fn label(title: &str, unit: &str, top: f32, stats: Option<Stats>) -> String {
    match stats {
        Some(Stats { min, avg, p99 }) => {
            format!("{title}  min {min:.1}  avg {avg:.1}  p99 {p99:.1}{unit}  (scale {top})")
        }
        None => format!("{title}  no data  (scale {top})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_are_min_mean_and_nearest_rank_p99() {
        // 1..=100: p99 is the 99th sample.
        let s = stats((1..=100).map(f64::from)).unwrap();
        assert_eq!(s.min, 1.0);
        assert_eq!(s.avg, 50.5);
        assert_eq!(s.p99, 99.0);

        // 240 frames, three spikes: p99 (rank 238) catches the slowest but two.
        let mut frames = vec![7.0; 237];
        frames.extend([30.0, 40.0, 50.0]);
        let s = stats(frames.into_iter()).unwrap();
        assert_eq!(s.min, 7.0);
        assert_eq!(s.p99, 30.0);
        assert_eq!(s.avg, (237.0 * 7.0 + 120.0) / 240.0);
    }

    #[test]
    fn stats_handle_small_and_empty_windows() {
        let one = stats([4.0].into_iter()).unwrap();
        assert_eq!((one.min, one.avg, one.p99), (4.0, 4.0, 4.0));
        // Unordered input, NaN skipped (Bevy keeps NaN samples in the history).
        let s = stats([3.0, f64::NAN, 1.0, 2.0].into_iter()).unwrap();
        assert_eq!((s.min, s.avg, s.p99), (1.0, 2.0, 3.0));
        assert_eq!(stats(std::iter::empty()), None);
        assert_eq!(stats([f64::NAN].into_iter()), None);
    }

    #[test]
    fn label_shows_stats_and_scale() {
        let s = Stats {
            min: 6.94,
            avg: 7.11,
            p99: 9.82,
        };
        assert_eq!(
            label("Frame time", " ms", 50.0, Some(s)),
            "Frame time  min 6.9  avg 7.1  p99 9.8 ms  (scale 50)"
        );
        assert_eq!(
            label("Mesh queue", "", 512.0, None),
            "Mesh queue  no data  (scale 512)"
        );
    }

    #[test]
    fn uniform_takes_the_first_two_budgets() {
        let settings = DebugSettings::default();
        let frame = GraphUniform::new(&settings.frame_graph, &settings);
        assert_eq!(frame.top, 50.0);
        assert!((frame.budget_low - 16.67).abs() < 0.01);
        assert!((frame.budget_high - 33.33).abs() < 0.01);
        assert_eq!(frame.capacity, 240);
        let queue = GraphUniform::new(&settings.mesh_queue_graph, &settings);
        assert_eq!((queue.budget_low, queue.budget_high), (0.0, 0.0));
    }

    /// The uploads graph's lines follow the effective meshing settings, not the code defaults;
    /// lines set in the debug settings win.
    #[test]
    fn the_uploads_lines_follow_the_effective_meshing_settings() {
        let meshing = MeshingSettings {
            min_uploads_per_frame: 3,
            max_uploads_per_frame: 17,
            ..MeshingSettings::default()
        };
        let default = DebugSettings::default().mesh_upload_graph;
        assert_eq!(upload_scale(&default, Some(&meshing)).budgets, [3.0, 17.0]);
        assert!(upload_scale(&default, None).budgets.is_empty());
        let own = GraphScale {
            max: 10.0,
            budgets: vec![5.0],
        };
        assert_eq!(upload_scale(&own, Some(&meshing)), own);
    }
}
