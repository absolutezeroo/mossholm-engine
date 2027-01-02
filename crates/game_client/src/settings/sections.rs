//! The sections of `client.ron`, one per settings resource. Each one overrides the scalar
//! fields of its resource; the resource's `Default` stays the code default. The debug
//! chords' keys, colours and graph scales stay code values for now: no section names them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use game_content::config::Template;
use ron::Value;
use serde::Deserialize;

use crate::character::AnimationSettings;
use crate::character::looks::{
    AppearanceSettings, ColorChoices, LayerChoices, PartNames, ShapeName,
};
use crate::creatures::CreatureSettings;
use crate::debug_options::free_camera::FreeCameraSettings;
use crate::debug_options::remote_settings::RemoteSettings;
use crate::debug_options::shown::{Shown, When};
use crate::debug_options::{DebugSettings, LightRead};
use crate::fields::read::{Any, Reader, Section, doc, section};
use crate::fields::{
    Apply, FieldMeta, FieldType, FieldValue, Level, Page, Scale, SettingKey, checked, kind_of,
};
use crate::input::pad::PadSettings;
use crate::input::{KeyBindings, KeyNames};
use crate::lying::LyingSettings;
use crate::net::connection::ConnectionSettings;
use crate::net::players::smoothing::OtherPlayersSettings;
use crate::particle_options::{Amount, MOST, ParticleSettings, Shine};
use crate::player::camera::OrbitCameraSettings;
use crate::player::control::FlyControls;
use crate::shading::fog::FogSettings;
use crate::shading::sky::options::{Clouds, Flashes, Precipitation, SkySettings};
use crate::sounds::options::{Echoes, SoundSettings};
use crate::sounds::subtitles::SubtitleSettings;
use crate::statuses::StatusSettings;
use crate::terrain::fall::FallSettings;
use crate::terrain::far::FarViewSettings;
use crate::terrain::meshing::{MAX_VIEW_BONUS, MeshingSettings};
use crate::texts::{InterfaceSettings, LanguageCode, WorldOrder};
use crate::ui::places::own::{Arrangement, OwnPlace, OwnPlaces};
use crate::video_options::{
    AntiAliasing, DisplayMode, FrameCap, Renderer, ScreenSize, VideoSettings, WindowPlace,
    WindowSettings,
};
use game_protocol::FAR_VIEW_MAX;

section! {
    /// Debug tools (the F3 overlay, its graphs, panels and views): how each is drawn.
    "debug": DebugLayer => DebugSettings {
        /// Samples kept per graphed diagnostic, one per frame (read at start-up).
        graph_history: usize = 16..=4096 => {
            apply: Apply::Restart,
        },
        /// Font size of the graph labels, in logical pixels.
        graph_font_size: f32 = 4.0..=64.0 => {
            apply: Apply::Restart,
        },
        /// Font size of the F3 text overlay, in logical pixels (read at start-up).
        overlay_font_size: f32 = 4.0..=64.0 => {
            apply: Apply::Restart,
        },
        /// Chunks whose borders are drawn around the player's chunk (1 = the 26 neighbours).
        chunk_border_radius: i32 = 0..=8,
        /// GPU and CPU time per render pass as diagnostics (read at start-up). Default: on
        /// in builds with the debug_remote feature, off otherwise.
        gpu_timings: bool = Any => {
            apply: Apply::Restart,
        },
        /// Times the game's own work, for the captures of the profiler. Default: on in builds with
        /// the debug_remote feature, off otherwise.
        profiler: bool = Any,
        /// Frames over which the chunks in view are counted (a slice of them per frame).
        visible_chunks_frames: u32 = 1..=240,
        /// Frames over which the triangles in view are added up for their panel (a slice of the
        /// chunks per frame).
        triangle_frames: u32 = 1..=240,
        /// Chunks counted block by block at the same time while the panel of the triangles is shown,
        /// each meshed once more on a background thread.
        triangle_counts: usize = 1..=64,
        /// Blocks listed by the panel of the triangles, those that draw the most.
        triangle_blocks: usize = 1..=64,
        /// Triangles from which a chunk is red on the heat map.
        triangle_heat: u64 = 100..=1000000 => {
            scale: Scale::Exponential,
        },
        /// Chunks away from the camera's whose merged faces are told and outlined; 0: its own alone.
        merged_radius: u32 = 0..=3,
        /// Chunks whose merged faces are found at the same time, each meshed once more on a background
        /// thread.
        merged_counts: usize = 1..=64,
        /// How wide the outlines of the merged faces are, in pixels.
        merged_line: f32 = 0.5..=16.0,
        /// Blocks around the camera whose light is written on the ground.
        light_radius: u32 = 2..=24,
        /// Which light is written there: "brightest" (of the two others), "blocks" (what they give, the
        /// strongest of its three colours) or "sky" (what falls from it, at noon).
        light_read: LightRead = Any,
        /// How tall the numbers of the light are, in blocks.
        light_size: f32 = 0.1..=1.0,
        /// How thick the lines of the numbers of the light are, in pixels.
        light_line: f32 = 0.5..=16.0,
        /// Sounds listed by their panel at most, of those heard and of those that are not.
        sound_lines: usize = 1..=64,
        /// Particle effects listed by their panel at most, those with the most particles.
        particle_lines: usize = 1..=64,
        /// The local player's last edits the block inspector keeps, shown by the F3 overlay
        /// (read at start-up); 0 turns the edit trace off.
        edit_trace: usize = 0..=256 => {
            apply: Apply::Restart,
        },
    }
}

