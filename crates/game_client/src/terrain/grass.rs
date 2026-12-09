//! Stylized grass: sprite cards standing on grass blocks, client-side only (look-dev spike G0
//! of `reports/Stylized grass.md`, design in `research_notes/Grass/stylized_grass.md`).
//!
//! - [`cards`]: which block tops grow grass and the card geometry, a pure function of the
//!   chunk and the chunk above it (a position hash, no RNG, no world seed);
//! - [`material`]: one shared `GrassMaterial` (alpha cutout, both faces, casts no shadow,
//!   receives them), its shader `grass.wesl` with matching prepass entry points;
//! - [`field`]: one grass mesh entity per chunk within [`GrassSettings::radius`] of the
//!   camera, built on the `AsyncComputeTaskPool`, rebuilt when the chunk or the one above it
//!   changes, dropped when it leaves the radius.
//!
//! The terrain keeps its own single material and batch: grass adds one batch of its own.
//! Windowed app only ([`build_app`](crate::build_app)): headless apps have no grass.

pub mod cards;
pub mod field;
pub mod material;

use bevy::prelude::*;

/// Which blocks grow grass cards, and with which sprite: a **placeholder content rule** of the
/// look-dev spike, until step G4 moves it into the packs as a `cover` field of block
/// appearance files (ADR 0022 amendment), resolved by `game_content` like face textures. It is
/// keyed on appearance data, not on a block id or name: every block whose top face shows
/// `top_texture` grows cards of `sprite` (a texture of the core pack's `textures/blocks/`).
/// Content, not a tunable: it goes to pack data, never to [`GrassSettings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverRule {
    pub top_texture: &'static str,
    pub sprite: &'static str,
}

/// The grass block's top grows the `short_grass` sprite (see [`CoverRule`]).
pub const TEMPORARY_COVER: CoverRule = CoverRule {
    top_texture: "grass_top",
    sprite: "short_grass",
};

/// Grass tunables (INV-22). The client settings layer (`settings.ron`, step C5 of
/// `docs/specs/0020-configuration.md`) does not exist yet: until it does, [`Default`] is the
/// documented value set; C5 will load this resource from the file. Out-of-range values are
/// clamped where they are used. The colour values are art direction of the spike: step G4
/// moves them into the pack's `cover` data.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct GrassSettings {
    /// Whether grass is drawn (F3+V toggles it).
    pub enabled: bool,
    /// Grass is built for every loaded chunk whose box comes within this many blocks of the
    /// camera (at most `field::MAX_RADIUS`).
    pub radius: f32,
    /// Blocks past `radius` before a chunk's grass is dropped, so a chunk at the edge is not
    /// rebuilt each time the camera wobbles across it.
    pub hysteresis: f32,
    /// Grass meshes built at once on the `AsyncComputeTaskPool` (shared with chunk meshing).
    pub max_builds_in_flight: usize,
    /// Cards per grass block, 1 to `cards::MAX_CARDS_PER_BLOCK`.
    pub cards_per_block: u8,
    /// Width of a card, in blocks.
    pub card_width: f32,
    /// Height range of a card, in blocks: each card picks one from its position hash.
    pub min_height: f32,
    pub max_height: f32,
    /// Largest horizontal offset of a card's root from its block's centre, in blocks.
    pub jitter: f32,
    /// Brightness factor of the sprite at the root. The `short_grass` sprite is about twice
    /// as bright as `grass_top` (mean linear value 0.815 against 0.411), so about 0.5 makes
    /// the root the colour of the ground it grows from.
    pub root_value: f32,
    /// Brightness factor at the tip.
    pub tip_value: f32,
    /// Warm shift of the tip (more red, less blue), 0 for none.
    pub tip_warmth: f32,
    /// Relative strength of the colour noise (clumps of lighter and darker grass).
    pub noise_strength: f32,
    /// Size of a colour noise cell, in blocks.
    pub noise_scale: f32,
}

impl Default for GrassSettings {
    /// A 48-block radius (the research note's default, about 116k vertices on a flat meadow
    /// with 4 cards per block, here 3), three crossed cards per block, 0.3 to 0.55 block
    /// tall (low cover: never hides a player or an item).
    fn default() -> Self {
        Self {
            enabled: true,
            radius: 48.0,
            hysteresis: 8.0,
            max_builds_in_flight: 2,
            cards_per_block: 3,
            card_width: 0.9,
            min_height: 0.3,
            max_height: 0.55,
            jitter: 0.25,
            root_value: 0.5,
            tip_value: 0.95,
            tip_warmth: 0.08,
            noise_strength: 0.15,
            noise_scale: 5.0,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<GrassSettings>()
        .add_plugins((material::plugin, field::plugin));
}
