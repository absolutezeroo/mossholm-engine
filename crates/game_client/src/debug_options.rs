//! What the developer's tools are opened by and set with: the F3 key and what each key sends with it
//! ([`chord`], [`DebugAction`]), what F3 shows ([`shown`]), the free camera's key and settings ([`free_camera`]), and every tunable
//! ([`DebugSettings`], [`remote_settings`]). The tools themselves are in `debug`, above.

pub mod chord;
pub mod free_camera;
pub mod remote_settings;
pub mod shown;

use std::time::Duration;

use bevy::prelude::*;
use game_voxel::light::MAX_LIGHT_LEVEL;
use game_voxel::mesher::Stop;

use shown::Entry;

use crate::fields::choices;

/// A debug action, sent by [`chord`] when its key is pressed with F3 held (or, for
/// [`DebugAction::Overlay`], when F3 is tapped alone). Each feature reads the ones it owns.
#[derive(Message, Clone, Copy, PartialEq, Eq, Debug)]
pub enum DebugAction {
    Overlay,
    /// An element always shown, or never again (`debug::seen`).
    Toggle(Entry),
    /// The Debug page of the options, where every element is chosen (`crate::menu`).
    Choose,
    Help,
    /// The next screen of the packs, with made-up values (`crate::screens`).
    ScreenPreview,
    /// The packs' files of the client read again: the words, the menus, the characters with their models and their
    /// clips, and the looks of everything else. Each kind is read apart, and stays as it was when one of its
    /// files does not hold.
    ReadAgain,
    /// What the element of the interface under the pointer is, and why it is drawn so (`debug::interface`).
    Interface,
    /// The profiler's recording started, or stopped and written (`debug::capture`).
    Capture,
}

impl DebugAction {
    /// Whether the files are to be read again ([`Self::ReadAgain`]), once however often it was pressed.
    pub fn wants_files(actions: &mut MessageReader<'_, '_, Self>) -> bool {
        // Every message, so that none is left for the next frame.
        let asked = actions.read().filter(|action| **action == Self::ReadAgain);
        asked.count() > 0
    }