section! {
    /// What F3 shows, each element apart: "never", "with_f3" or "always" (the Debug page of the options, F3+F6).
    "debug_screen": DebugScreenLayer => Shown {
        /// Where you are, to the hundredth of a block, and the free camera.
        coordinates: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The block you are in, its chunk, and where it is in the chunk.
        block_and_chunk: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The side you look toward, and the angle.
        facing: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// How fast you move along each axis.
        velocity: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// What the simulation knows of your movement: on the ground, flying, jumping.
        movement: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The speed chosen with the wheel while flying, where the server lets you fly.
        fly_speed: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The name of the block or the item you hold.
        holding: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// What the server last told of your inventory, slot by slot.
        inventory: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// Where the block under the crosshair is, its face and its name.
        target: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// All that is known of the block aimed at, why it changed, and your last edits.
        inspector: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The biome you are in, in single player.
        biome: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The biome of the cave you are in, in single player.
        cave_biome: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The hour, the day and the clock of the world.
        hour: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The weather where you are.
        weather: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// How many frames are drawn in a second, and the time of one.
        fps: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The card in use, and how the game speaks to it.
        renderer: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// How many chunks are loaded, and how many of them are drawn.
        chunks: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// What the server grants, and what was asked when it is more.
        view_distance: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// How far the far view goes, and the size of what it draws.
        far_view: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The chunks that wait to be made ready for the graphics card.
        mesh_queue: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The number of the simulation's tick, and the version of the protocol.
        tick: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// Whether the server answers, and how long its answer takes.
        connection: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// How long a tick of the server takes, and its chunks, in single player.
        server: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The time of each of the last frames.
        frame_graph: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The time of each of the server's last ticks, in single player.
        server_graph: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The chunks that wait to be drawn, and those sent to the graphics card in each frame.
        mesh_graph: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// Where the triangles go: by distance, by pass and by block, and what merging saves.
        triangles: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// How the faces of blocks merge in the chunk you look at, what stops them, and why the face
        /// you aim at goes no further.
        merging: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The light of the cell you aim at, where it comes from, what takes some of it on the way, and
        /// the one that creatures go by there, in single player.
        light: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// What is heard, what is not, and why.
        sounds: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// What each effect of the packs gives, costs and is refused.
        particles: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The edges of the chunk you are in, and of those around it. F3+G shows and hides them too.
        chunk_borders: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The box of every body, as the simulation has it. F3+B shows and hides them too.
        collision_boxes: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// Each chunk coloured by how many triangles it draws, blue to red.
        triangle_heat: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// Each face drawn around you, its sides coloured by what stops it: the panel "Merged faces"
        /// says which colour is what.
        merged_faces: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// The light of each place around you where one can stand, from 0 to 15, written on the ground.
        light_levels: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
        /// Only the particle effect you look at, the others set aside.
        particle_alone: When = Any => {
            page: Page::Debug,
            level: Level::Advanced,
        },
    }
}

section! {
    /// The F4 free camera.
    "free_camera": FreeCameraLayer => FreeCameraSettings {
        /// Speed in blocks per second, before the scroll scale.
        walk_speed: f32 = 0.1..=1000.0 => {
            scale: Scale::Exponential,
        },
        /// Speed with Left Shift held, in blocks per second, before the scroll scale.
        run_speed: f32 = 0.1..=5000.0 => {
            scale: Scale::Exponential,
        },
        /// Lowest scroll speed scale (a multiplier of both speeds).
        min_speed_scale: f32 = 0.001..=1.0 => {
            scale: Scale::Exponential,
        },
        /// Highest scroll speed scale.
        max_speed_scale: f32 = 1.0..=1000.0 => {
            scale: Scale::Exponential,
        },
        /// Each scroll line multiplies the speed by e^scroll_factor.
        scroll_factor: f32 = 0.0..=2.0,
        /// Mouse sensitivity: sensitivity / 180 radians per mouse count.
        sensitivity: f32 = 0.01..=10.0 => {
            scale: Scale::Exponential,
        },
    }
}

