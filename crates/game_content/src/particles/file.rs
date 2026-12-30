//! What an `assets/particles/<name>.ron` file writes.

use serde::Deserialize;

use crate::between::Between;

/// `assets/particles/<name>.ron`: the effect `pack:name`, all that is given off when it starts.
///
/// ```ron
/// // Two or three sparks that jump, fall and go out.
/// (
///     emitters: [(
///         count: (2, 3),
///         color: ["#ffd27a"],
///         glow: 1.0,
///         speed: (1.0, 3.0),
///         gravity: 14.0,
///         life_s: (0.3, 0.8),
///         size: 0.05,
///     )],
/// )
/// ```
///
/// Lengths are in blocks and times in seconds. A `Between` is a number, or `(least, most)`: each
/// particle then has its own, between the two. A list over a life has 1 to 8 points,
/// `(when, value)`, from 0, its start, to 1, its end.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ParticleFile {
    /// The effect this one takes the place of everywhere, `pack:name`, of a pack this one depends on.
    #[serde(default)]
    pub replaces: Option<String>,
    /// From how far it is seen, 4 to 128 blocks.
    #[serde(default = "seen_from")]
    pub seen_from: f32,
    /// What it is for, which says what gives way when there are too many particles.
    #[serde(default)]
    pub matters: Matters,
    /// Once it started, another as near and as soon does not: a wall of a hundred blocks that change together
    /// gives a few, not a hundred. Left out, each starts.
    #[serde(default)]
    pub apart: Option<Apart>,
    /// The kinds of particles it gives off, 1 to 8.
    pub emitters: Vec<EmitterFile>,
    /// Where it appears by itself, around the player: at most 8 places. This is what makes the air of a
    /// place: dust in the light, fireflies at night, embers over a hot ground.
    #[serde(default)]
    pub appears: Vec<AppearsFile>,
}

/// What an effect is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matters {
    /// It only makes a place alive: dust, fireflies, what drifts in the air. The first to give way, from afar first.
    Decor,
    /// Something happens: a block breaks, someone lands.
    #[default]
    Event,
    /// Whoever does not see it comes to harm: a part of the room is kept for these, and a player who has
    /// fewer particles shown still has all of them.
    Warning,
}

/// How far from each other the starts of one effect are, in place and in time: `(blocks: 4, seconds: 0.25)`.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apart {
    /// 0.5 to 32.
    pub blocks: f32,
    /// 0.05 to 10.
    pub seconds: f32,
}

fn seen_from() -> f32 {
    32.0
}

