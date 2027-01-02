//! The parts of blocks that move (ADR 0059, `moving` in an appearance file): blades that turn, a
//! panel that swings open, what hovers inside a block. A chunk's mesh only says which box
//! of which part is where ([`quads`]); the terrain's vertex shader puts it in place from two
//! tables ([`table`]): the boxes, and how each pose is held now, written once a frame for all the
//! blocks that share it. So a moving block costs what a still one does, and a frame costs what
//! the different motions do, however many blocks show them.
//!
//! - [`pose`]: how a part is held at one moment, and the matrix it makes;
//! - [`passages`]: the parts on their way from one state of their block to another, each held by
//!   a row of its own until it is there.
//!
//! A look alone: the block is in its new state at once, for collision, aim and edits alike. The
//! far view draws none. Off in the options, each part stays as it is held then, and gets where
//! its state holds it at once.

pub mod passages;
pub mod pose;
pub mod quads;
pub mod table;

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_voxel::{BlockRegistry, ChunkPos};

use self::passages::{CellWritten, LiveParts, Passages};
use self::table::{BOX_ENTRIES, Entry, POSE_ENTRIES, PoseRows, box_table, write_live};
use super::chunks::Appearances;
use crate::video_options::VideoSettings;

/// What moves in the session's blocks: how long it has, and the parts on their way.
#[derive(Resource, Default, Debug)]
pub struct MovingParts {
    /// How long the motions have played. `f64`: it neither wraps nor loses precision.
    ms: f64,
    /// Nothing moves (the options).
    still: bool,
    /// Which rows of the table hold the poses of the looks.
    rows: PoseRows,
    passages: Passages,
}

impl MovingParts {
    /// The blocks of `written` changed: the parts of those only in another state set off.
    pub fn follow(
        &mut self,
        written: &[CellWritten],
        looks: &Appearances,
        registry: &BlockRegistry,
    ) {
        let looks = &looks.0;
        if self.still || looks.moving().is_empty() {
            return;
        }
        for cell in written {
            self.passages
                .follow(cell, looks, &self.rows, registry, self.ms);
        }
    }

    /// The chunks to mesh again: some of their parts got where they went.
    pub fn settle(&mut self) -> impl Iterator<Item = ChunkPos> + use<> {
        self.passages.settle(self.ms, self.still).into_iter()
    }

    /// What a mesh of `chunk` made now names.
    pub fn live_in(&self, chunk: ChunkPos) -> LiveParts {
        self.passages.live_in(chunk)
    }

    /// `chunk` now shows a mesh made at `turn` ([`LiveParts::turn`]).
    pub fn shown(&mut self, chunk: ChunkPos, turn: u64) {
        self.passages.shown(chunk, turn, self.ms);
    }

    pub fn unload(&mut self, chunk: ChunkPos) {
        self.passages.unload(chunk);
    }
}

/// The two tables on their way to the GPU: the windowed client only.
#[derive(Resource, Debug)]
pub struct MovingTables {
    pub boxes: Handle<ShaderBuffer>,
    pub poses: Handle<ShaderBuffer>,
}

impl MovingTables {
    pub fn new(buffers: &mut Assets<ShaderBuffer>) -> Self {
        let mut empty = |entries: usize, label: &'static str| {
            let mut buffer = ShaderBuffer::from(vec![[0.0_f32; 4]; 3 * entries]);
            buffer.label = label.into();
            buffers.add(buffer)
        };
        Self {
            boxes: empty(BOX_ENTRIES, "moving boxes"),
            poses: empty(POSE_ENTRIES, "moving poses"),
        }
    }
}

/// The parts themselves, in every client (a headless one has none on their way).
pub fn plugin(app: &mut App) {
    app.init_resource::<MovingParts>();
    crate::session::land::reset_with_land::<MovingParts>(app);
}

/// Drawing them: the windowed client only.
pub fn view_plugin(app: &mut App) {
    let tables = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| MovingTables::new(&mut buffers));
    if let Some(tables) = tables {
        app.insert_resource(tables);
    }
    app.init_resource::<VideoSettings>()
        .init_resource::<MovingParts>()
        .add_systems(
            PostUpdate,
            // Uploaded this frame.
            play.before(AssetEventSystems)
                .run_if(resource_exists::<MovingTables>)
                .run_if(resource_exists::<Appearances>),
        );
}

/// Writes the tables, in place: whole when the looks change (a new server's registry), then only
/// how what moves is held.
pub(crate) fn play(
    time: Res<'_, Time>,
    settings: Res<'_, VideoSettings>,
    appearances: Res<'_, Appearances>,
    mut parts: ResMut<'_, MovingParts>,
    tables: Res<'_, MovingTables>,
    mut buffers: ResMut<'_, Assets<ShaderBuffer>>,
) {
    let looks = appearances.0.moving();
    parts.still = !settings.animated_blocks;
    if !parts.still {
        parts.ms += time.delta_secs_f64() * 1000.0;
    }
    let new_looks = appearances.is_changed();
    if new_looks {
        parts.passages = Passages::default();
        parts.rows = PoseRows::new(looks.poses());
        let boxes = box_table(looks, &parts.rows);
        if let Some(mut buffer) = buffers.get_mut(&tables.boxes)
            && let Some(entries) = buffer.cast_slice_mut::<Entry>()
            && entries.len() == boxes.len()
        {
            entries.copy_from_slice(&boxes);
        }
    }
    let plays = !parts.still && parts.rows.plays();
    if !new_looks && !plays && parts.passages.is_empty() {
        return;
    }
    if let Some(mut buffer) = buffers.get_mut(&tables.poses)
        && let Some(entries) = buffer.cast_slice_mut::<Entry>()
    {
        let (poses, rows) = (looks.poses(), &parts.rows);
        if new_looks {
            rows.write_all(poses, parts.ms, entries);
        } else if plays {
            rows.write_playing(poses, parts.ms, entries);
        }
        for (slot, matrix) in parts.passages.placed(poses, rows, parts.ms) {
            write_live(slot, matrix, entries);
        }
    }
}

#[cfg(test)]
mod tests;
