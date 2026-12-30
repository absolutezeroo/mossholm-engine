//! Developer tools, mostly behind the F3 modifier (Minecraft style, `reports/Debug
//! tooling.md`): a plain F3 tap toggles the text overlay, F3+key runs a debug action (graphs,
//! gizmo views, copy position, view distance, help); F4 alone toggles the free camera. Keys
//! are physical positions (`KeyCode`), so they stay put on AZERTY. In single player the
//! integrated server's metrics come in through [`server_metrics`] (F3+2).

pub mod block_reports;
pub mod capture;
pub mod chord;
pub mod diagnostics;
pub mod edit_decisions;
pub mod free_camera;
pub mod graph;
pub mod inspector;
mod interface;
pub mod overlay;
pub mod particles;
pub mod profiler;
mod refresh;
#[cfg(feature = "debug_remote")]
pub mod remote;
pub mod remote_settings;
pub mod server_metrics;
pub mod sounds;
pub mod status;
pub mod triangles;
pub mod views;

use std::time::Duration;

use bevy::{
    diagnostic::FrameTimeDiagnosticsPlugin,
    prelude::*,
    render::diagnostic::{MeshAllocatorDiagnosticPlugin, RenderDiagnosticsPlugin},
};

use crate::schedule::ClientSet;
use crate::skies::looks;

/// A debug action, sent by [`chord`] when its key is pressed with F3 held (or, for
/// [`DebugAction::Overlay`], when F3 is tapped alone). Each feature reads the ones it owns.
#[derive(Message, Clone, Copy, PartialEq, Eq, Debug)]
pub enum DebugAction {
    Overlay,
    FrameGraph,
    MeshGraph,
    ChunkBorders,
    CollisionBoxes,
    CopyPosition,
    Help,
    /// One chunk more of view distance (`settings::ViewDistance`).
    ViewFarther,
    /// One chunk less of view distance.
    ViewNearer,
    /// The integrated server's tick-time graph (single player, [`server_metrics`]).
    ServerGraph,
    /// The next screen of the packs, with made-up values (`crate::screens`).
    ScreenPreview,
    /// The packs' language files read again (`crate::texts`).
    Languages,
    /// The menus, the displays over the game and what they are drawn with read again (`crate::menu`).
    Menus,
    /// What the element of the interface under the pointer is, and why it is drawn so (`debug::interface`).
    Interface,
    /// The player characters, their models and their clips read again (`crate::character`), and what
    /// the skies look like (`crate::skies`).
    Characters,
    /// The profiler's recording started, or stopped and written (`capture`).
    Capture,
    /// The panel of where the triangles go ([`triangles`]).
    Triangles,
    /// Each chunk coloured by how many triangles it draws.
    TriangleHeat,
    /// The panel of what is heard and what is not ([`sounds`]).
    Sounds,
    /// The panel of what each effect comes to ([`particles`]).
    Particles,
    /// The effect under the crosshair alone, or all of them again.
    ParticleAlone,
}

impl DebugAction {
    /// Short description, for the F3+H help.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Overlay => "text overlay",
            Self::FrameGraph => "frame-time graph",
            Self::MeshGraph => "mesh pipeline graphs",
            Self::ChunkBorders => "chunk borders",
            Self::CollisionBoxes => "collision boxes",
            Self::CopyPosition => "log position as /tp",
            Self::Help => "this help",
            Self::ViewFarther => "view distance +1 chunk",
            Self::ViewNearer => "view distance -1 chunk",
            Self::ServerGraph => "server tick graph (single player)",
            Self::ScreenPreview => "preview the packs' screens",
            Self::Languages => "read the language files again",
            Self::Menus => "read the menus, their styles and their pictures again",
            Self::Interface => {
                "what is under the pointer in the interface, and where it comes from"
            }
            Self::Characters => "read the characters, their animations and the skies again",
            Self::Capture => "record a capture of the profiler, or stop it",
            Self::Triangles => "where the triangles go",
            Self::TriangleHeat => "chunks coloured by their triangles, blue to red",
            Self::Sounds => "what is heard, what is not, and why",
            Self::Particles => "what each particle effect gives, costs and is refused",
            Self::ParticleAlone => "only the particle effect looked at, or all again",
        }
    }
}

/// Vertical scale of a graph: fixed, never auto-scaled, so a spike is never hidden.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphScale {
    /// Value at the top of the graph; taller bars are clipped.
    pub max: f32,
    /// Horizontal budget lines, at most two are drawn (the first two).
    pub budgets: Vec<f32>,
}

