//! Stylized grass on grass blocks, client-side only (steps G0 to G3 and G5 of
//! `reports/Stylized grass.md`, design in `research_notes/Grass/stylized_grass.md`). Two
//! styles ([`GrassStyle`]): dense geometric **blades** (the default, step G5) or sprite
//! **cards** (steps G0 to G3).
//!
//! - [`cards`]: which block tops grow grass (the sites) and the card geometry, a pure function
//!   of the chunk and the chunk above it (a position hash, no RNG, no world seed);
//! - [`blades`]: the blade geometry on the same sites, with fewer blades per block farther
//!   from the camera (per 8×8-column section of a chunk) and a vertex budget per chunk;
//! - [`material`]: one shared `GrassMaterial` (alpha cutout, both faces, casts no shadow,
//!   receives them), its shader `grass.wesl` with matching prepass entry points, which also
//!   moves the grass: distance fade, density thinning, view lean, wind and characters pushing
//!   it aside;
//! - [`wind`]: the wind's noise phases, our own wrapped clock (never Bevy's `globals.time`);
//! - [`interaction`]: the characters the cards bend away from this frame (the local player,
//!   then those nearest the camera), a bounded list for the material's uniform;
//! - [`field`]: one grass mesh entity per chunk within [`GrassSettings::radius`] of the
//!   camera, built on the `AsyncComputeTaskPool`, rebuilt in the frame of an edit, dropped
//!   when it leaves the radius.
//!
//! The terrain keeps its own single material and batch: grass adds one batch of its own.
//! Windowed app only ([`build_app`](crate::build_app)): headless apps have no grass.

pub mod blades;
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

/// Largest horizontal displacement of a grass point per block of height above its root (wind,
/// view lean and characters together, about 39 degrees). A hard bound, not a tunable: the
/// shader clamps the bend to it, and the grass meshes' bounding boxes are widened by it
/// (`cards::CardParams`, `blades::BladeParams`).
pub const MAX_BEND: f32 = 0.8;

/// How the grass is drawn. Switching rebuilds every grass mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GrassStyle {
    /// Dense tapered geometric blades, no texture: a base-to-tip gradient from the block's
    /// tint, curved, swaying in rolling gusts (step G5; the owner's visual reference is the
    /// Minecraft mod "Grassier Grass", used only as a reference for the look).
    #[default]
    Blades,
    /// Crossed sprite cards sampling the cover sprite (steps G0 to G3).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "chosen from `client.ron` (C5); built only by tests until then"
        )
    )]
    Cards,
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
/// moves them into the pack's `cover` data. Only the style and the shape of the active style
/// rebuild the meshes (`field::MeshParams`: `cards::CardParams`, or `blades::BladeParams`,
/// which also holds the blade density, hence `radius` and `fade_start`); colours, fade,
/// lean, wind and interaction are material uniforms.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct GrassSettings {
    /// Whether grass is drawn (F3+V toggles it).
    pub enabled: bool,
    /// Blades or cards.
    pub style: GrassStyle,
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
    /// Cards per grass block, 1 to `cards::MAX_CARDS_PER_BLOCK` (cards style).
    pub cards_per_block: u8,
    /// Width of a card, in blocks.
    pub card_width: f32,
    /// Height range of a card, in blocks: each card picks one from its position hash.
    pub min_height: f32,
    pub max_height: f32,
    /// Largest horizontal offset of a card's root from its block's centre, in blocks.
    pub jitter: f32,
    /// Brightness factor of the sprite at the root (cards style). The `short_grass` sprite is
    /// about twice as bright as `grass_top` (mean linear value 0.815 against 0.411), so about
    /// 0.5 makes the root the colour of the ground it grows from.
    pub root_value: f32,
    /// Brightness factor of the sprite at the tip (cards style).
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
    /// Size of a gust noise cell, in blocks. The gust noise also bends the fronts of the
    /// rolling waves (`wave_*`), so they meander instead of marching in straight lines.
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

    // Blades style (step G5). The geometry values (count, segments, sizes, curve, overhang,
    // density and its steps, budgets) rebuild the meshes; the look values are uniforms.
    /// Blades per block near the camera, 1 to `blades::MAX_BLADES_PER_BLOCK`; farther
    /// sections of a chunk get fewer (`full_density_radius`, `min_density`).
    pub blades_per_block: u8,
    /// Segments of a blade at full density, 1 to `blades::MAX_SEGMENTS`: more segments, a
    /// smoother curve when it bends (a blade of `n` segments is `2n + 1` vertices).
    pub blade_segments: u8,
    /// Segments of a blade in thinned sections (1 to `blade_segments`).
    pub far_blade_segments: u8,
    /// Height range of a blade, in blocks: each blade picks one from its position hash.
    pub blade_min_height: f32,
    pub blade_max_height: f32,
    /// Width range of a blade at its base, in blocks; it tapers to a point at the tip.
    pub blade_min_width: f32,
    pub blade_max_width: f32,
    /// Range of a blade's still curve: horizontal reach of its tip per block of height (a
    /// quadratic curve, upright at the root). Wind and characters bend it further.
    pub blade_min_curve: f32,
    pub blade_max_curve: f32,
    /// How far past the edges of its block's top face a blade's root may stand, in blocks
    /// (at most `blades::MAX_OVERHANG`): grass spills a little over block edges instead of
    /// stopping square.
    pub blade_overhang: f32,
    /// Within this distance of the camera, in blocks, every blade is shown.
    pub full_density_radius: f32,
    /// Share of the blades still shown at `fade_start` and beyond (0.05 to 1): the density
    /// falls linearly from 1 at `full_density_radius` to it. The survivors widen.
    pub min_density: f32,
    /// Widest a surviving blade gets where the density thins, as a factor of its width (1 to
    /// `blades::MAX_WIDEN`): it widens by `1 / sqrt(density)` up to this, so thinned grass
    /// still covers the ground.
    pub max_widen: f32,
    /// Density steps of the meshes (1 to `blades::MAX_LOD_LEVELS`): a section of a chunk
    /// holds `blades_per_block × k / lod_levels` blades per block (rounded up) for the
    /// smallest `k` that covers what the shader shows there. More steps: fewer hidden blades
    /// in the meshes, more rebuilds as the camera moves.
    pub lod_levels: u8,
    /// A section's density is picked as if the camera were this many blocks closer, so its
    /// mesh is dense enough before the camera gets there (no blade appears late).
    pub lod_margin: f32,
    /// A section keeps a denser mesh until the camera is this many blocks farther than the
    /// distance that asked for it: no rebuild back and forth at a step.
    pub lod_hysteresis: f32,
    /// Most vertices of one chunk's blades: past it (stacked grass layers), every section of
    /// the chunk gets proportionally fewer blades, counted by `client/grass/clamped`.
    pub max_chunk_vertices: usize,
    /// Most vertices of all the grass together: past it, no section gets denser and new
    /// chunks get the thinnest density, until the total falls back under it.
    pub max_total_vertices: usize,
    /// Brightness factor of a blade at its root and at its tip, times the block's tint
    /// (`grass_top` averages a linear value of 0.411: a root a little below it reads as the
    /// shade between blades).
    pub blade_root_value: f32,
    pub blade_tip_value: f32,
    /// Relative brightness jitter from blade to blade (0 for none).
    pub blade_value_jitter: f32,
    /// Hue jitter from blade to blade, toward yellow or toward blue-green (0 for none).
    pub blade_hue_jitter: f32,
    /// Extra brightness of the upper part of the blades when the camera looks toward the sun,
    /// a cheap stand-in for light shining through them (0 for none).
    pub translucency: f32,
    /// Share of the blade's own normal in its lighting normal, the rest being the ground's up
    /// normal (0: lit exactly like the ground it grows from; 1: like a flat strip).
    pub normal_blend: f32,
    /// Tip displacement per block of height on the crest of a rolling wave (bands of bent
    /// grass travelling downwind), 0 for none. Both styles.
    pub wave_strength: f32,
    /// Distance between two wave crests, in blocks.
    pub wave_length: f32,
    /// Speed of the waves along the wind, in blocks per second.
    pub wave_speed: f32,
    /// Share of a wave that bends the grass (0 to 1): narrow bands between calm ones.
    pub wave_band: f32,
    /// How far the gust noise pushes the wave fronts, in wavelengths (0: straight fronts).
    pub wave_meander: f32,
}