section! {
    /// Chunk meshes: how fast finished meshes are put in the scene, and in which order.
    "meshing": MeshingLayer => MeshingSettings {
        /// Threads the chunks are meshed on, theirs alone; 0: three in eight of the machine's
        /// logical cores, at most 8 (read at start-up).
        mesh_threads: usize = 0..=64 => {
            apply: Apply::Restart,
        },
        /// Works run at once behind the frame at most (chunks made, lit and meshed, and the far
        /// view), so that the frame keeps threads of the machine to itself; 0: half of them; as
        /// many as there are, or more: no limit (read at start-up).
        background_places: usize = 0..=256 => {
            apply: Apply::Restart,
        },
        /// Chunks handed at once to each of those threads at most: too few and they wait for
        /// the next frame, too many and a chunk is chosen long before it is meshed.
        mesh_tasks_per_thread: usize = 1..=256 => {
            scale: Scale::Exponential,
        },
        /// Main-thread milliseconds a frame may spend putting finished meshes in the scene.
        upload_budget_ms: f32 = 0.0..=100.0,
        /// Uploads done every frame whatever the time.
        min_uploads_per_frame: usize = 1..=1024 => {
            scale: Scale::Exponential,
        },
        /// Uploads per frame at most (raised to min_uploads_per_frame if lower).
        max_uploads_per_frame: usize = 1..=4096 => {
            scale: Scale::Exponential,
        },
        /// How strongly chunks in front of the camera come first: 0 nearest first, at 0.5 a
        /// chunk straight ahead ranks as if half as far.
        view_bonus: f32 = 0.0..=MAX_VIEW_BONUS,
        /// Degrees the camera turns before the chunks waiting for a mesh are ranked again.
        rerank_degrees: f32 = 0.0..=180.0,
        /// Main-thread milliseconds a frame may spend applying the chunks and changes
        /// received from the server; the rest waits for the next frames.
        arrival_budget_ms: f32 = 0.0..=100.0,
        /// Received messages applied every frame whatever the time.
        min_arrivals_per_frame: usize = 1..=4096 => {
            scale: Scale::Exponential,
        },
        /// Chunk unloads applied per frame at most (raised to min_arrivals_per_frame if lower).
        max_unloads_per_frame: usize = 1..=65536 => {
            scale: Scale::Exponential,
        },
        /// First size of the GPU buffers chunk meshes share, in MiB (read at start-up).
        mesh_slab_min_mib: u32 = 1..=256 => {
            apply: Apply::Restart,
        },
        /// Largest such buffer, in MiB; a full one is never copied (read at start-up).
        mesh_slab_max_mib: u32 = 8..=512 => {
            apply: Apply::Restart,
        },
        /// Factor such a buffer grows by, copying it whole (read at start-up).
        mesh_slab_growth: f32 = 1.1..=4.0 => {
            apply: Apply::Restart,
        },
        /// Shortest time between two walks of cave culling when only chunks changed, in ms
        /// (the camera entering another chunk walks at once).
        sight_rewalk_ms: u32 = 0..=5_000,
        /// Light that changes smoothly over the blocks, corners a little darker. Off, each face has
        /// one light, as large pixels: fewer triangles and less of the graphics card's memory.
        smooth_light: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Blocks with many holes are seen through near the player. Off, they are drawn whole at
        /// every distance: many more frames per second on a small graphics card.
        open_holes: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Chunks away from the player from which blocks with holes are drawn closed, where the
        /// packs say so: far fewer triangles; 0 never closes them.
        fill_holes_from: u32 = 0..=64,
        /// Light events the light thread may have waiting before world messages wait too
        /// (chunks stay unacknowledged, so the server slows down; nothing is dropped).
        max_light_backlog: u32 = 1..=1_000_000 => {
            scale: Scale::Exponential,
        },
        /// Memory the messages waiting to be applied may take, in MiB; a server that sends
        /// more is left (an honest one never comes near).
        max_inbox_mib: u32 = 128..=4_096 => {
            scale: Scale::Exponential,
        },
        /// Memory the chunks a server sent may take with their light, in MiB; a server that
        /// goes past it is left (an honest one never comes near).
        max_world_mib: u32 = 1_024..=65_536 => {
            scale: Scale::Exponential,
        },
    }
}

