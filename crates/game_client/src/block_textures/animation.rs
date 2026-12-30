//! Animated block textures (ADR 0022 stage C): the table the terrain shader reads to turn a
//! face's layer number into the images to show now, and the clock that moves it. A chunk's mesh
//! never changes for an animation: only a few numbers per playing layer are written each frame.
//!
//! One storage buffer of `vec4<u32>` ([`FRAMES_BINDING`]): first a row per layer number a vertex
//! can carry ([`MAX_LAYER_NUMBERS`]), then the time slots of every animation
//! ([`game_content::texture_meta::Timeline`]) and the tiles chosen by position (`Tiling::Repeat`,
//! `Tiling::Random`):
//!
//! - layer row: the image of a still layer, its first slot's row, its number of slots (0: still)
//!   with [`SCATTERED`], and where it is, in slots, as `f32` bits; or, with [`RANDOM`] or
//!   [`REPEAT`], its first tile's row, its number of tiles and the picture's width in tiles;
//!   Each with [`HOLES`] where the texture's holes are drawn closed from afar;
//! - slot row: the image, the next one, and the fade between them at the slot's start and end,
//!   as `f32` bits (0 the image, 1 the next one).
//!
//! An image is written with its glow (ADR 0022): the image's own number in the low 16
//! bits, the glow's above them (0: none) and [`TINTED_GLOW`].
//!
//! The clock is `f64` on this side, so nothing wraps nor loses precision however long the game
//! runs (Bevy's shader time wraps every hour).

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_content::{appearance::MAX_LAYER_NUMBERS, texture_meta::Timeline};

use crate::video_options::VideoSettings;

/// The binding of the table: `TerrainExtension::frames`'s, mirrored by `terrain.wesl` (checked
/// by a test).
#[cfg(test)]
pub const FRAMES_BINDING: u32 = 114;

/// Set in a layer row's slot count when each block is ahead by its own share.
pub const SCATTERED: u32 = 1 << 31;
/// Set in a layer row's slot count when its slots are tiles, one drawn by the hash of each
/// block's position.
pub const RANDOM: u32 = 1 << 30;
/// Set in a layer row's slot count when its slots are the tiles of one picture, laid row by
/// row over the blocks; the row's last value is the picture's width in tiles.
pub const REPEAT: u32 = 1 << 29;

/// Set in a layer row's slot count when the holes of its texture, drawn among the opaque faces,
/// are closed ones, in the shade (`filled_afar`).
pub const HOLES: u32 = 1 << 28;

/// Set in an image's word when its glow is multiplied by the block's tint.
pub const TINTED_GLOW: u32 = 1 << 31;

/// The word of `image` drawn with its `glow`, another image and whether it is tinted.
pub fn with_glow(image: u32, glow: Option<(u32, bool)>) -> u32 {
    // The array holds a few thousand images at most, far under 15 bits (GPUs' own limit).
    glow.filter(|(glow, _)| *glow < 1 << 15)
        .map_or(image, |(glow, tinted)| {
            image | glow << 16 | if tinted { TINTED_GLOW } else { 0 }
        })
}

/// One layer number that plays: what the clock moves.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Player {
    row: usize,
    slots: u32,
    slot_ms: u32,
    /// In thousandths of the texture's own speed.
    speed: i32,
}

impl Player {
    /// Where it is after `ms`, in slots: `0.0..slots`.
    fn position(&self, ms: f64) -> f32 {
        let slots = f64::from(self.slots.max(1));
        let played = ms * f64::from(self.speed) / 1000.0 / f64::from(self.slot_ms.max(1));
        let position = played.rem_euclid(slots) as f32;
        // `f32` may round up to the end, which is the start again.
        if position < self.slots as f32 {
            position
        } else {
            0.0
        }
    }
}

/// The table's rows and what plays in it.
#[derive(Clone, PartialEq, Debug)]
pub struct FrameTable {
    rows: Vec<[u32; 4]>,
    players: Vec<Player>,
}

/// An animation in the texture array: its timeline and the array's image of each frame.
pub struct PlacedAnimation<'a> {
    pub timeline: &'a Timeline,
    pub images: Vec<u32>,
}

impl FrameTable {
    /// Every layer number showing the image of the same number.
    pub fn still() -> Self {
        let rows = (0..MAX_LAYER_NUMBERS)
            .map(|layer| [u32::try_from(layer).unwrap_or(0), 0, 0, 0])
            .collect();
        Self {
            rows,
            players: Vec::new(),
        }
    }

    /// Layer number `layer` always shows `image`.
    pub fn show(&mut self, layer: u16, image: u32) {
        if let Some(row) = self.rows.get_mut(usize::from(layer)) {
            *row = [image, 0, 0, 0];
        }
    }