/// One kind of particle: how many, from where, and what becomes of each.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EmitterFile {
    /// What each one looks like.
    #[serde(default)]
    pub look: ParticleLook,
    /// Whose colour it takes.
    #[serde(default)]
    pub colored_by: ColoredBy,
    /// Colours, `"#rrggbb"`: each particle takes one of them. White when left out.
    #[serde(default)]
    pub color: Vec<String>,
    /// Its colour as it ages, which multiplies the others: `[(0, "#ffffff"), (1, "#803010")]`.
    #[serde(default)]
    pub color_over_life: Option<Vec<(f32, String)>>,
    /// How much of it is seen as it ages, 0 to 1. Only with `drawn: soft` or `drawn: add`.
    #[serde(default)]
    pub opacity_over_life: Option<Vec<(f32, f32)>>,
    /// How much of its light is its own, 0 to 1: at 1 it is as bright in the dark.
    #[serde(default)]
    pub glow: f32,
    /// How it is drawn over what is behind.
    #[serde(default)]
    pub drawn: Blending,
    /// How it is turned.
    #[serde(default)]
    pub facing: Facing,
    /// How long after the effect starts, 0 to 60.
    #[serde(default)]
    pub delay_s: Between,
    /// How many at once, 0 to 256: 1 when left out, or none with a `per_s`.
    #[serde(default)]
    pub count: Option<Between>,
    /// How many a second after that, 0 to 200, for `lasts_s`.
    #[serde(default)]
    pub per_s: f32,
    /// How long `per_s` goes on, 0 to 60.
    #[serde(default)]
    pub lasts_s: Between,
    /// Where each one starts.
    #[serde(default)]
    pub from: EffectPlace,
    /// Moves that place, -16 to 16 each: `(0, 0.5, 0)`.
    #[serde(default)]
    pub offset: (f32, f32, f32),
    /// The way it goes, `(x, y, z)`; every way when left out. Straight up is `(0, 1, 0)`.
    #[serde(default)]
    pub toward: Option<(f32, f32, f32)>,
    /// How far from that way it may go, 0 to 180 degrees.
    #[serde(default)]
    pub spread_degrees: f32,
    /// How fast it goes that way, 0 to 64 blocks a second.
    #[serde(default)]
    pub speed: Between,
    /// How fast it goes away from the middle of the place, -64 to 64.
    #[serde(default)]
    pub outward: Between,
    /// The share of the speed of what starts it that it keeps, 0 to 1.
    #[serde(default)]
    pub keeps: f32,
    /// How fast it falls faster, -64 to 64 blocks a second, each second: what is dropped has 25, smoke
    /// less than 0.
    #[serde(default)]
    pub gravity: f32,
    /// How much the air holds it back, 0 to 20: at 1, it loses two thirds of its speed in a second.
    #[serde(default)]
    pub drag: f32,
    /// Has it go from side to side.
    #[serde(default)]
    pub sway: Option<Sway>,
    /// How long it is there, 0.05 to 60.
    #[serde(default = "life")]
    pub life_s: Between,
    /// Its side, 0.01 to 4.
    #[serde(default = "size")]
    pub size: Between,
    /// What its size is multiplied by as it ages, 0 to 16: `[(0, 1), (1, 0)]` shrinks away.
    #[serde(default)]
    pub size_over_life: Option<Vec<(f32, f32)>>,
    /// How far it is turned at first, in degrees, -360 to 360.
    #[serde(default)]
    pub turn_degrees: Between,
    /// How fast it turns, -3600 to 3600 degrees a second.
    #[serde(default)]
    pub spin_degrees: Between,
    /// What it does when it meets a block.
    #[serde(default)]
    pub at_blocks: AtBlocks,
    /// What it does when it gets into a fluid or out of one.
    #[serde(default)]
    pub at_fluids: AtFluids,
    /// The effects that start where it first meets a block, or a fluid that stops or ends it, `name`
    /// or `pack:name`: at most 8.
    #[serde(default)]
    pub at_contact: Vec<String>,
    /// The effects that start where it ends: at most 8.
    #[serde(default)]
    pub at_end: Vec<String>,
}

fn life() -> Between {
    Between::one(1.0)
}

fn size() -> Between {
    Between::one(0.1)
}

/// What a particle looks like.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ParticleLook {
    /// A plain square, of its colour.
    #[default]
    Square,
    /// A piece of the texture of the block the effect is about, coloured as the block is.
    Block {
        /// The side of the piece, in pixels, 1 to 32.
        #[serde(default = "piece")]
        pixels: u8,
    },
    /// A picture.
    Picture {
        /// `assets/textures/particles/<name>.png` of this pack, or `pack:name` for one of a pack it
        /// depends on: a square of at most 64 pixels a side, or `frames` of them side by side.
        texture: String,
        /// How many images it holds, 1 to 64.
        #[serde(default = "one_frame")]
        frames: u16,
        /// Which of them is shown.
        #[serde(default)]
        plays: FramesPlayed,
    },
}

fn piece() -> u8 {
    4
}

fn one_frame() -> u16 {
    1
}

/// Which image of a picture is shown.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramesPlayed {
    /// From the first to the last over its life.
    #[default]
    OverLife,
    /// One of them for each particle, always the same.
    One,
    /// One after the other, this many a second (0.1 to 60), again and again.
    PerSecond(f32),
}