section! {
    /// The third-person camera that orbits the player.
    "orbit_camera": OrbitCameraLayer => OrbitCameraSettings {
        /// Radians the camera turns per mouse count.
        mouse_sensitivity: f32 = 0.0001..=0.1 => {
            scale: Scale::Exponential,
            page: Page::Controls,
            level: Level::Player,
            percent: true,
        },
        /// Moving the mouse right looks left.
        invert_x: bool = Any => {
            page: Page::Controls,
            level: Level::Player,
        },
        /// Moving the mouse up looks down.
        invert_y: bool = Any => {
            page: Page::Controls,
            level: Level::Player,
        },
        /// Nearest scroll zoom, in blocks behind the player's eyes.
        zoom_min: f32 = 0.5..=10.0 => {
            level: Level::Advanced,
        },
        /// Farthest scroll zoom, in blocks behind the player's eyes.
        zoom_max: f32 = 10.0..=100.0 => {
            level: Level::Advanced,
        },
        /// Blocks of zoom per scroll line.
        zoom_per_line: f32 = 0.1..=10.0 => {
            level: Level::Advanced,
        },
        /// How fast the camera eases to the zoom and back out after a wall, per second.
        distance_lambda: f32 = 0.1..=100.0,
        /// Blocks kept between the camera and the first solid block behind it.
        collision_margin: f32 = 0.0..=1.0,
        /// Half size of the square of extra collision rays around the camera, in blocks.
        collision_spread: f32 = 0.0..=1.0,
        /// Below this camera distance, in blocks, the player's model is hidden.
        hide_target_distance: f32 = 0.0..=5.0,
        /// Whether a session starts in first person (F5 switches to third person and back).
        first_person: bool = Any => {
            page: Page::Controls,
            level: Level::Player,
            apply: Apply::NextSession,
        },
        /// See your own body in first person.
        first_person_body: bool = Any => {
            page: Page::Controls,
            level: Level::Player,
        },
        /// How much the view moves with your steps in first person; 0 keeps it still.
        view_bob: f32 = 0.0..=1.0 => {
            page: Page::Controls,
            level: Level::Player,
        },
        /// How fast the eye catches up after a step up or down a partial block, in blocks per
        /// second; 0 shows the step as it is.
        step_smoothing_rate: f32 = 0.0..=20.0 => {
            level: Level::Advanced,
        },
        /// The most the eye lags behind a step, in blocks.
        step_smoothing_max: f32 = 0.0..=1.0 => {
            level: Level::Advanced,
        },
        /// How fast the player drawn joins its real position when the server corrects it, per
        /// second; 0 shows the correction as it is.
        correction_smoothing_rate: f32 = 0.0..=60.0 => {
            level: Level::Advanced,
        },
        /// The longest correction eased in, in blocks; a longer one is shown as it is.
        correction_smoothing_max: f32 = 0.0..=8.0 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// How the other players are drawn: a little in the past, moving between the states the
    /// server sent.
    "other_players": OtherPlayersLayer => OtherPlayersSettings {
        /// How far in the past they are drawn, in ms: longer hides more lost or late updates;
        /// 0 draws each state as it arrives, in jumps.
        delay_ms: u64 = 0..=500 => {
            level: Level::Advanced,
        },
        /// A move longer than this, in blocks, that the player's speed does not explain is a
        /// teleport: shown at once.
        jump_blocks: f32 = 0.0..=8.0 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// Character animation, picked from each character's simulated motion.
    "animation": AnimationLayer => AnimationSettings {
        /// Below this horizontal speed (blocks/s) a character on the ground idles.
        idle_max_speed: f32 = 0.0..=5.0,
        /// Downward speed (blocks/s) past which a character that left the ground falls.
        fall_min_speed: f32 = 0.0..=50.0,
        /// Slowest playback of the swim, as a multiplier of the clip's speed.
        playback_min: f32 = 0.1..=1.0,
        /// Fastest playback of the swim, as a multiplier of the clip's speed.
        playback_max: f32 = 1.0..=4.0,
        /// Speed (blocks/s) above which the model turns towards its movement.
        face_min_speed: f32 = 0.0..=5.0,
        /// How fast the model turns towards its movement, per second.
        turn_rate: f32 = 0.1..=100.0,
        /// Crossfade into a walk, run, idle or fall clip, and out of an arm's swing, in ms.
        fade_ms: u64 = 0..=2000,
        /// Crossfade into the jump start and landing clips, and into an arm's swing, in ms.
        jump_fade_ms: u64 = 0..=2000,
        /// How much the arm that carries something moves with your steps in first person; 0 keeps
        /// it still.
        hand_motion: f32 = 0.0..=1.0 => {
            page: Page::Controls,
            level: Level::Player,
        },
    }
}

section! {
    /// Your character's look, over the game's defaults (sent to the server at each connection;
    /// names it does not know are replaced by its defaults).
    "appearance": AppearanceLayer => AppearanceSettings {
        /// Body shape.
        shape: String = ShapeName => {
            level: Level::Advanced,
        },
        /// A skin layer per category.
        layers: BTreeMap<String, String> = LayerChoices => {
            level: Level::Advanced,
        },
        /// A palette entry per colour channel.
        colors: BTreeMap<String, u8> = ColorChoices => {
            level: Level::Advanced,
        },
        /// What you wear beside your clothes, that the packs of a world bring: wings, a tail, a hat.
        parts: BTreeSet<String> = PartNames => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// What you read in the game.
    "interface": InterfaceLayer => InterfaceSettings {
        /// The language of the menus and messages, named as its file in the packs: "en", "pt_br".
        /// A text it does not have is shown in English.
        language: LanguageCode = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// How large the menus, the texts and what is shown over the game are. In a small window a
        /// large interface is brought back to what fits.
        scale: f32 = 0.5..=3.0 => {
            step: 0.25,
            page: Page::Video,
            level: Level::Player,
            on_release: true,
            percent: true,
        },
        /// How much larger the words are than the rest, in the menus, the screens and over the game.
        /// What does not fit any more wraps, or is scrolled.
        text_scale: f32 = 1.0..=1.5 => {
            step: 0.05,
            page: Page::Video,
            level: Level::Player,
            on_release: true,
            percent: true,
        },
        /// Nothing is seen through what is behind words, borders are brighter, and what the
        /// keyboard is on is marked wider.
        contrast: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// How opaque what is shown over the game is. The notices and the messages always are.
        hud_opacity: f32 = 0.3..=1.0 => {
            step: 0.05,
            page: Page::Video,
            level: Level::Player,
            percent: true,
        },
        /// The menus open and their buttons light up at once, without fading nor moving.
        less_motion: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// What the world list is ordered by: "played" (last played), "name" or "trouble" (those that
        /// cannot be played as they are). The list writes it itself.
        world_order: WorldOrder = Any => {
            level: Level::Advanced,
        },
        /// The world list is in the opposite order. The list writes it itself.
        world_order_reversed: bool = Any => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// Your keys.
    "keys": KeysLayer => KeyBindings {
        /// The keys of each action you changed, by its name; the others keep theirs. For
        /// example { "mossholm.jump": ["Space", "MouseBack"], "mossholm.sneak": [] }: [] is no
        /// key. A key is named by its place on a US keyboard (KeyW is Z on an AZERTY one).
        bindings: BTreeMap<String, KeyNames> = Any => {
            level: Level::Advanced,
        },
        /// The buttons of a controller for each action you changed, by its name, as the keys. For
        /// example { "mossholm.jump": ["PadWest"], "mossholm.sneak": [] }. A button is named by its
        /// place (PadSouth is A, or a cross), the left stick by its ways (StickUp).
        pads: BTreeMap<String, KeyNames> = Any => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// A controller: its sticks. Its buttons are in "keys".
    "pad": PadLayer => PadSettings {
        /// How fast the right stick looks, pushed whole.
        look_speed: f32 = 100.0..=5000.0 => {
            scale: Scale::Exponential,
            page: Page::Pad,
            level: Level::Player,
            percent: true,
        },
        /// Pushing the right stick up looks down.
        invert_y: bool = Any => {
            page: Page::Pad,
            level: Level::Player,
        },
        /// How far from its middle the right stick begins to look. Raise it if the view turns alone.
        dead_zone: f32 = 0.0..=0.9 => {
            step: 0.01,
            page: Page::Pad,
            level: Level::Player,
        },
        /// How far a stick is pushed to walk, or to move in a menu.
        stick_press: f32 = 0.1..=0.95 => {
            step: 0.05,
            level: Level::Advanced,
        },
        /// How long a way is held in a menu before it repeats, in milliseconds.
        repeat_after_ms: u64 = 100..=2000 => {
            level: Level::Advanced,
        },
        /// Between two repeats of a way held in a menu, in milliseconds.
        repeat_every_ms: u64 = 20..=1000 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// The picture: field of view, window, frame rate.
    "video": VideoLayer => VideoSettings {
        /// How wide you see, measured from top to bottom.
        fov_degrees: f32 = 30.0..=110.0 => {
            step: 1.0,
            page: Page::Video,
            level: Level::Player,
        },
        /// How much what is dark is lifted: 0 as the world is made, 1 to see well in a cave or at
        /// night. Full daylight does not change.
        brightness: f32 = 0.0..=1.0 => {
            step: 0.05,
            page: Page::Video,
            level: Level::Player,
        },
        /// "windowed", "fullscreen" (a borderless window over the screen) or "exclusive" (the
        /// game alone on the screen).
        display_mode: DisplayMode = Any => {
            page: Page::Video,
            level: Level::Player,
            confirm: true,
        },
        /// The picture's size in exclusive fullscreen, at the screen's highest rate for it:
        /// "auto" (the screen's own) or a size such as "1920x1080".
        exclusive_size: ScreenSize = Any => {
            page: Page::Video,
            level: Level::Player,
            confirm: true,
        },
        /// Waits for the screen before each frame: no torn picture, a little more delay.
        vsync: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// "off", "display" (the screen's own rate) or "custom" (max_fps).
        frame_cap: FrameCap = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Frames per second at most, when frame_cap is "custom".
        max_fps: u32 = 30..=500 => {
            step: 5.0,
            page: Page::Video,
            level: Level::Player,
        },
        /// Smooths the edges of blocks and characters: "4x" or "off". "off" takes less of the
        /// graphics card, its memory too, most of all on a large screen.
        anti_aliasing: AntiAliasing = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Blocks whose texture moves. Off, each keeps one image.
        animated_textures: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Blocks with parts that turn, swing or slide. Off, each part is still, and where its
        /// block's state puts it at once.
        animated_blocks: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Leaves out what hides behind hills and walls: the same picture for less work of the
        /// graphics card. Off only to look for a fault.
        skip_covered: bool = Any => {
            page: Page::Video,
            level: Level::Advanced,
        },
        /// Leaves out the sides of the land that face away from you: the same picture for less work
        /// of the graphics card, and a little more of its memory. Off only to look for a fault.
        skip_turned: bool = Any => {
            page: Page::Video,
            level: Level::Advanced,
            apply: Apply::Restart,
        },
        /// What draws the game: "auto", "vulkan" or "dx12" (Windows). One this machine cannot
        /// use gives way to "auto"; F3 shows the one in use.
        renderer: Renderer = Any => {
            page: Page::Video,
            level: Level::Player,
            apply: Apply::Restart,
        },
        /// Memory the game may take from the graphics card, in MiB. Past it the view distance is
        /// lowered until you leave the world: keep it under what the card has, or the game may
        /// have to close.
        memory_limit_mib: u32 = 1_024..=24_576 => {
            step: 256.0,
            page: Page::Video,
            level: Level::Player,
            on_release: true,
        },
        /// How long you are told that the view distance was lowered for it, in seconds.
        memory_notice_s: u32 = 1..=600,
    }
}

section! {
    /// The window when it does not cover the screen. The game writes the size and the place
    /// itself, once the window is still.
    "window": WindowLayer => WindowSettings {
        /// Opens the window where it was left.
        remember: bool = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Width inside the borders.
        width: u32 = 320..=16384 => {
            apply: Apply::Restart,
            level: Level::Advanced,
        },
        /// Height inside the borders.
        height: u32 = 240..=16384 => {
            apply: Apply::Restart,
            level: Level::Advanced,
        },
        /// The top left corner on the desktop, "x,y" in pixels, or "auto" (the system chooses).
        position: WindowPlace = Any => {
            apply: Apply::Restart,
            level: Level::Advanced,
        },
        /// Whether the window fills the screen, borders and task bar kept.
        maximized: bool = Any => {
            apply: Apply::Restart,
            level: Level::Advanced,
        },
    }
}

section! {
    /// The distance fog, fitted to the view distance the server grants.
    "fog": FogLayer => FogSettings {
        /// Where the fog starts, as a fraction of where it is opaque.
        start_fraction: f32 = 0.0..=1.0 => {
            page: Page::Video,
            level: Level::Player,
        },
        /// The fog is opaque no nearer than this, in blocks, whatever the view distance.
        min_end: f32 = 1.0..=1024.0 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// The sky of the packs: what of it is drawn, and how.
    "sky": SkyLayer => SkySettings {
        /// Clouds: "off", "flat" (a sheet, lighter for the graphics card) or "boxes".
        clouds: Clouds = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// How far clouds are drawn, in blocks.
        cloud_distance: f32 = 128.0..=SkySettings::MAX_CLOUD_DISTANCE => {
            level: Level::Advanced,
        },
        /// What falls from the sky: "off", "near" (5 blocks around) or "far" (10 blocks, heavier for
        /// the graphics card).
        precipitation: Precipitation = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Strikes of a storm: "off", "reduced" (the strike alone) or "full" (the whole sky lights up a
        /// little, once a second at most).
        flashes: Flashes = Any => {
            page: Page::Video,
            level: Level::Player,
        },
    }
}

section! {
    /// The particles of the packs: how many show, and how often what players do gives some.
    "particles": ParticlesLayer => ParticleSettings {
        /// Particles: "off", "reduced" (about a third of them, and all that warn of a danger) or "full".
        amount: Amount = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Particles that shine: "full", "soft" (half as bright, and none flickers fast) or "steady" (none
        /// adds its light to what is behind it, nor flickers).
        shine: Shine = Any => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Particles at once at most: the next ones do not come.
        most: usize = 64..=MOST => {
            level: Level::Advanced,
            scale: Scale::Exponential,
        },
        /// The share of them that what only decorates a place may fill: near, all of it, and half of it far
        /// away.
        decor_share: f32 = 0.0..=1.0 => {
            level: Level::Advanced,
            percent: true,
        },
        /// The share of them kept for what warns of a danger.
        kept_for_warnings: f32 = 0.0..=0.5 => {
            level: Level::Advanced,
            percent: true,
        },
        /// Blocks a player goes on the ground between two steps that are seen and heard.
        step_blocks: f32 = 0.25..=8.0 => {
            level: Level::Advanced,
        },
        /// How fast a player reaches the ground for it to be seen and heard, in blocks per second.
        landing_speed: f32 = 1.0..=60.0 => {
            level: Level::Advanced,
        },
        /// Milliseconds between two strikes on a block being mined.
        struck_ms: u32 = 50..=2000 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// The stacks of items that lie in the world.
    "lying": LyingLayer => LyingSettings {
        /// How far the items on the ground are drawn, in blocks: no further than the server tells of
        /// them, 128 blocks unless its settings say otherwise.
        distance: f32 = 8.0..=512.0 => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Items on the ground drawn at once at most, the nearest first.
        most: usize = 16..=16384 => {
            level: Level::Advanced,
            scale: Scale::Exponential,
        },
    }
}

section! {
    /// The creatures near the player.
    "creatures": CreaturesLayer => CreatureSettings {
        /// How far creatures are drawn, in blocks: no further than the server tells of them, about 128
        /// blocks unless its settings say otherwise.
        distance: f32 = 16.0..=512.0 => {
            page: Page::Video,
            level: Level::Player,
        },
        /// Creatures drawn at once at most, the nearest first.
        most: usize = 16..=4096 => {
            level: Level::Advanced,
            scale: Scale::Exponential,
        },
        /// How fast creatures turn to where they go, per second.
        turn_rate: f32 = 1.0..=60.0 => {
            level: Level::Advanced,
        },
        /// Small life around you at once at most, which only makes a place alive; 0 shows none.
        critters: usize = 0..=512 => {
            page: Page::Video,
            level: Level::Player,
        },
    }
}

section! {
    /// What statuses and harms do to the player's own view.
    "statuses": StatusesLayer => StatusSettings {
        /// How strong the colours are that a status or a harm lays over the view; 0 shows none.
        veil: f32 = 0.0..=1.0 => {
            page: Page::Video,
            level: Level::Player,
            percent: true,
        },
        /// How much the view leans when the player is struck; 0 keeps it still.
        lean: f32 = 0.0..=1.0 => {
            page: Page::Video,
            level: Level::Player,
            percent: true,
        },
    }
}

section! {
    /// Where what is shown over the game stands. The screen of the pause that arranges it writes this itself.
    "displays": DisplaysLayer => Arrangement {
        /// What you changed of each display, by its name; the others are where their pack says. For
        /// example { "block_bar": (from: "bottom", x: 0, y: -40, size: 120) }: 40 pixels above the
        /// middle of the lower edge, and a fifth larger; (hidden: true) hides one.
        places: BTreeMap<String, OwnPlace> = OwnPlaces => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// What is heard: how loud, and how well the place one is in is taken into account.
    "sounds": SoundsLayer => SoundSettings {
        /// How loud everything is, all the others together.
        master: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud blocks are.
        blocks: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud players are: their steps, their strikes, their emotes.
        players: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud creatures are.
        creatures: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud the places one is in are: the wind, the birds, the depths.
        places: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud the weather is.
        weather: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud the menus are.
        interface: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// How loud the music is.
        music: f32 = 0.0..=1.0 => {
            page: Page::Audio,
            level: Level::Player,
            percent: true,
        },
        /// What a place gives back of a sound: "off", "reduced" (worked out less finely) or "full".
        echoes: Echoes = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// What is between a sound and the ear muffles it.
        walls: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Silent while the window is not in front.
        only_in_front: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Sounds at once at most: the faintest give way.
        most: usize = 8..=128 => {
            level: Level::Advanced,
        },
        /// The share of them kept for what warns of a danger.
        kept_for_warnings: f32 = 0.0..=0.5 => {
            level: Level::Advanced,
            percent: true,
        },
    }
}

section! {
    /// What is heard, in words, for who does not hear it.
    "subtitles": SubtitlesLayer => SubtitleSettings {
        /// Written over the game: what is heard, and from where.
        shown: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for what happens to blocks, and what they do.
        blocks: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for what players do.
        players: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for what creatures do.
        creatures: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for the places one is in.
        places: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for the weather.
        weather: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for the music.
        music: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// Written for the steps and the strikes of your own player too.
        own: bool = Any => {
            page: Page::Audio,
            level: Level::Player,
        },
        /// How long one stays after the last time it is heard, in milliseconds.
        stays_ms: u64 = 500..=20_000 => {
            level: Level::Advanced,
        },
        /// Subtitles at once at most: the oldest gives its place.
        most: usize = 1..=32 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// The far view: the land the server sends as surface tiles beyond the full chunks.
    "far_view": FarViewLayer => FarViewSettings {
        /// How far to see, in chunks around your chunk (0: no far view); the server caps it.
        chunks: u8 = 0..=FAR_VIEW_MAX => {
            step: 1.0,
            page: Page::Video,
            level: Level::Player,
            on_release: true,
        },
        /// Main-thread milliseconds a frame may spend applying the tiles received; the rest
        /// waits for the next frames.
        inbox_budget_ms: f32 = 0.0..=100.0,
        /// Tile meshes built at once on the background threads.
        max_tile_meshes_in_flight: usize = 1..=256,
        /// Finished tile meshes put in the scene per frame at most.
        max_tile_uploads_per_frame: usize = 1..=1024 => {
            scale: Scale::Exponential,
        },
        /// Chunks around the camera, on each side, where full chunks hide the far view (read
        /// at start-up); must reach the farthest full chunk drawn.
        drawn_mask_radius: u32 = 1..=FarViewSettings::MAX_DRAWN_MASK_RADIUS => {
            apply: Apply::Restart,
        },
        /// Far messages waiting to be applied at most; the rest is dropped.
        max_inbox: usize = 16..=65_536 => {
            scale: Scale::Exponential,
        },
        /// Far tiles held at most; tiles past it are dropped.
        max_tiles_held: usize = 64..=65_536 => {
            scale: Scale::Exponential,
        },
    }
}

section! {
    /// What falls: a structure cut from the ground, and the blocks that come down when nothing is
    /// left under them (ADR 0045).
    "fall": FallLayer => FallSettings {
        /// How long a structure takes to reach the ground, in milliseconds.
        fall_ms: u64 = 100..=10_000 => {
            level: Level::Advanced,
        },
        /// How long a structure lies there before it goes, in milliseconds.
        rest_ms: u64 = 0..=10_000 => {
            level: Level::Advanced,
        },
        /// How long a block takes to come down one block, in milliseconds: four take twice that.
        drop_ms: u64 = 20..=2_000 => {
            level: Level::Advanced,
        },
        /// The longest a block takes to come down, however far, in milliseconds.
        drop_max_ms: u64 = 50..=10_000 => {
            level: Level::Advanced,
        },
    }
}

section! {
    /// Joining a server and playing on it (single player ignores the retries).
    "connection": ConnectionLayer => ConnectionSettings {
        /// Wait before the second attempt to reach the server, in ms; it doubles after each
        /// failure.
        first_retry_ms: u64 = 100..=60_000 => {
            scale: Scale::Exponential,
        },
        /// Longest wait between two attempts, in ms.
        max_retry_ms: u64 = 1_000..=600_000 => {
            scale: Scale::Exponential,
        },
        /// Longest wait, once connected, for the server to send its content and let the player
        /// into the world, in ms.
        pre_game_timeout_ms: u64 = 1_000..=600_000 => {
            scale: Scale::Exponential,
        },
        /// Most megabytes of servers' files kept to be drawn again without a download.
        server_files_cache_mb: u64 = 64..=4096 => {
            scale: Scale::Exponential,
        },
        /// Longest wait for a LAN host's invitation (the access code's answer), in ms.
        invitation_timeout_ms: u64 = 500..=30_000 => {
            scale: Scale::Exponential,
        },
        /// How long a world heard on the LAN stays listed without being heard again, in ms.
        lan_world_expiry_ms: u64 = 6_000..=60_000 => {
            scale: Scale::Exponential,
        },
        /// How long a block you changed waits for the server's answer before it is put back as
        /// the server has it, in ms. Under 5 s, a short cut of the network may show changes undone,
        /// then done again.
        edit_answer_timeout_ms: u64 = 4_000..=60_000 => {
            scale: Scale::Exponential,
        },
        /// How long a stack you put down in an inventory waits for the server's answer before it is
        /// shown back in its slot, in ms. Under your connection's delay, stacks may flicker.
        slot_answer_timeout_ms: u64 = 100..=5_000 => {
            scale: Scale::Exponential,
        },
        /// Longest wait, once in the world, for the land around you to be drawn before the
        /// loading screen goes, in ms.
        land_timeout_ms: u64 = 500..=60_000 => {
            scale: Scale::Exponential,
        },
        /// How long the server may stay silent before the game says that it does not answer, in
        /// ms. Under 1 s, a short cut of the network may show it.
        silence_notice_ms: u64 = 500..=15_000 => {
            scale: Scale::Exponential,
        },
    }
}

section! {
    /// The local agent debug channel (ADR 0027). Read only by builds with the debug_remote
    /// feature (never a player build); its address is always 127.0.0.1.
    "remote": RemoteLayer => RemoteSettings {
        /// HTTP port (cargo xtask fly-bench expects the default).
        port: u16 = 1024..=65535 => {
            apply: Apply::Restart,
        },
        /// The game runs without a window and draws into an image, for an agent that plays
        /// while someone uses the computer (ADR 0054). Give it a client.ron of its own.
        offscreen: bool = Any => {
            apply: Apply::Restart,
        },
        /// Width of the image.
        offscreen_width: u32 = 320..=3840 => {
            apply: Apply::Restart,
        },
        /// Height of the image.
        offscreen_height: u32 = 240..=2160 => {
            apply: Apply::Restart,
        },
        /// Frames per second at most without a window.
        offscreen_fps: u32 = 1..=1000 => {
            apply: Apply::Restart,
        },
        /// Folder of screenshots and telemetry files, relative to the working directory.
        capture_dir: PathBuf = Any,
        /// Telemetry sample interval when game/telemetry does not give one.
        telemetry_interval_ms: u32 = 10..=60_000 => {
            scale: Scale::Exponential,
        },
        /// Telemetry lines waiting for the writer thread; beyond, lines are dropped.
        telemetry_queue: usize = 1..=4096,
        /// Individual frame times kept per telemetry line.
        telemetry_max_frame_times: usize = 1..=100_000,
        /// Events a capture (game/capture) keeps per thread; beyond, the oldest go.
        capture_events: usize = 1_024..=4_194_304 => {
            scale: Scale::Exponential,
        },
        /// Longest game/key hold, in frames.
        max_key_frames: u32 = 1..=36_000,
        /// Longest game/key hold given in milliseconds.
        max_key_duration_ms: u32 = 1..=600_000 => {
            scale: Scale::Exponential,
        },
        /// Keys in one game/key request.
        max_keys_per_request: usize = 1..=16,
        /// game/key requests played at once.
        max_key_batches: usize = 1..=64,
        /// File the per-session bearer token is written to.
        token_file: PathBuf = Any => {
            apply: Apply::Restart,
        },
        /// Largest request body accepted, in bytes.
        max_body_bytes: usize = 1024..=1_048_576 => {
            scale: Scale::Exponential,
            apply: Apply::Restart,
        },
        /// How long a request waits for the game to answer.
        request_timeout_ms: u64 = 100..=60_000 => {
            scale: Scale::Exponential,
            apply: Apply::Restart,
        },
        /// Socket read and write timeout.
        socket_timeout_ms: u64 = 100..=60_000 => {
            scale: Scale::Exponential,
            apply: Apply::Restart,
        },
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

const DOUBLE_TAP_WINDOW_DOC: &[&str] =
    &["Longest gap between the two Space presses that toggle flight, in ms."];

/// The resource's window in the file's unit.
fn window_ms(controls: &FlyControls) -> u64 {
    u64::try_from(controls.double_tap_window.as_millis()).unwrap_or(u64::MAX)
}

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
        template.optional_field(
            "double_tap_window_ms",
            &doc::<u64, _>(DOUBLE_TAP_WINDOW_DOC, &DOUBLE_TAP_WINDOW_MS),
            self.double_tap_window_ms.as_ref(),
            &window_ms(defaults),
        )
    }

    fn set_values(&self) -> Vec<String> {
        self.double_tap_window_ms
            .map(|ms| format!("fly.double_tap_window_ms = {ms}"))
            .into_iter()
            .collect()
    }

    fn fields() -> Vec<FieldMeta> {
        vec![FieldMeta {
            page: Page::Controls,
            level: Level::Player,
            ..FieldMeta::new(
                SettingKey::new(Self::NAME, "double_tap_window_ms"),
                DOUBLE_TAP_WINDOW_DOC,
                kind_of::<u64, _>(&DOUBLE_TAP_WINDOW_MS),
            )
        }]
    }

    fn value_of(resource: &FlyControls, field: &str) -> Option<FieldValue> {
        (field == "double_tap_window_ms").then(|| window_ms(resource).to_value())
    }

    fn set_field(&mut self, field: &str, value: Option<FieldValue>) -> Option<Result<(), String>> {
        (field == "double_tap_window_ms").then(|| {
            checked(value, &DOUBLE_TAP_WINDOW_MS).map(|value| self.double_tap_window_ms = value)
        })
    }

    fn copy_field(from: &FlyControls, to: &mut FlyControls, field: &str) {
        if field == "double_tap_window_ms" {
            to.double_tap_window = from.double_tap_window;
        }
    }
}
