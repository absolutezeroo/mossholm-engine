//! Stylized grass: sprite cards standing on grass blocks, client-side only (steps G0 to G3
//! of `reports/Stylized grass.md`, design in `research_notes/Grass/stylized_grass.md`).
//!
//! - [`cards`]: which block tops grow grass and the card geometry, a pure function of the
//!   chunk and the chunk above it (a position hash, no RNG, no world seed);
//! - [`material`]: one shared `GrassMaterial` (alpha cutout, both faces, casts no shadow,
//!   receives them), its shader `grass.wesl` with matching prepass entry points, which also
//!   moves the cards: distance fade, view lean, wind and characters pushing them aside;
//! - [`wind`]: the wind's noise phases, our own wrapped clock (never Bevy's `globals.time`);
//! - [`interaction`]: the characters the cards bend away from this frame (the local player,
//!   then those nearest the camera), a bounded list for the material's uniform;
//! - [`field`]: one grass mesh entity per chunk within [`GrassSettings::radius`] of the
//!   camera, built on the `AsyncComputeTaskPool`, rebuilt in the frame of an edit, dropped
//!   when it leaves the radius.
//!
//! The terrain keeps its own single material and batch: grass adds one batch of its own.
//! Windowed app only ([`build_app`](crate::build_app)): headless apps have no grass.

pub mod cards;
pub mod field;
pub mod interaction;
pub mod material;
pub mod wind;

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

/// Largest horizontal displacement of a card point per block of height above its root (wind,
/// view lean and characters together, about 39 degrees). A hard bound, not a tunable: the
/// shader clamps the bend to it, and the grass meshes' bounding boxes are widened by it
/// (`cards::CardParams`).
pub const MAX_BEND: f32 = 0.8;

/// The grass block's top grows the `short_grass` sprite (see [`CoverRule`]).
pub const TEMPORARY_COVER: CoverRule = CoverRule {
    top_texture: "grass_top",
    sprite: "short_grass",
};

/// Grass tunables (INV-22). The client settings layer (`settings.ron`, step C5 of
/// `docs/specs/0020-configuration.md`) does not exist yet: until it does, [`Default`] is the
/// documented value set; C5 will load this resource from the file. Out-of-range values are
/// clamped where they are used. The colour values are art direction of the spike: step G4
/// moves them into the pack's `cover` data. Only the card shape (`cards::CardParams`)
/// rebuilds the meshes; colours, fade, lean, wind and interaction are material uniforms.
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
    /// Distance from the camera, in blocks, where cards start to shrink toward their root;
    /// they are gone at `radius`, so a chunk's grass never pops in or out (clamped to
    /// `0..=radius`).
    pub fade_start: f32,
    /// Grass meshes built at once on the `AsyncComputeTaskPool` (shared with chunk meshing).
    pub max_builds_in_flight: usize,
    /// Grass meshes rebuilt within the frame of an edit, like the terrain's
    /// (`ChunkMeshes::remesh_now`): more changed chunks in one frame (a mass edit from the
    /// server) go through the async builds.
    pub max_sync_builds: usize,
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
    /// How far card tips lean away from the camera seen from straight above, per block of
    /// height (0 for none): vertical cards would show only their edges from above. Grows
    /// with the view's downward angle; at most [`MAX_BEND`] with the wind.
    pub view_lean: f32,
    /// Direction the wind blows toward, in the world's horizontal plane (x, z); normalized
    /// where it is used, zero for no wind.
    pub wind_direction: Vec2,
    /// Tip displacement per block of height in the strongest gust (a slow, large noise
    /// travelling with the wind), 0 for none.
    pub gust_strength: f32,
    /// Size of a gust noise cell, in blocks.
    pub gust_scale: f32,
    /// Speed of the gusts along the wind, in blocks per second.
    pub gust_speed: f32,
    /// Tip displacement per block of height of the flutter (a fast, small noise, signed:
    /// tips swing both ways), 0 for none. Stronger in gusts.
    pub flutter_strength: f32,
    /// Size of a flutter noise cell, in blocks.
    pub flutter_scale: f32,
    /// Speed of the flutter along the wind, in blocks per second (with `flutter_scale`,
    /// about `speed / scale` swings per second).
    pub flutter_speed: f32,
    /// Characters the cards bend away from at once: the local player, then those nearest
    /// the camera (at most `interaction::INTERACTOR_CAPACITY`; 0 for none). Each card loops
    /// over them in the vertex shader.
    pub max_interactors: usize,
    /// How far from a character's feet cards bend away from it, in blocks: full bend at the
    /// feet, none at this distance (a smooth falloff), 0 for none. Counted across from the
    /// feet, and up from the feet only past this radius (grass at the shins bends, grass
    /// under a character flying over it bends less with height).
    pub interact_radius: f32,
    /// Tip displacement per block of height of a card at a character's feet, away from it
    /// (0 for none; at most [`MAX_BEND`] with the wind and the lean). The tip sinks as it
    /// moves (the card keeps its length), and the wind fades out where characters press.
    pub interact_strength: f32,
}

impl Default for GrassSettings {
    /// A 48-block radius (the research note's default, about 116k vertices on a flat meadow
    /// with 4 cards per block, here 3) with a 12-block fade (Veloren's), three crossed cards
    /// per block, 0.3 to 0.55 block tall (low cover: never hides a player or an item). A
    /// light breeze: gusts about every 5 s bending tips up to about 19 degrees, a flutter of
    /// about 1.5 swings per second. Eight characters bend the grass, within a block of their
    /// feet, tips pushed aside up to about 35 degrees.
    fn default() -> Self {
        Self {
            enabled: true,
            radius: 48.0,
            hysteresis: 8.0,
            fade_start: 36.0,
            max_builds_in_flight: 2,
            max_sync_builds: 8,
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
            view_lean: 0.25,
            wind_direction: Vec2::new(0.8, 0.6),
            gust_strength: 0.35,
            gust_scale: 24.0,
            gust_speed: 5.0,
            flutter_strength: 0.12,
            flutter_scale: 3.0,
            flutter_speed: 4.5,
            max_interactors: 8,
            interact_radius: 1.0,
            interact_strength: 0.7,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<GrassSettings>().add_plugins((
        material::plugin,
        wind::plugin,
        interaction::plugin,
        field::plugin,
    ));
}
