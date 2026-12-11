//! The sections of `client.ron`, one per settings resource. Each one overrides the scalar
//! fields of its resource; the resource's `Default` stays the code default. Key bindings
//! (Bevy `KeyCode`), colours, graph scales and the grass wind direction stay code values for
//! now: no section names them.

use std::path::PathBuf;
use std::time::Duration;

use game_content::config::Template;
use ron::Value;
use serde::Deserialize;

use super::read::{Any, Reader, Rule, Section, doc, section};
use crate::debug::DebugSettings;
use crate::debug::free_camera::FreeCameraSettings;
use crate::debug::remote_settings::RemoteSettings;
use crate::player::control::FlyControls;
use crate::terrain::grass::GrassSettings;
use crate::terrain::grass::MAX_BEND;
use crate::terrain::grass::cards::MAX_CARDS_PER_BLOCK;
use crate::terrain::grass::field::MAX_RADIUS;
use crate::terrain::grass::interaction::INTERACTOR_CAPACITY;
use crate::terrain::meshing::{MAX_VIEW_BONUS, MeshingSettings};
use crate::toon::{ToonPreset, ToonSettings};

section! {
    /// Debug tools (F3 overlay and chords, graphs, gizmo views).
    "debug": DebugLayer => DebugSettings {
        /// Samples kept per graphed diagnostic, one per frame (read at start-up).
        graph_history: usize = 16..=4096,
        /// Font size of the graph labels, in logical pixels.
        graph_font_size: f32 = 4.0..=64.0,
        /// Chunks drawn around the player's chunk by F3+G (1 = the 26 neighbours).
        chunk_border_radius: i32 = 0..=8,
        /// GPU and CPU time per render pass as diagnostics (read at start-up). Default: on
        /// in builds with the debug_remote feature, off otherwise.
        gpu_timings: bool = Any,
        /// Frames over which the chunks in view are counted (a slice of them per frame).
        visible_chunks_frames: u32 = 1..=240,
    }
}

section! {
    /// The F4 free camera.
    "free_camera": FreeCameraLayer => FreeCameraSettings {
        /// Speed in blocks per second, before the scroll scale.
        walk_speed: f32 = 0.1..=1000.0,
        /// Speed with Left Shift held, in blocks per second, before the scroll scale.
        run_speed: f32 = 0.1..=5000.0,
        /// Lowest scroll speed scale (a multiplier of both speeds).
        min_speed_scale: f32 = 0.001..=1.0,
        /// Highest scroll speed scale.
        max_speed_scale: f32 = 1.0..=1000.0,
        /// Each scroll line multiplies the speed by e^scroll_factor.
        scroll_factor: f32 = 0.0..=2.0,
        /// Mouse sensitivity: sensitivity / 180 radians per mouse count.
        sensitivity: f32 = 0.01..=10.0,
    }
}

section! {
    /// Chunk meshes: how fast finished meshes are put in the scene, and in which order.
    "meshing": MeshingLayer => MeshingSettings {
        /// Main-thread milliseconds a frame may spend putting finished meshes in the scene.
        upload_budget_ms: f32 = 0.0..=100.0,
        /// Uploads done every frame whatever the time.
        min_uploads_per_frame: usize = 1..=1024,
        /// Uploads per frame at most (raised to min_uploads_per_frame if lower).
        max_uploads_per_frame: usize = 1..=4096,
        /// How strongly chunks in front of the camera come first: 0 nearest first, at 0.5 a
        /// chunk straight ahead ranks as if half as far.
        view_bonus: f32 = 0.0..=MAX_VIEW_BONUS,
        /// Degrees the camera turns before the chunks waiting for a mesh are ranked again.
        rerank_degrees: f32 = 0.0..=180.0,
        /// Main-thread milliseconds a frame may spend applying the chunks and changes
        /// received from the server; the rest waits for the next frames.
        arrival_budget_ms: f32 = 0.0..=100.0,
        /// Received messages applied every frame whatever the time.
        min_arrivals_per_frame: usize = 1..=4096,
        /// Chunk unloads applied per frame at most (raised to min_arrivals_per_frame if lower).
        max_unloads_per_frame: usize = 1..=65536,
        /// First size of the GPU buffers chunk meshes share, in MiB (read at start-up).
        mesh_slab_min_mib: u32 = 1..=256,
        /// Largest such buffer, in MiB; a full one is never copied (read at start-up).
        mesh_slab_max_mib: u32 = 8..=512,
        /// Factor such a buffer grows by, copying it whole (read at start-up).
        mesh_slab_growth: f32 = 1.1..=4.0,
    }
}

