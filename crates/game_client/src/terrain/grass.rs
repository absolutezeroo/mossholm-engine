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
//! - [`reach`]: how far the grass reaches ([`reach::GrassReach`]), a share of the view
//!   distance within bounds, eased toward it when the view distance changes;
//! - [`field`]: one grass mesh entity per chunk within the reach of the camera, built on the
//!   `AsyncComputeTaskPool`, rebuilt in the frame of an edit, dropped when it leaves the
//!   reach.
//!
//! The terrain keeps its own single material and batch: grass adds one batch of its own.
//! Windowed app only ([`build_app`](crate::build_app)): headless apps have no grass.

pub mod bench;
pub mod blades;
pub mod cards;
pub mod field;
pub mod interaction;
pub mod material;
pub mod reach;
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

/// Grass tunables (INV-22). [`Default`] is the code default; the `grass` section of the
/// client's `client.ron` (`crate::settings`) overrides its scalar values (`wind_direction`
/// and the blade kinds stay code values for now). Out-of-range values are clamped where they
/// are used. The colour values are art direction of the spike: step G4 moves them into the
/// pack's `cover` data. Only the style and the shape of the active style rebuild every mesh
/// (`field::MeshParams`: `cards::CardParams`, or `blades::BladeParams`); the reach (radius
/// and fade, [`reach::GrassReach`]) only changes which chunks have grass and the density of
/// each blade section; colours, fade, lean, wind and interaction are material uniforms.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct GrassSettings {
    /// Whether grass is drawn (F3+V toggles it).
    pub enabled: bool,
    /// Blades or cards.
    pub style: GrassStyle,
    /// The grass radius as a share of the view distance (in blocks: chunks × `CHUNK_SIZE`):
    /// grass is built for every loaded chunk whose box comes within the radius of the camera
    /// ([`reach::GrassReach`]). A share rather than a distance, so a longer view distance
    /// shows grass farther, within `min_radius..=max_radius` for its cost.
    pub radius_share: f32,
    /// Smallest and largest grass radius, in blocks (at most `field::MAX_RADIUS`).
    pub min_radius: f32,
    pub max_radius: f32,
    /// Where grass starts to shrink toward its root, as a share of the radius (0 to 1): it is
    /// gone at the radius, so a chunk's grass never pops in or out. Blades also thin down to
    /// `min_density` there.
    pub fade_start_share: f32,
    /// How fast the radius follows a change of the view distance, in blocks per second (0 or
    /// less: at once). No mesh is rebuilt for it as a whole: the fade moves with the radius,
    /// chunks entering it are built and leaving chunks are dropped as when the camera moves,
    /// and blade sections change density step by step.
    pub radius_speed: f32,
    /// Blocks past the radius before a chunk's grass is dropped, so a chunk at the edge is
    /// not rebuilt each time the camera wobbles across it.
    pub hysteresis: f32,
    /// Chunk grass builds at once on the `AsyncComputeTaskPool` (shared with chunk meshing);
    /// each builds the sections of its chunk that need it.
    pub max_builds_in_flight: usize,
    /// Grass sections (8×8 columns of a chunk) rebuilt within the frame of an edit, like the
    /// terrain's (`ChunkMeshes::remesh_now`): an edit dirties 1 to 4 sections of its chunk
    /// (and those along the border of a chunk beside); a chunk whose dirty sections do not
    /// fit (a mass edit from the server) goes through the async builds.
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

    // Blades style (step G5). The geometry values (count, segments, kinds, variation, density
    // and its steps, budgets) rebuild the meshes; the look values are uniforms.
    /// Blades per block near the camera, 1 to `blades::MAX_BLADES_PER_BLOCK`; farther
    /// sections of a chunk get fewer (`full_density_radius`, `min_density`).
    pub blades_per_block: u8,
    /// Segments of a blade at full density, 1 to `blades::MAX_SEGMENTS`: more segments, a
    /// smoother curve when it bends (a blade of `n` segments is `2n + 1` vertices).
    pub blade_segments: u8,
    /// Segments of a blade in thinned sections (1 to `blade_segments`).
    pub far_blade_segments: u8,
    /// The kinds of blades mixed in the grass, at most `blades::MAX_BLADE_KINDS` (the rest
    /// ignored; none: one [`BladeKind::default`]). Each blade picks one by weight, the weights
    /// modulated by a slow noise per kind (`kind_patchiness`), so kinds gather in patches.
    pub blade_kinds: Vec<BladeKind>,
    /// Size of a cell of the noise that makes patches of taller and shorter grass, in blocks.
    pub height_patch_scale: f32,
    /// Height factor of the shortest and of the tallest patches (each blade's height from its
    /// kind times the factor of the place it grows).
    pub height_patch_min: f32,
    pub height_patch_max: f32,
    /// Share of the blades that stand out taller than their neighbours (0 to 1), and by which
    /// factor (1 to `blades::MAX_TALL_FACTOR`).
    pub tall_blade_share: f32,
    pub tall_blade_factor: f32,
    /// Size of a cell of the noise that gathers the kinds in patches, in blocks.
    pub kind_patch_scale: f32,
    /// How much that noise sways the kinds' weights (0: evenly mixed everywhere; 1: a kind
    /// can vanish where its noise is lowest).
    pub kind_patchiness: f32,
    /// How far a root moves from its place in the even sequence of its block, as a share of
    /// the spacing between `blades_per_block` blades (0 to 1): breaks the sequence's lattice,
    /// which would otherwise repeat block after block in rows.
    pub blade_root_jitter: f32,
    /// Largest twist of a blade from its root to its tip, in radians (at most
    /// `blades::MAX_TWIST`), either way: its faces turn along its length.
    pub blade_max_twist: f32,
    /// How far a bent blade (wind, characters, view lean) may pass a closed edge of its
    /// block's top face, in blocks (at most `blades::MAX_EDGE_SLACK`). Blades never stand
    /// past their face: a side whose neighbours across it are not grass sites at the same
    /// level (a step, a cliff, a wall, a chunk border) is closed, and blades near it bend
    /// less (`blades` module docs).
    pub blade_edge_slack: f32,
    /// Within this distance of the camera, in blocks, every blade is shown.
    pub full_density_radius: f32,
    /// Share of the blades still shown where the fade starts and beyond (0.05 to 1): the
    /// density falls linearly from 1 at `full_density_radius` to it. The survivors widen.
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
    /// Most vertices of one chunk's blades, shared evenly by its 16 sections (each its own
    /// mesh, rebuilt alone): past its share (stacked grass layers), a section gets
    /// proportionally fewer blades, counted by `client/grass/clamped`.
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
    /// A radius of 3/16 of the view distance between 24 and 80 blocks (48 at the default 8
    /// chunks, the research note's default), the last quarter of it a fade (12 blocks at 48,
    /// Veloren's), eased at 16 blocks/s. Blades: 20 per block within 16 blocks of the camera,
    /// 3 segments, thinning to a quarter where the fade starts (survivors up to 1.6 times
    /// wider, 2 segments): about 0.65 M vertices on a flat meadow at the default view
    /// distance, 143 k for the densest chunk (estimate in the `blades` module docs). Four
    /// kinds ([`BladeKind::defaults`]), in patches about 12 blocks wide; heights times 0.65
    /// to 1.35 in patches about 9 blocks wide, one blade in 25 a third taller; roots moved
    /// 0.6 of a spacing off the even sequence, twisted up to 0.6 radian (34 degrees), bent
    /// tips at most 0.05 block past a closed edge. Cards: three crossed cards per
    /// block, 0.3 to 0.55 block tall. A breeze: a slow gust noise, rolling waves 20 blocks
    /// apart at 6 blocks/s bending tips about 19 degrees more on their crests, a flutter of
    /// about 1.5 swings per second. Eight characters bend the grass, within a block of their
    /// feet, tips pushed aside up to about 35 degrees.
    fn default() -> Self {
        Self {
            enabled: true,
            style: GrassStyle::Blades,
            radius_share: 0.1875,
            min_radius: 24.0,
            max_radius: 80.0,
            fade_start_share: 0.75,
            radius_speed: 16.0,
            hysteresis: 8.0,
            max_builds_in_flight: 2,
            max_sync_builds: 16,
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
            blade_kinds: BladeKind::defaults(),
            height_patch_scale: 9.0,
            height_patch_min: 0.65,
            height_patch_max: 1.35,
            tall_blade_share: 0.04,
            tall_blade_factor: 1.35,
            kind_patch_scale: 12.0,
            kind_patchiness: 0.6,
            blade_root_jitter: 0.6,
            blade_max_twist: 0.6,
            blade_edge_slack: 0.05,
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

/// A kind of grass blade (step G5 refinement): its share of the blades, its size, shape and
/// colour ranges. Every blade picks a kind ([`GrassSettings::blade_kinds`]), then its own
/// values within the kind's ranges from its position hash. Data, not code: a new kind is a
/// new entry (until G4 moves the kinds into the pack's `cover` data with the colours).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BladeKind {
    /// Relative share of the blades of this kind (0 or more; the shares need not add up to
    /// 1).
    pub weight: f32,
    /// Height range, in blocks, before the patch factor
    /// ([`GrassSettings::height_patch_min`]).
    pub min_height: f32,
    pub max_height: f32,
    /// Width range at the base, in blocks; a blade tapers to a point at its tip.
    pub min_width: f32,
    pub max_width: f32,
    /// Range of the still curve: horizontal reach of the tip per block of height, toward the
    /// side the blade faces (a quadratic curve, upright at the root).
    pub min_curve: f32,
    pub max_curve: f32,
    /// Largest straight lean per block of height (0 up to it), in a direction of the blade's
    /// own, apart from the side it faces and curves toward.
    pub max_lean: f32,
    /// Factor on the block's linear tint (r, g, b): the kind's own value and hue (each
    /// result clamped to 1).
    pub tint: [f32; 3],
}

impl Default for BladeKind {
    /// The common meadow blade, 0.45 to 0.75 block tall.
    fn default() -> Self {
        Self {
            weight: 1.0,
            min_height: 0.45,
            max_height: 0.75,
            min_width: 0.08,
            max_width: 0.13,
            min_curve: 0.1,
            max_curve: 0.45,
            max_lean: 0.15,
            tint: [1.0, 1.0, 1.0],
        }
    }
}

impl BladeKind {
    /// The default mix: meadow blades (55 %), tall thin straight blades a little lighter and
    /// yellower (20 %), short wide curled blades a little darker and bluer (15 %), and splayed
    /// tufts leaning far out (10 %).
    pub fn defaults() -> Vec<Self> {
        let meadow = Self {
            weight: 0.55,
            ..Self::default()
        };
        let tall = Self {
            weight: 0.2,
            min_height: 0.7,
            max_height: 1.0,
            min_width: 0.05,
            max_width: 0.08,
            min_curve: 0.05,
            max_curve: 0.3,
            max_lean: 0.12,
            tint: [1.06, 1.03, 0.88],
        };
        let short = Self {
            weight: 0.15,
            min_height: 0.25,
            max_height: 0.42,
            min_width: 0.12,
            max_width: 0.18,
            min_curve: 0.25,
            max_curve: 0.6,
            max_lean: 0.2,
            tint: [0.88, 0.97, 0.95],
        };
        let tuft = Self {
            weight: 0.1,
            min_height: 0.3,
            max_height: 0.5,
            min_width: 0.06,
            max_width: 0.1,
            min_curve: 0.35,
            max_curve: 0.7,
            max_lean: 0.5,
            tint: [0.96, 1.02, 0.9],
        };
        vec![meadow, tall, short, tuft]
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<GrassSettings>().add_plugins((
        reach::plugin,
        material::plugin,
        wind::plugin,
        interaction::plugin,
        field::plugin,
    ));
}