impl Default for GrassSettings {
    /// A 48-block radius (the research note's default) with a 12-block fade (Veloren's).
    /// Blades: 20 per block within 16 blocks of the camera, 3 segments, 0.5 to 0.8 block tall
    /// (lush, below a player's waist), thinning to a quarter at 36 blocks (survivors up to 1.6
    /// times wider, 2 segments): about 0.65 M vertices on a flat meadow, 143 k for the
    /// densest chunk (estimate in the `blades` module docs). Cards: three crossed cards per
    /// block, 0.3 to 0.55 block tall. A breeze: a slow gust noise, rolling waves 20 blocks
    /// apart at 6 blocks/s bending tips about 19 degrees more on their crests, a flutter of
    /// about 1.5 swings per second. Eight characters bend the grass, within a block of their
    /// feet, tips pushed aside up to about 35 degrees.
    fn default() -> Self {
        Self {
            enabled: true,
            style: GrassStyle::Blades,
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
            gust_strength: 0.2,
            gust_scale: 24.0,
            gust_speed: 5.0,
            flutter_strength: 0.1,
            flutter_scale: 3.0,
            flutter_speed: 4.5,
            max_interactors: 8,
            interact_radius: 1.0,
            interact_strength: 0.7,
            blades_per_block: 20,
            blade_segments: 3,
            far_blade_segments: 2,
            blade_min_height: 0.5,
            blade_max_height: 0.8,
            blade_min_width: 0.08,
            blade_max_width: 0.14,
            blade_min_curve: 0.1,
            blade_max_curve: 0.45,
            blade_overhang: 0.08,
            full_density_radius: 16.0,
            min_density: 0.25,
            max_widen: 1.6,
            lod_levels: 8,
            lod_margin: 4.0,
            lod_hysteresis: 4.0,
            max_chunk_vertices: 200_000,
            max_total_vertices: 1_500_000,
            blade_root_value: 0.32,
            blade_tip_value: 0.85,
            blade_value_jitter: 0.12,
            blade_hue_jitter: 0.06,
            translucency: 0.5,
            normal_blend: 0.35,
            wave_strength: 0.35,
            wave_length: 20.0,
            wave_speed: 6.0,
            wave_band: 0.45,
            wave_meander: 1.0,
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