section! {
    /// Grass cards on grass blocks (F3+V toggles them). Distances in blocks.
    "grass": GrassLayer => GrassSettings {
        /// Whether grass is drawn.
        enabled: bool = Any,
        /// Grass radius as a share of the view distance (in blocks), within the two bounds
        /// below: a longer view distance shows grass farther.
        radius_share: f32 = 0.0..=1.0,
        /// Smallest grass radius.
        min_radius: f32 = 0.0..=MAX_RADIUS,
        /// Largest grass radius (its cost grows with the square of it).
        max_radius: f32 = 0.0..=MAX_RADIUS,
        /// Where grass starts to shrink, as a share of the radius; it is gone at the radius.
        fade_start_share: f32 = 0.0..=1.0,
        /// How fast the radius follows a view distance change, in blocks per second.
        radius_speed: f32 = 0.0..=1000.0,
        /// Distance past radius before a chunk's grass is dropped.
        hysteresis: f32 = 0.0..=64.0,
        /// Chunk grass builds at once in the background.
        max_builds_in_flight: usize = 1..=64,
        /// Grass sections (8x8 columns) rebuilt within the frame of an edit.
        max_sync_builds: usize = 0..=256,
        /// Cards per grass block.
        cards_per_block: u8 = 1..=MAX_CARDS_PER_BLOCK,
        /// Width of a card.
        card_width: f32 = 0.05..=4.0,
        /// Lowest card height.
        min_height: f32 = 0.05..=4.0,
        /// Highest card height.
        max_height: f32 = 0.05..=4.0,
        /// Largest offset of a card's root from its block's centre.
        jitter: f32 = 0.0..=0.5,
        /// Brightness factor of the sprite at the root.
        root_value: f32 = 0.0..=4.0,
        /// Brightness factor at the tip.
        tip_value: f32 = 0.0..=4.0,
        /// Warm shift of the tip, 0 for none.
        tip_warmth: f32 = 0.0..=1.0,
        /// Relative strength of the colour noise (clumps of lighter and darker grass).
        noise_strength: f32 = 0.0..=1.0,
        /// Size of a colour noise cell.
        noise_scale: f32 = 0.1..=1000.0,
        /// How far tips lean away from a camera looking down, per block of height.
        view_lean: f32 = 0.0..=MAX_BEND,
        /// Tip displacement per block of height in the strongest gust, 0 for none.
        gust_strength: f32 = 0.0..=MAX_BEND,
        /// Size of a gust noise cell.
        gust_scale: f32 = 0.1..=1000.0,
        /// Speed of the gusts along the wind, in blocks per second.
        gust_speed: f32 = 0.0..=100.0,
        /// Tip displacement per block of height of the flutter, 0 for none.
        flutter_strength: f32 = 0.0..=MAX_BEND,
        /// Size of a flutter noise cell.
        flutter_scale: f32 = 0.1..=1000.0,
        /// Speed of the flutter along the wind, in blocks per second.
        flutter_speed: f32 = 0.0..=100.0,
        /// Characters the cards bend away from at once, 0 for none.
        max_interactors: usize = 0..=INTERACTOR_CAPACITY,
        /// How far from a character's feet cards bend away from it, 0 for none.
        interact_radius: f32 = 0.0..=16.0,
        /// Tip displacement per block of height at a character's feet, 0 for none.
        interact_strength: f32 = 0.0..=MAX_BEND,
    }
}

section! {
    /// The local agent debug channel (ADR 0027). Read only by builds with the debug_remote
    /// feature (never a player build); its address is always 127.0.0.1.
    "remote": RemoteLayer => RemoteSettings {
        /// HTTP port (cargo xtask fly-bench expects the default).
        port: u16 = 1024..=65535,
        /// Folder of screenshots and telemetry files, relative to the working directory.
        capture_dir: PathBuf = Any,
        /// Telemetry sample interval when game/telemetry does not give one.
        telemetry_interval_ms: u32 = 10..=60_000,
        /// Telemetry lines waiting for the writer thread; beyond, lines are dropped.
        telemetry_queue: usize = 1..=4096,
        /// Individual frame times kept per telemetry line.
        telemetry_max_frame_times: usize = 1..=100_000,
        /// Longest game/key hold, in frames.
        max_key_frames: u32 = 1..=36_000,
        /// Longest game/key hold given in milliseconds.
        max_key_duration_ms: u32 = 1..=600_000,
        /// Keys in one game/key request.
        max_keys_per_request: usize = 1..=16,
        /// game/key requests played at once.
        max_key_batches: usize = 1..=64,
        /// File the per-session bearer token is written to.
        token_file: PathBuf = Any,
        /// Largest request body accepted, in bytes.
        max_body_bytes: usize = 1024..=1_048_576,
        /// How long a request waits for the game to answer.
        request_timeout_ms: u64 = 100..=60_000,
        /// Socket read and write timeout.
        socket_timeout_ms: u64 = 100..=60_000,
    }
}