    /// Adds an animation's slots; the row of the first, for [`play`](Self::play).
    pub fn add(&mut self, animation: &PlacedAnimation<'_>) -> usize {
        let first = self.rows.len();
        let image = |frame: u16| {
            animation
                .images
                .get(usize::from(frame))
                .copied()
                .unwrap_or_default()
        };
        let share = |fade: u16| (f32::from(fade) / f32::from(u16::MAX)).to_bits();
        self.rows
            .extend(animation.timeline.slots.iter().map(|slot| {
                [
                    image(slot.frame),
                    image(slot.next),
                    share(slot.fade.0),
                    share(slot.fade.1),
                ]
            }));
        first
    }

    /// Layer number `layer` plays the animation added at `first`, at `speed` thousandths of
    /// its own.
    pub fn play(&mut self, layer: u16, timeline: &Timeline, first: usize, speed: i32) {
        let row = usize::from(layer);
        let (Ok(slots), Ok(start)) = (u32::try_from(timeline.slots.len()), u32::try_from(first))
        else {
            return;
        };
        let scattered = if timeline.scattered { SCATTERED } else { 0 };
        if let Some(slot) = self.rows.get_mut(row).filter(|_| speed != 0) {
            slot[1] = start;
            slot[2] = slots | scattered;
            self.players.push(Player {
                row,
                slots,
                slot_ms: timeline.slot_ms,
                speed,
            });
        }
    }

    /// Layer number `layer` shows one of `images`, by the block's position: at random, or as a
    /// picture `width` tiles wide laid over the blocks.
    pub fn tile(&mut self, layer: u16, images: impl IntoIterator<Item = u32>, width: Option<u16>) {
        let first = self.rows.len();
        self.rows
            .extend(images.into_iter().map(|image| [image, image, 0, 0]));
        let count = self.rows.len() - first;
        let (Ok(count), Ok(start)) = (u32::try_from(count), u32::try_from(first)) else {
            return;
        };
        if let Some(row) = self.rows.get_mut(usize::from(layer)).filter(|_| count > 0) {
            let way = if width.is_some() { REPEAT } else { RANDOM };
            row[1] = start;
            row[2] = count | way;
            row[3] = width.map_or(1, |width| u32::from(width.max(1)));
        }
    }

    /// The holes of what layer number `layer` shows may be drawn closed. Said last: what the number
    /// shows would write over it.
    pub fn close_holes(&mut self, layer: u16) {
        if let Some(row) = self.rows.get_mut(usize::from(layer)) {
            row[2] |= HOLES;
        }
    }

