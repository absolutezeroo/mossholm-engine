//! The drawn mask (ADR 0046): which chunk columns around the camera hold full chunk
//! meshes, one bit per column, so the far material discards its fragments there and a far
//! tile never shows over (or through) the full chunks drawn in its place.
//!
//! [`DrawnMask`] is a square of `2 r + 1` columns centred on the active 3D camera's chunk
//! column (`r` = `FarViewSettings::drawn_mask_radius`), a bit set where `ChunkEntities` has
//! any chunk mesh entity in that column. It is rebuilt only when a column gains its first
//! entity or loses its last one (`ChunkEntities::columns_revision`) or the camera changes
//! column, from the columns held (never a walk of the chunk entities). The windowed app copies
//! it into one storage buffer ([`DrawnMaskBuffer`]) every terrain material binds at 113
//! (`DRAWN_MASK_BINDING`): **in place**, never through a material (a write through the
//! material re-specializes every chunk entity) and never resized (a new size makes Bevy build a
//! new GPU buffer and the bind groups again), as the tint table and the frame light are.
//!
//! The buffer, `DrawnMask` in `terrain.wesl`: the first column's x and z (`i32`), the side
//! (0: no mask, nothing discarded), an unused word, then the bits, column `(dx, dz)` from the
//! first one at bit `dx + side × dz`.
//!
//! A column with any full chunk mesh hides the whole tile column there, at every height: a
//! summit above the chunks the server streams in such a column shows no tile (the research's
//! per-chunk mask, `reports/Far field terrain LOD.md`, would keep it).

use bevy::asset::AssetEventSystems;
use bevy::camera::CameraUpdateSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::FarViewSettings;
use crate::coords::chunk_column_at;
use crate::terrain::chunks::ChunkEntities;

/// Words before the bits in the mask's buffer (`DrawnMask` in `terrain.wesl`).
pub const HEADER_WORDS: usize = 4;

/// The binding of the drawn mask's buffer in the terrain materials (after the tints' 112). The
/// `#[storage(113)]` attribute cannot name it: tests check the shader against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const DRAWN_MASK_BINDING: u32 = 113;

/// The chunk columns around the camera that hold full chunk meshes.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct DrawnMask {
    radius: u32,
    /// The first column (x, z) of the square; `None` while there is no camera (no mask).
    first: Option<(i32, i32)>,
    /// `side × side` bits, row by row along z.
    bits: Vec<u32>,
    /// The camera column and columns revision the bits were built from.
    built_from: Option<((i32, i32), u64)>,
    /// Changes whenever what [`Self::write_words`] writes does.
    revision: u64,
}

impl DrawnMask {
    /// An empty mask of `radius` columns on each side of the centre.
    pub fn new(radius: u32) -> Self {
        Self {
            radius,
            first: None,
            bits: vec![0; Self::bit_words(radius)],
            built_from: None,
            revision: 0,
        }
    }

    /// Columns along a side.
    pub fn side(&self) -> u32 {
        Self::side_of(self.radius)
    }

    fn side_of(radius: u32) -> u32 {
        2 * radius + 1
    }

    fn bit_words(radius: u32) -> usize {
        let side = Self::side_of(radius) as usize;
        (side * side).div_ceil(32)
    }

    /// Words of the buffer of a mask of `radius`: the header and the bits.
    pub fn buffer_len(radius: u32) -> usize {
        HEADER_WORDS + Self::bit_words(radius)
    }

    /// A number that changes whenever the buffer's contents do.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Forgets everything (a session's end): no mask until the next rebuild.
    pub fn clear(&mut self) {
        let radius = self.radius;
        let revision = self.revision + 1;
        *self = Self::new(radius);
        self.revision = revision;
    }

    /// Rebuilds the bits around the camera's column `center` (`None`: no camera, no mask) from
    /// `entities`' columns, when either changed since the last build. Returns whether the
    /// contents changed.
    pub fn follow(&mut self, center: Option<(i32, i32)>, entities: &ChunkEntities) -> bool {
        let from = center.map(|center| (center, entities.columns_revision()));
        if from == self.built_from {
            return false;
        }
        self.built_from = from;
        let Some((cx, cz)) = center else {
            if self.first.take().is_none() {
                return false;
            }
            self.bits.fill(0);
            self.revision += 1;
            return true;
        };
        // At most 64: the casts are exact.
        let r = self.radius as i32;
        let side = self.side() as i32;
        let first = (cx - r, cz - r);
        let mut bits = vec![0_u32; self.bits.len()];
        for (x, z) in entities.columns() {
            let (dx, dz) = (x - first.0, z - first.1);
            if (0..side).contains(&dx) && (0..side).contains(&dz) {
                // Inside the square: non-negative, below side².
                let index = (dx + side * dz) as usize;
                if let Some(word) = bits.get_mut(index / 32) {
                    *word |= 1 << (index % 32);
                }
            }
        }
        if self.first == Some(first) && self.bits == bits {
            return false;
        }
        self.first = Some(first);
        self.bits = bits;
        self.revision += 1;
        true
    }

    #[cfg(test)]
    /// Whether chunk column `(x, z)` is masked: inside the square and holding full chunk meshes.
    /// The shader's `drawn_by_chunks` reads the buffer the same way.
    pub fn is_drawn(&self, x: i32, z: i32) -> bool {
        let Some(first) = self.first else {
            return false;
        };
        let side = self.side() as i32;
        let (dx, dz) = (x - first.0, z - first.1);
        if !(0..side).contains(&dx) || !(0..side).contains(&dz) {
            return false;
        }
        let index = (dx + side * dz) as usize;
        self.bits
            .get(index / 32)
            .is_some_and(|word| word & (1 << (index % 32)) != 0)
    }