/// Every debug tunable in one place (INV-22). [`Default`] is the code default; the `debug`
/// section of the client's `client.ron` (`crate::settings`) overrides its scalar values
/// (key bindings, graph scales and colours stay code values for now). Insert it before
/// [`plugin`] runs to override it (the history length is read when the plugin is built).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct DebugSettings {
    /// The modifier key (default F3).
    pub modifier: KeyCode,
    /// Modifier + key bindings. The tap of the modifier alone is [`DebugAction::Overlay`].
    pub chords: Vec<(KeyCode, DebugAction)>,
    /// Samples kept per graphed diagnostic (frame time and `client/...`), one per frame.
    pub graph_history: usize,
    /// Size of one graph, in logical pixels.
    pub graph_size: Vec2,
    /// Font size of the graph labels, in logical pixels.
    pub graph_font_size: f32,
    /// Font size of the F3 text overlay, in logical pixels.
    pub overlay_font_size: f32,
    /// Background of the F3 text overlay.
    pub overlay_background: Color,
    /// Frame time in ms; the default lines are the 60 FPS and 30 FPS budgets.
    pub frame_graph: GraphScale,
    /// The integrated server's slowest tick per read (`server/tick/ms`) in ms; the default
    /// lines are half the tick budget and the whole of it (`game_sim::TICK_DURATION`).
    pub server_tick_graph: GraphScale,
    /// Chunks waiting in the mesh queue (pending, meshing, waiting for upload).
    pub mesh_queue_graph: GraphScale,
    /// Meshes uploaded per frame. No budget line (the default): the lines are the floor and
    /// the ceiling of the effective `meshing::MeshingSettings` (`client.ron`'s, the time budget
    /// decides in between).
    pub mesh_upload_graph: GraphScale,
    /// Bar colour at 0 and at the highest budget line (or the top when there is none): bars
    /// are blended between the two.
    pub bar_colors: [Color; 2],
    pub budget_line_color: Color,
    pub graph_background: Color,
    /// Chunks drawn around the player's chunk by F3+G (1 = the 26 neighbours).
    pub chunk_border_radius: i32,
    pub chunk_border_color: Color,
    /// The player's own chunk.
    pub current_chunk_color: Color,
    pub collision_box_color: Color,
    /// GPU (and CPU) time per render pass, as `render/<pass>/elapsed_gpu` diagnostics in ms
    /// (Bevy's `RenderDiagnosticsPlugin`, read when [`plugin`] is built). Costs a few
    /// timestamp queries per pass and one small buffer read back per frame; values arrive a
    /// few frames late. GPU times need timestamp queries (Vulkan, DX12); elsewhere only CPU
    /// times are recorded. Also the GPU buffers every mesh lives in (`mesh_allocator_slabs`,
    /// `mesh_allocator_slabs_size` in bytes: Bevy's `MeshAllocatorDiagnosticPlugin`, one walk
    /// of them per frame in the render world). On by default with the `debug_remote`
    /// feature (telemetry, `cargo xtask fly-bench`), off otherwise.
    pub gpu_timings: bool,
    /// The profiler's scopes are timed ([`profiler`], ADR 0077): tens of nanoseconds each, a few
    /// dozen a frame. Also every system, while a capture is recorded: for that it must be on when
    /// the game starts. Its pools and journeys count either way. On by default with the
    /// `debug_remote` feature, whose `game/capture` records them, off otherwise.
    pub profiler: bool,
    /// How long the line that says where a capture was written stays.
    pub capture_notice: Duration,
    /// Frames over which `client/chunks/visible` is measured: each frame tests the chunk
    /// mesh boxes of one slice (entity index modulo this) against the camera's frustum, and
    /// the total is published once the slices have gone round. The frustum test of every
    /// chunk mesh each frame cost ~0.5 ms at view distance 32 (stage 3 of
    /// `research_notes/Rendering performance/view_distance_scaling.md`); 1 tests every chunk
    /// every frame.
    pub visible_chunks_frames: u32,
    /// Frames over which the triangles in view are added up ([`triangles`]), a slice of the chunks
    /// each.
    pub triangle_frames: u32,
    /// Chunks whose triangles are counted block by block at the same time, while the panel is
    /// shown: each is meshed once more, on a background thread.
    pub triangle_counts: usize,
    /// Blocks the panel lists, those that draw the most.
    pub triangle_blocks: usize,
    /// The triangles from which a chunk is red on the heat map.
    pub triangle_heat: u64,
    /// The distances the panel tells apart, in chunks, the nearest first.
    pub triangle_rings: Vec<u32>,
    /// Sounds listed by F3+S at most, of those heard and of those that are not.
    pub sound_lines: usize,
    /// Effects listed by F3+E at most, those with the most particles.
    pub particle_lines: usize,
    /// The local player's last edits the block inspector keeps (the prediction, a placement's
    /// resolver steps, the server's answer), shown by the F3
    /// overlay and `game/status`; 0 turns the trace off (the prediction then runs untraced).
    pub edit_trace: usize,
}