    /// Moves every player of `rows` (this table's, on the way to the GPU) to `ms`.
    fn seek(&self, rows: &mut [[u32; 4]], ms: f64) {
        for player in &self.players {
            if let Some(row) = rows.get_mut(player.row) {
                row[3] = player.position(ms).to_bits();
            }
        }
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[[u32; 4]] {
        &self.rows
    }
}

/// The table on its way to the GPU, and how long the animations have played.
#[derive(Resource)]
pub struct TextureFrames {
    pub buffer: Handle<ShaderBuffer>,
    table: FrameTable,
    played_ms: f64,
}

impl TextureFrames {
    pub fn new(table: FrameTable, buffers: &mut Assets<ShaderBuffer>) -> Self {
        let mut buffer = ShaderBuffer::from(table.rows.clone());
        buffer.label = "block texture frames".into();
        Self {
            buffer: buffers.add(buffer),
            table,
            played_ms: 0.0,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<VideoSettings>().add_systems(
        PostUpdate,
        // Uploaded this frame.
        play.before(AssetEventSystems)
            .run_if(resource_exists::<TextureFrames>),
    );
}

/// Writes where every playing layer is, in place. Off in the options, each stays on the image it
/// shows and nothing is written.
fn play(
    time: Res<'_, Time>,
    settings: Res<'_, VideoSettings>,
    frames: ResMut<'_, TextureFrames>,
    mut buffers: ResMut<'_, Assets<ShaderBuffer>>,
) {
    if !settings.animated_textures || frames.table.players.is_empty() {
        return;
    }
    let frames = frames.into_inner();
    frames.played_ms += time.delta_secs_f64() * 1000.0;
    if let Some(mut buffer) = buffers.get_mut(&frames.buffer)
        && let Some(rows) = buffer.cast_slice_mut::<[u32; 4]>()
    {
        frames.table.seek(rows, frames.played_ms);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use game_content::texture_meta::TimelineSlot;

    use super::*;

    fn timeline(slots: u16) -> Timeline {
        Timeline {
            slot_ms: 50,
            slots: (0..slots)
                .map(|frame| TimelineSlot {
                    frame,
                    next: (frame + 1) % slots,
                    fade: (0, u16::MAX),
                })
                .collect(),
            scattered: true,
        }
    }

    fn table() -> FrameTable {
        let timeline = timeline(4);
        let mut table = FrameTable::still();
        let first = table.add(&PlacedAnimation {
            timeline: &timeline,
            images: vec![1, 7, 8, 9],
        });
        table.play(1, &timeline, first, 1000);
        table.show(2, 1);
        table.play(2, &timeline, first, -500);
        table.show(3, 1);
        table.play(3, &timeline, first, 0);
        table
    }

    #[test]
    fn a_layer_row_points_at_its_slots() {
        let table = table();
        let first = u32::try_from(MAX_LAYER_NUMBERS).unwrap();
        assert_eq!(table.rows()[0], [0, 0, 0, 0]);
        assert_eq!(table.rows()[1], [1, first, 4 | SCATTERED, 0]);
        assert_eq!(table.rows()[2], [1, first, 4 | SCATTERED, 0]);
        assert_eq!(table.rows()[3], [1, 0, 0, 0], "speed 0 stays still");
        assert_eq!(table.rows()[255], [255, 0, 0, 0]);
        assert_eq!(
            table.rows()[MAX_LAYER_NUMBERS + 1],
            [7, 8, 0, 1.0_f32.to_bits()]
        );
        assert_eq!(table.rows()[MAX_LAYER_NUMBERS + 3][..2], [9, 1]);
    }

    #[test]
    fn a_layer_row_points_at_its_tiles() {
        let mut table = FrameTable::still();
        let first = u32::try_from(MAX_LAYER_NUMBERS).unwrap();
        table.tile(4, [4, 90, 90], None);
        table.tile(5, [5, 91, 92, 93], Some(2));
        table.tile(6, [], None);
        assert_eq!(table.rows()[4], [4, first, 3 | RANDOM, 1]);
        assert_eq!(table.rows()[5], [5, first + 3, 4 | REPEAT, 2]);
        assert_eq!(table.rows()[6], [6, 0, 0, 0], "no tile: its own image");
        assert_eq!(table.rows()[MAX_LAYER_NUMBERS + 4][0], 91);
        assert!(table.players.is_empty(), "nothing moves");
    }

    /// Forwards, backwards, and after weeks: always inside the loop.
    #[test]
    fn a_player_stays_in_its_loop() {
        let player = |speed| Player {
            row: 0,
            slots: 4,
            slot_ms: 50,
            speed,
        };
        assert_eq!(player(1000).position(0.0), 0.0);
        assert_eq!(player(1000).position(75.0), 1.5);
        assert_eq!(player(1000).position(200.0), 0.0);
        assert_eq!(player(-1000).position(50.0), 3.0);
        assert_eq!(player(500).position(100.0), 1.0);
        let month = 30.0 * 86_400_000.0;
        assert_eq!(player(1000).position(month + 75.0), 1.5);
        // Just before the start, backwards: `f32` rounds to the end, which is the start.
        assert_eq!(player(-1000).position(1e-9), 0.0);
    }

    /// The clock writes the buffer in place, and the option stops it where it is.
    #[test]
    fn the_option_stops_the_clock() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(AssetPlugin::default())
            .init_asset::<ShaderBuffer>()
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                Duration::from_millis(25),
            ))
            .add_plugins(plugin);
        let frames = {
            let mut buffers = app.world_mut().resource_mut::<Assets<ShaderBuffer>>();
            TextureFrames::new(table(), &mut buffers)
        };
        let handle = frames.buffer.clone();
        app.insert_resource(frames);
        let position = |app: &App| {
            let buffers = app.world().resource::<Assets<ShaderBuffer>>();
            let rows = buffers.get(&handle).unwrap().cast_slice::<[u32; 4]>();
            f32::from_bits(rows.unwrap()[1][3])
        };
        app.update();
        let start = position(&app);
        app.update();
        assert_eq!(position(&app), start + 0.5);
        app.world_mut()
            .resource_mut::<VideoSettings>()
            .animated_textures = false;
        app.update();
        app.update();
        assert_eq!(position(&app), start + 0.5);
        app.world_mut()
            .resource_mut::<VideoSettings>()
            .animated_textures = true;
        app.update();
        assert_eq!(position(&app), start + 1.0, "it goes on from where it was");
    }

    /// The shader reads the table at its binding, in this layout.
    #[test]
    fn the_shader_reads_the_table() {
        let source = include_str!("../terrain/terrain.wesl").replace("\r\n", "\n");
        for part in [
            format!(
                "@binding({FRAMES_BINDING})\nvar<storage, read> texture_frames: array<vec4<u32>>;"
            ),
            "const FRAMES_SCATTERED: u32 = 0x80000000u;".to_owned(),
            format!("const FRAMES_RANDOM: u32 = {RANDOM:#x}u;"),
            format!("const FRAMES_REPEAT: u32 = {REPEAT:#x}u;"),
            format!("const FRAMES_HOLES: u32 = {HOLES:#x}u;"),
            format!("const FRAMES_SLOTS: u32 = {:#x}u;", HOLES - 1),
            format!("const TINTED_GLOW: u32 = {TINTED_GLOW:#x}u;"),
            "let look = texture_frames[layer];".to_owned(),
        ] {
            assert!(source.contains(&part), "terrain.wesl lost `{part}`");
        }
        assert_eq!(SCATTERED, 0x8000_0000);
    }
}