    /// Writes the buffer's contents into `out`, which must be [`Self::buffer_len`] words long
    /// (else nothing is written and `false` returned).
    pub fn write_words(&self, out: &mut [u32]) -> bool {
        if out.len() != HEADER_WORDS + self.bits.len() {
            return false;
        }
        let (x, z, side) = match self.first {
            Some((x, z)) => (x, z, self.side()),
            None => (0, 0, 0),
        };
        out[0] = x.cast_unsigned();
        out[1] = z.cast_unsigned();
        out[2] = side;
        out[3] = 0;
        out[HEADER_WORDS..].copy_from_slice(&self.bits);
        true
    }
}

#[cfg(test)]
/// The chunk column a far fragment at `world` on a face of outward normal `normal` belongs to:
/// a quarter block inside its face, so a side face on a column's border counts in the column
/// its sample stands in (`drawn_by_chunks` in `terrain.wesl`).
pub fn fragment_column(world: Vec3, normal: Vec3) -> (i32, i32) {
    chunk_column_at(world - normal * FRAGMENT_INSET)
}

#[cfg(test)]
/// How far inside its face a far fragment's column is read, in blocks (`terrain.wesl`'s
/// `FAR_FRAGMENT_INSET`): less than the smallest sample (2 blocks), more than the rounding of
/// a world position at the world's edge (1/256 block).
pub const FRAGMENT_INSET: f32 = 0.25;

pub fn plugin(app: &mut App) {
    let radius = app
        .world()
        .get_resource::<FarViewSettings>()
        .cloned()
        .unwrap_or_default()
        .mask_radius();
    app.insert_resource(DrawnMask::new(radius))
        // After this frame's mesh uploads and unloads (`Update`).
        .add_systems(
            PostUpdate,
            // That writes the cameras' sizes and matrices; this reads which one is active.
            follow_drawn_columns
                .ambiguous_with(CameraUpdateSystems)
                // What it moves is no camera.
                .ambiguous_with(crate::shading::particles::ShowsParticles),
        )
        .add_systems(crate::session::land::LeaveLand, clear_drawn_mask)
        .add_systems(
            OnExit(crate::app_state::AppState::Session),
            clear_drawn_mask.in_set(crate::session::SessionReset),
        );
}

/// The handle of the drawn mask's buffer, made by [`view_plugin`] when the app renders.
#[derive(Resource, Clone, Debug)]
pub struct DrawnMaskBuffer(pub Handle<ShaderBuffer>);

/// The windowed app: the buffer the terrain materials bind, created here before they are
/// (`terrain::material::create_material`, `Startup`), and its copy of the mask.
pub fn view_plugin(app: &mut App) {
    let radius = app.world().get_resource::<DrawnMask>().map_or_else(
        || FarViewSettings::default().mask_radius(),
        |mask| mask.radius,
    );
    let handle = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| {
            buffers.add(ShaderBuffer::from(vec![
                0_u32;
                DrawnMask::buffer_len(radius)
            ]))
        });
    if let Some(handle) = handle {
        app.insert_resource(DrawnMaskBuffer(handle));
    }
    app.add_systems(
        PostUpdate,
        write_drawn_mask
            .after(follow_drawn_columns)
            // Uploaded this frame.
            .before(AssetEventSystems),
    );
}

/// The drawn mask's buffer for a new material. Without it (an app that renders always has it),
/// a default handle: the material then waits for an asset that never comes, logged.
#[must_use]
pub fn drawn_mask_buffer(buffer: Option<&DrawnMaskBuffer>) -> Handle<ShaderBuffer> {
    buffer.map_or_else(
        || {
            error!("no drawn mask buffer: the terrain cannot be drawn");
            Handle::default()
        },
        |buffer| buffer.0.clone(),
    )
}

/// Follows the active 3D camera's chunk column and the chunk columns drawn.
pub fn follow_drawn_columns(
    mut mask: ResMut<'_, DrawnMask>,
    entities: Res<'_, ChunkEntities>,
    cameras: Query<'_, '_, (&Camera, &Transform), With<Camera3d>>,
) {
    let center = cameras
        .iter()
        .find(|(camera, _)| camera.is_active)
        .map(|(_, transform)| chunk_column_at(transform.translation));
    // Through `bypass_change_detection`: the copy follows `revision`, never `Changed`.
    mask.bypass_change_detection().follow(center, &entities);
}

fn clear_drawn_mask(mut mask: ResMut<'_, DrawnMask>) {
    mask.bypass_change_detection().clear();
}

/// Copies the mask into its buffer when it changed: in place, the buffer's size never
/// changing (so Bevy only writes the GPU buffer it has).
pub(crate) fn write_drawn_mask(
    mask: Res<'_, DrawnMask>,
    buffer: Option<Res<'_, DrawnMaskBuffer>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    mut written: Local<'_, Option<u64>>,
) {
    let (Some(buffer), Some(mut buffers)) = (buffer, buffers) else {
        return;
    };
    if *written == Some(mask.revision()) {
        return;
    }
    if let Some(mut words) = buffers.get_mut(&buffer.0)
        && let Some(slots) = words.cast_slice_mut::<u32>()
        && mask.write_words(slots)
    {
        *written = Some(mask.revision());
    }
}
