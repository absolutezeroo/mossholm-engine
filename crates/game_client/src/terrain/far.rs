//! The far view (ADR 0046): the surface tiles the server pushes beyond the
//! full chunks, drawn as scaled chunk meshes. Tiles never enter `VoxelWorld`: nothing collides
//! with them, aims at them or lights them.
//!
//! - `inbox`: every `FarToClient` received, applied in order under a time budget
//!   ([`FarViewSettings::inbox_budget_ms`]): a tile is decoded and checked against the server's
//!   registry, replaces the held one, and is queued for meshing; an unload despawns it; each
//!   applied tile is acknowledged once (`ClientIntent::TileAck`);
//! - `tiles`: [`FarTiles`], the store: each tile's revision and samples, its mesh task and its
//!   slice entities, with the counters the debug tools read;
//! - `meshing`: the mesh tasks (`game_voxel::mesher::mesh_surface_tile` then the terrain's packed vertex,
//!   `chunks::to_bevy_mesh`) on the `AsyncComputeTaskPool`, bounded in flight, and their
//!   uploads, bounded per frame: one entity per vertical slice, scaled by the tile's cell;
//! - `mask`: the drawn mask, the chunk columns around the camera that hold full chunk meshes,
//!   where the far material discards its fragments (`terrain.wesl`, `FAR_VIEW`);
//! - `camera`: the camera's far plane follows the far view the server granted.
//!
//! The request (`ClientIntent::SetFarView`) and the server's answer are `net::far_view`'s.

pub mod camera;
pub mod inbox;
pub mod mask;
pub mod meshing;
#[cfg(test)]
mod tests;
pub mod tiles;

use bevy::prelude::*;
use game_protocol::FAR_VIEW_MAX;

use super::material::TerrainMaterial;

pub use tiles::{FarTileSlice, FarTiles};

/// The far view the server last granted this client, in chunks (0: none); `None` until it
/// answers. The fog and the camera's far plane follow it.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GrantedFarView(pub Option<u8>);

/// The far messages of a frame, received then applied. Whoever answers the server through the same
/// message sender orders itself against it (`net::world_sync`).
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FarMessages;

/// The far view's tunables (INV-22): `Default` is the code default, the `far_view` section of
/// `client.ron` (`crate::settings`) overrides it. Values are clamped where used.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct FarViewSettings {
    /// The far view asked for, in chunks around the player's chunk (0: none): a wish the
    /// server caps (`ClientIntent::SetFarView`).
    pub chunks: u8,
    /// Main-thread milliseconds a frame may spend applying far messages (decoding and checking
    /// tiles); at least one message is applied each frame.
    pub inbox_budget_ms: f32,
    /// Tile mesh tasks running at once on the `AsyncComputeTaskPool`; one while chunks near the
    /// player wait for their mesh.
    pub max_tile_meshes_in_flight: usize,
    /// Finished tile meshes put in the scene per frame at most.
    pub max_tile_uploads_per_frame: usize,
    /// Chunks around the camera's chunk column the drawn mask covers, on each side (read at
    /// start-up: the mask's buffer never changes size). Must reach the farthest full chunk
    /// drawn, or far tiles show through full chunks beyond it.
    pub drawn_mask_radius: u32,
    /// Far messages waiting to be applied at most; past it a received one is dropped (a tile
    /// still acknowledged).
    pub max_inbox: usize,
    /// Tiles held at most; past it a tile of a new key is dropped. Above what the server
    /// sends at the largest far view (at most 4,096 tiles).
    pub max_tiles_held: usize,
}

impl FarViewSettings {
    /// The largest [`Self::drawn_mask_radius`] used: a mask of 129 × 129 columns.
    pub const MAX_DRAWN_MASK_RADIUS: u32 = 64;

    /// The far view sent to the server, within the protocol's range.
    pub fn requested(&self) -> u8 {
        self.chunks.min(FAR_VIEW_MAX)
    }

    /// [`Self::drawn_mask_radius`] within `1..=`[`Self::MAX_DRAWN_MASK_RADIUS`].
    pub fn mask_radius(&self) -> u32 {
        self.drawn_mask_radius.clamp(1, Self::MAX_DRAWN_MASK_RADIUS)
    }
}

impl Default for FarViewSettings {
    /// The owner's goal, 128 chunks (4 km; the server caps it: 64 on a dedicated server, 128
    /// for the integrated one, ADR 0046). 1 ms of tile messages a frame (a tile decodes in
    /// tens of microseconds in release), 4 mesh tasks and 8 uploads a frame: a ring of
    /// tiles meshes over a few seconds without taking the chunks' cores or frame. A mask of 36
    /// chunks: the largest view distance (32) and the two chunks the server keeps beyond it.
    fn default() -> Self {
        Self {
            chunks: FAR_VIEW_MAX,
            inbox_budget_ms: 1.0,
            max_tile_meshes_in_flight: 4,
            max_tile_uploads_per_frame: 8,
            drawn_mask_radius: 36,
            max_inbox: 2_048,
            max_tiles_held: 4_096,
        }
    }
}

/// The material shared by every far tile slice: the terrain's with the far variant on
/// (`TerrainExtension::far`, the `FAR_VIEW` shader def), one batch for all of them. Created
/// with the chunks' materials (`terrain::material`); absent headless.
#[derive(Resource)]
pub struct FarMaterial(pub Handle<TerrainMaterial>);

/// What runs headless: the store, the inbox, the mesh tasks and the drawn mask.
pub fn plugin(app: &mut App) {
    app.init_resource::<FarViewSettings>();
    app.add_plugins((tiles::plugin, inbox::plugin, meshing::plugin, mask::plugin));
}

/// The windowed app's share: the drawn mask's GPU buffer and the camera's far plane.
pub fn view_plugin(app: &mut App) {
    app.add_plugins((mask::view_plugin, camera::plugin));
}