/// Whose colour a particle takes, beside its own `color`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColoredBy {
    /// Its own alone.
    #[default]
    Itself,
    /// The tint of the block the effect is about: for a grey picture of something of that block.
    Tint,
    /// The colour the block has on the whole: for dust, or what a fluid gives off.
    Block,
}

/// How a particle is drawn over what is behind.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blending {
    /// Whole, with holes where its picture has some.
    #[default]
    Cut,
    /// Seen through, as much as its picture and its `opacity_over_life` say: smoke, mist.
    Soft,
    /// Added to what is behind, which it only makes brighter: a flash, a spark.
    Add,
}

/// How a particle is turned.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    /// Towards the camera.
    #[default]
    Camera,
    /// Upright, turned to the camera around its height alone.
    Upright,
    /// Flat on the ground.
    Flat,
    /// Along the way it goes, longer the faster: a spark, a drop.
    Along,
}

/// The place an effect's particles start from. What starts the effect gives its own: a block broken
/// gives its whole cell, one struck the face and where on it, a step the ground under the feet.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectPlace {
    /// Anywhere in the place of what starts it.
    #[default]
    Place,
    /// Its middle.
    Middle,
    /// In a ball around its middle.
    Ball {
        /// 0 to 16.
        radius: f32,
        /// On its surface alone.
        #[serde(default)]
        hollow: bool,
    },
    /// In a box around its middle.
    Box {
        /// Its whole size, 0 to 32 each.
        size: (f32, f32, f32),
    },
    /// On a flat ring around its middle.
    Ring {
        /// 0 to 16.
        radius: f32,
    },
}

/// A movement from side to side, each particle its own way.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sway {
    /// How far, 0 to 4 blocks.
    pub blocks: f32,
    /// How long it takes to go and come back, 0.1 to 60.
    pub every_s: f32,
}

/// What a particle does when it meets a block's shape.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtBlocks {
    /// It is held back: along a side it goes on, on the ground it stays until its end.
    #[default]
    Stops,
    /// It goes through.
    Through,
    /// It ends.
    Ends,
    /// It jumps back with this share of its speed, 0 to 1.
    Bounces(f32),
}

/// What a particle does at the surface of a fluid, from either side.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtFluids {
    /// It goes through.
    #[default]
    Through,
    /// It stays on it until its end: what floats.
    Stops,
    /// It ends: a drop, or a bubble.
    Ends,
}

/// Whether the sky is seen from where an effect appears.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkyOver {
    /// Either way.
    #[default]
    Any,
    /// Under the open sky.
    Open,
    /// Under something.
    Covered,
}

/// A place an effect appears in by itself, around the player. All that it says must hold.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AppearsFile {
    /// How often it would start if every place around did, above 0, to 200 a second: with a tenth of
    /// them that do, a tenth of it.
    pub per_s: f32,
    /// How far around the player, 2 to 48 blocks.
    #[serde(default = "within")]
    pub within: f32,
    /// The biomes, `pack:name`: any when left out. Those the world's sky lists: the others are not told
    /// to a client.
    #[serde(default)]
    pub biomes: Vec<String>,
    /// The weathers, `pack:name`: any when left out.
    #[serde(default)]
    pub weathers: Vec<String>,
    /// The hours, `(from, to)` on a clock of 24: `(20, 5)` is the night.
    #[serde(default)]
    pub hours: Option<(f32, f32)>,
    /// Whether the sky is over it.
    #[serde(default)]
    pub sky: SkyOver,
    /// The light there, `(least, most)`, 0 to 15: the sky's, as the hour makes it, or the blocks'.
    #[serde(default = "any_light")]
    pub light: (u8, u8),
    /// The blocks right under it, `pack:name`: any when left out.
    #[serde(default)]
    pub over: Vec<String>,
    /// The blocks right over it: any when left out.
    #[serde(default)]
    pub under: Vec<String>,
    /// The fluid it is in, `pack:name`; in the air when left out.
    #[serde(default)]
    pub in_fluid: Option<String>,
}

fn within() -> f32 {
    16.0
}

fn any_light() -> (u8, u8) {
    (0, 15)
}