impl Default for DebugSettings {
    /// Key layout of `reports/Debug tooling.md`: F3+3 (network) is kept free for a later
    /// step. 240 samples, like Minecraft's charts.
    fn default() -> Self {
        Self {
            modifier: KeyCode::F3,
            chords: vec![
                (KeyCode::Digit1, DebugAction::FrameGraph),
                (KeyCode::Digit2, DebugAction::ServerGraph),
                (KeyCode::Digit4, DebugAction::MeshGraph),
                (KeyCode::KeyG, DebugAction::ChunkBorders),
                (KeyCode::KeyB, DebugAction::CollisionBoxes),
                (KeyCode::KeyC, DebugAction::CopyPosition),
                (KeyCode::KeyH, DebugAction::Help),
                // F like Minecraft's render distance chord, N for nearer.
                (KeyCode::KeyF, DebugAction::ViewFarther),
                (KeyCode::KeyN, DebugAction::ViewNearer),
                (KeyCode::KeyU, DebugAction::ScreenPreview),
                (KeyCode::KeyL, DebugAction::Languages),
                (KeyCode::KeyR, DebugAction::Menus),
                (KeyCode::KeyI, DebugAction::Interface),
                (KeyCode::KeyA, DebugAction::Characters),
                (KeyCode::KeyP, DebugAction::Capture),
                // Neither moves between an AZERTY keyboard and a QWERTY one.
                (KeyCode::KeyT, DebugAction::Triangles),
                (KeyCode::KeyY, DebugAction::TriangleHeat),
                (KeyCode::KeyS, DebugAction::Sounds),
                (KeyCode::KeyE, DebugAction::Particles),
                (KeyCode::KeyO, DebugAction::ParticleAlone),
            ],
            graph_history: 240,
            graph_size: Vec2::new(240.0, 60.0),
            graph_font_size: 12.0,
            overlay_font_size: 14.0,
            overlay_background: Color::srgba(0.0, 0.0, 0.0, 0.55),
            frame_graph: GraphScale {
                max: 50.0,
                budgets: vec![1000.0 / 60.0, 1000.0 / 30.0],
            },
            server_tick_graph: {
                let tick_ms = game_sim::TICK_DURATION.as_secs_f32() * 1000.0;
                GraphScale {
                    max: 50.0,
                    budgets: vec![tick_ms / 2.0, tick_ms],
                }
            },
            mesh_queue_graph: GraphScale {
                max: 512.0,
                budgets: vec![],
            },
            mesh_upload_graph: GraphScale {
                max: 40.0,
                budgets: vec![],
            },
            bar_colors: [Color::srgb(0.2, 0.85, 0.3), Color::srgb(0.95, 0.2, 0.15)],
            budget_line_color: Color::srgba(1.0, 1.0, 1.0, 0.6),
            graph_background: Color::srgba(0.0, 0.0, 0.0, 0.55),
            chunk_border_radius: 1,
            chunk_border_color: Color::srgb(0.2, 0.6, 1.0),
            current_chunk_color: Color::srgb(1.0, 0.85, 0.1),
            collision_box_color: Color::srgb(1.0, 0.25, 0.25),
            gpu_timings: cfg!(feature = "debug_remote"),
            profiler: cfg!(feature = "debug_remote"),
            capture_notice: Duration::from_secs(10),
            visible_chunks_frames: 8,
            triangle_frames: 30,
            triangle_counts: 4,
            triangle_blocks: 12,
            triangle_heat: 30_000,
            triangle_rings: vec![4, 8, 16, 24, 32, 48],
            sound_lines: 14,
            particle_lines: 14,
            edit_trace: 16,
        }
    }
}

/// F3+A also reads the skies' and the particles' files again.
fn read_skies_again(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut again: MessageWriter<'_, looks::ReadAgain>,
) {
    if actions
        .read()
        .filter(|&&action| action == DebugAction::Characters)
        .count()
        > 0
    {
        again.write(looks::ReadAgain);
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<DebugSettings>()
        .add_message::<looks::ReadAgain>()
        .add_message::<DebugAction>();
    if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
        let history = app.world().resource::<DebugSettings>().graph_history;
        app.add_plugins(FrameTimeDiagnosticsPlugin {
            max_history_length: history,
            // Bevy's default smoothing (120 samples), so the overlay's smoothed number does
            // not change with the graph length.
            ..default()
        });
    }
    if app.world().resource::<DebugSettings>().gpu_timings
        && !app.is_plugin_added::<RenderDiagnosticsPlugin>()
    {
        app.add_plugins(RenderDiagnosticsPlugin);
        if !app.is_plugin_added::<MeshAllocatorDiagnosticPlugin>() {
            app.add_plugins(MeshAllocatorDiagnosticPlugin);
        }
    }
    app.add_systems(
        Update,
        read_skies_again
            .in_set(ClientSet::Controls)
            .before(looks::ask_again)
            .before(crate::particles::looks::ask_again)
            .before(crate::sounds::looks::ask_again)
            .before(crate::statuses::looks::ask_again)
            .before(crate::creatures::looks::ask_again)
            .before(crate::critters::files::ask_again)
            .before(crate::screens::catalogue::files::ask_again),
    );
    app.add_plugins((
        chord::plugin,
        overlay::plugin,
        free_camera::plugin,
        diagnostics::plugin,
        profiler::plugin,
        capture::plugin,
        graph::plugin,
        views::plugin,
        triangles::plugin,
        sounds::plugin,
        particles::plugin,
        interface::plugin,
    ));
    // The local agent channel (ADR 0027), dev builds only.
    #[cfg(feature = "debug_remote")]
    app.add_plugins(remote::plugin);
}