/// The `toon` section: a preset by name (its whole value set comes from the code presets) and
/// the outline toggle.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToonLayer {
    pub preset: Option<String>,
    pub outlines: Option<bool>,
}

/// A name of [`ToonPreset::ALL`].
struct PresetName;

fn preset_names() -> String {
    ToonPreset::ALL
        .iter()
        .map(|preset| format!("\"{}\"", preset.name()))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Rule<String> for PresetName {
    fn check(&self, value: &String) -> Result<(), String> {
        match ToonPreset::from_name(value) {
            Some(_) => Ok(()),
            None => Err(format!(
                "unknown preset {value:?}: expected one of {}",
                preset_names()
            )),
        }
    }

    fn describe(&self) -> Option<String> {
        Some(format!("One of {}.", preset_names()))
    }
}

impl Section for ToonLayer {
    type Resource = ToonSettings;
    const NAME: &'static str = "toon";

    fn doc_lines() -> &'static [&'static str] {
        &["The cartoon look (F3+T next preset, F3+O outlines)."]
    }

    fn read_field(&mut self, key: &str, value: Value, reader: &mut Reader<'_>) -> bool {
        match key {
            "preset" => self.preset = reader.value(&[Self::NAME, key], value, &PresetName),
            "outlines" => self.outlines = reader.value(&[Self::NAME, key], value, &Any),
            _ => return false,
        }
        true
    }

    fn apply(self, resource: &mut ToonSettings) {
        if let Some(preset) = self.preset.as_deref().and_then(ToonPreset::from_name) {
            resource.switch_to(preset);
        }
        if let Some(outlines) = self.outlines {
            resource.outline.enabled = outlines;
        }
    }

    fn write(&self, defaults: &ToonSettings, template: Template) -> Template {
        template
            .optional_field(
                "preset",
                &doc::<String, _>(&["Lighting preset."], &PresetName),
                self.preset.as_ref(),
                &defaults.preset.name().to_owned(),
            )
            .optional_field(
                "outlines",
                "Depth and normal outlines.",
                self.outlines.as_ref(),
                &defaults.outline.enabled,
            )
    }

    fn set_values(&self) -> Vec<String> {
        let preset = self.preset.as_ref().map(|p| format!("toon.preset = {p:?}"));
        let outlines = self.outlines.map(|o| format!("toon.outlines = {o}"));
        preset.into_iter().chain(outlines).collect()
    }
}

/// The `fly` section. The file holds milliseconds, the resource a `Duration`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlyLayer {
    pub double_tap_window_ms: Option<u64>,
}

/// Range of [`FlyLayer::double_tap_window_ms`]: below 100 ms a double tap is hard to do,
/// above 1 s two separate jumps toggle flight.
const DOUBLE_TAP_WINDOW_MS: std::ops::RangeInclusive<u64> = 100..=1000;

impl Section for FlyLayer {
    type Resource = FlyControls;
    const NAME: &'static str = "fly";

    fn doc_lines() -> &'static [&'static str] {
        &["Flight, where the server allows it."]
    }

    fn read_field(&mut self, key: &str, value: Value, reader: &mut Reader<'_>) -> bool {
        if key != "double_tap_window_ms" {
            return false;
        }
        self.double_tap_window_ms = reader.value(&[Self::NAME, key], value, &DOUBLE_TAP_WINDOW_MS);
        true
    }

    fn apply(self, resource: &mut FlyControls) {
        if let Some(ms) = self.double_tap_window_ms {
            resource.double_tap_window = Duration::from_millis(ms);
        }
    }

    fn write(&self, defaults: &FlyControls, template: Template) -> Template {
        let default_ms = u64::try_from(defaults.double_tap_window.as_millis()).unwrap_or(u64::MAX);
        template.optional_field(
            "double_tap_window_ms",
            &doc::<u64, _>(
                &["Longest gap between the two Space presses that toggle flight, in ms."],
                &DOUBLE_TAP_WINDOW_MS,
            ),
            self.double_tap_window_ms.as_ref(),
            &default_ms,
        )
    }

    fn set_values(&self) -> Vec<String> {
        self.double_tap_window_ms
            .map(|ms| format!("fly.double_tap_window_ms = {ms}"))
            .into_iter()
            .collect()
    }
}