    /// Short description, for the F3+H help.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Overlay => "text overlay",
            Self::Toggle(Entry::ChunkBorders) => "chunk borders",
            Self::Toggle(Entry::CollisionBoxes) => "collision boxes",
            Self::Toggle(entry) => entry.field(),
            Self::Choose => "choose what is shown: lines, graphs, panels and views",
            Self::Help => "this help",
            Self::ScreenPreview => "preview the packs' screens",
            Self::ReadAgain => "read the packs' words, menus, characters and looks again",
            Self::Interface => {
                "what is under the pointer in the interface, and where it comes from"
            }
            Self::Capture => "record a capture of the profiler, or stop it",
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

/// The colour of what stops a merged face, and its name, which the panel writes.
#[derive(Clone, Debug, PartialEq)]
pub struct MergeColors {
    /// In the order of [`Stop::ALL`].
    stops: [(Color, &'static str); Stop::ALL.len()],
    /// Of the quads that nothing is said of: the shapes and the fluids.
    pub unexplained: Color,
}

impl MergeColors {
    pub fn of(&self, stop: Stop) -> Color {
        self.stops[stop as usize].0
    }

    pub fn name(&self, stop: Stop) -> &'static str {
        self.stops[stop as usize].1
    }
}

impl Default for MergeColors {
    /// Red for what merging leaves behind, the only one that another way to merge would change.
    fn default() -> Self {
        Self {
            stops: [
                (Color::srgb(1.0, 1.0, 1.0), "white"),
                (Color::srgb(0.1, 0.1, 0.1), "black"),
                (Color::srgb(0.15, 0.45, 1.0), "blue"),
                (Color::srgb(0.2, 0.85, 0.3), "green"),
                (Color::srgb(0.7, 0.25, 1.0), "purple"),
                (Color::srgb(1.0, 0.9, 0.1), "yellow"),
                (Color::srgb(1.0, 0.55, 0.05), "orange"),
                (Color::srgb(1.0, 0.1, 0.1), "red"),
            ],
            unexplained: Color::srgb(0.55, 0.55, 0.55),
        }
    }
}

choices! {
    /// Which light the numbers on the ground are.
    pub enum LightRead {
        #[default]
        Brightest = "brightest";
        Blocks = "blocks";
        Sky = "sky";
    }
}

/// The colours of the numbers of the light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightColors {
    /// Of 0, apart: where there is none at all.
    pub none: Color,
    /// From 1 to 15, what is between mixed.
    pub dark: Color,
    pub bright: Color,
}

impl LightColors {
    pub fn of(&self, level: u8) -> Color {
        let most = MAX_LIGHT_LEVEL;
        match level.min(most) {
            0 => self.none,
            level => {
                let part = f32::from(level - 1) / f32::from(most - 1);
                self.dark.mix(&self.bright, part)
            }
        }
    }
}

impl Default for LightColors {
    fn default() -> Self {
        Self {
            none: Color::srgb(1.0, 0.15, 0.15),
            dark: Color::srgb(0.75, 0.3, 1.0),
            bright: Color::srgb(1.0, 0.95, 0.3),
        }
    }
}

/// Every debug tunable in one place (INV-22). [`Default`] is the code default; the `debug`
/// section of the client's `client.ron` (`crate::settings`) overrides its scalar values
/// (key bindings, graph scales and colours stay code values for now). Insert it before
/// `debug::plugin` runs to override it (the history length is read when the plugin is built).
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
    /// Chunks whose borders are drawn around the player's chunk (1 = the 26 neighbours).
    pub chunk_border_radius: i32,
    pub chunk_border_color: Color,
    /// The player's own chunk.
    pub current_chunk_color: Color,
    pub collision_box_color: Color,
    /// GPU (and CPU) time per render pass, as `render/<pass>/elapsed_gpu` diagnostics in ms
    /// (Bevy's `RenderDiagnosticsPlugin`, read when `debug::plugin` is built). Costs a few
    /// timestamp queries per pass and one small buffer read back per frame; values arrive a
    /// few frames late. GPU times need timestamp queries (Vulkan, DX12); elsewhere only CPU
    /// times are recorded. Also the GPU buffers every mesh lives in (`mesh_allocator_slabs`,
    /// `mesh_allocator_slabs_size` in bytes: Bevy's `MeshAllocatorDiagnosticPlugin`, one walk
    /// of them per frame in the render world). On by default with the `debug_remote`
    /// feature (telemetry, `cargo xtask fly-bench`), off otherwise.
    pub gpu_timings: bool,
    /// The profiler's scopes are timed (`debug::profiler`, ADR 0077): tens of nanoseconds each, a few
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
    /// Frames over which the triangles in view are added up (`debug::triangles`), a slice of the chunks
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
    /// The chunks around the camera's whose merged faces are told and outlined (`debug::merging`); 0: its own.
    pub merged_radius: u32,
    /// Chunks whose merged faces are found at the same time, each meshed once more on a background thread.
    pub merged_counts: usize,
    /// How wide the outlines of the merged faces are, in pixels.
    pub merged_line: f32,
    pub merge_colors: MergeColors,
    /// Blocks around the camera whose light is written on the ground (`debug::lighting`).
    pub light_radius: u32,
    pub light_read: LightRead,
    /// How tall the numbers are, in blocks.
    pub light_size: f32,
    /// How thick their lines are, in pixels.
    pub light_line: f32,
    pub light_colors: LightColors,
    /// Sounds listed by their panel at most, of those heard and of those that are not.
    pub sound_lines: usize,
    /// Effects listed by their panel at most, those with the most particles.
    pub particle_lines: usize,
    /// The local player's last edits the block inspector keeps (the prediction, a placement's
    /// resolver steps, the server's answer), shown by the F3
    /// overlay and `game/status`; 0 turns the trace off (the prediction then runs untraced).
    pub edit_trace: usize,
}

impl Default for DebugSettings {
    /// Few chords: what is shown is chosen in the options (`shown`), and only what is used while one plays has
    /// a key. 240 samples, like Minecraft's charts.
    fn default() -> Self {
        Self {
            modifier: KeyCode::F3,
            chords: vec![
                // None moves between an AZERTY keyboard and a QWERTY one.
                (KeyCode::F6, DebugAction::Choose),
                (KeyCode::KeyG, DebugAction::Toggle(Entry::ChunkBorders)),
                (KeyCode::KeyB, DebugAction::Toggle(Entry::CollisionBoxes)),
                (KeyCode::KeyR, DebugAction::ReadAgain),
                (KeyCode::KeyI, DebugAction::Interface),
                (KeyCode::KeyU, DebugAction::ScreenPreview),
                (KeyCode::KeyP, DebugAction::Capture),
                (KeyCode::KeyH, DebugAction::Help),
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
            merged_radius: 1,
            merged_counts: 2,
            merged_line: 2.5,
            merge_colors: MergeColors::default(),
            light_radius: 12,
            light_read: LightRead::default(),
            light_size: 0.45,
            light_line: 2.5,
            light_colors: LightColors::default(),
            sound_lines: 14,
            particle_lines: 14,
            edit_trace: 16,
        }
    }
}
