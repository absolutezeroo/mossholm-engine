//! `assets/blocks/<name>.ron`: how each block looks (ADR 0022), client-side data kept apart
//! from the gameplay definition in `blocks/<name>.ron`. Resolved here, without I/O, into the
//! texture array's layer list and a [`BlockAppearances`] table for the mesher.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_voxel::{
    AIR_NAME, BlockAppearance, BlockAppearances, BlockFlags, BlockId, BlockRegistry,
    CONNECTION_VARIANTS, CellTurn, Face, FaceFlags, FaceTexture, FluidLook, Joins,
    LyingAppearances, MAX_OFFSET, MAX_TINTS, Offset, Tiled, VariantAppearances,
};
use serde::Deserialize;

use crate::texture_meta::{
    GLOW_SUFFIX, Glow, MAX_ANIMATION_SPEED, TEXTURE_META_EXTENSION, TextureAnimation, TextureMeta,
    Tiling,
};
use crate::{
    BlockTag, Condition, ContentError, ENGINE_PACK_ID, LoadError, file_stem, line_of,
    parse_hex_color, parse_ron_with,
};

mod moving;
mod states;

pub use moving::{
    MovingPart, PartAxis, PartBox, PartCurve, PartEase, PartKey, PartMotion, PartMove, PartPose,
    PartRender,
};
use states::Drawing;
pub use states::{DrawnStates, Extra};

/// Most layers of the block texture array, the missing-texture layer included: the minimum
/// `max_texture_array_layers` every wgpu backend guarantees (WebGPU, downlevel, WebGL2), so a
/// pack that loads on one machine loads on all of them.
pub const MAX_TEXTURE_LAYERS: usize = 256;
// The validation message spells it out ("at most 255 textures", `&'static str`).
const _: () = assert!(MAX_TEXTURE_LAYERS == 256);

/// Layer numbers a terrain vertex can carry (ADR 0022 stage C), layer 0 included: the layers,
/// then the numbers of the tiles that joining blocks choose among.
pub const MAX_LAYER_NUMBERS: usize = 1 << 12;
const _: () = assert!(MAX_LAYER_NUMBERS == 4096);
// Spelled out by `used_layers`' message too.
const _: () = assert!(MAX_TINTS == 4096);

/// One block's appearance, the contents of `assets/blocks/<name>.ron`:
///
/// ```ron
/// // content/ns/assets/blocks/block.ron: the look of `ns:block`
/// (
///     textures: top_bottom_side(top: "block_top", bottom: "base", side: "base"),
///     tint: (faces: [up], color: "#8cb950"),
///     overlay: (texture: "block_side_overlay", faces: [north, south, east, west]),
/// )
/// ```
///
/// As for gameplay files, the block comes from the path (pack id + `:` + file stem). A
/// texture name is the stem of a PNG in the pack's `assets/textures/blocks/` (`"base"` is
/// `base.png`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppearanceEntry {
    pub textures: Textures,
    /// The faces multiplied by a tint colour (greyscale textures, such as a top tinted green).
    #[serde(default)]
    pub tint: Option<Tint>,
    /// `random_rotation: [up, down]`: faces turned by a random multiple of 90° chosen from the
    /// block's position (ADR 0022 stage C), so a large flat surface does not show a grid.
    /// Only for textures without an up direction: side faces with baked light from above or
    /// a vertical pattern (an upright log's side, a fringe hanging down) must stay upright.
    /// Rotations only, no mirroring, as Minecraft's random `y` rotations: a mirror would flip
    /// baked lighting.
    #[serde(default)]
    pub random_rotation: Option<Vec<FaceName>>,
    /// `overlay: (texture: "block_side_overlay", faces: [north, south, east, west])`: a texture
    /// with transparency drawn over these faces' own texture (ADR 0022 stage B, amendment of
    /// 2026-12-12). Its opaque texels are multiplied by the block's tint colour (white without
    /// a `tint`); the face's own texture shows through the transparent ones, untinted.
    #[serde(default)]
    pub overlay: Option<Overlay>,
    /// `parts: (base: all("spike_base"), middle: .., tip: ..)`: a tapered stack's
    /// (`tapered`) parts each drawn with their own textures (ADR 0022 amendment of
    /// 2026-12-21), in place of `textures`, which stays its look anywhere a part is not known.
    /// The tint and the random rotations apply to every part; never with an `overlay`.
    #[serde(default)]
    pub parts: Option<Parts>,
    /// `fluid: (translucent: true, fog_color: "#0a1a3c", fog_distance: 48)`: how a fluid
    /// (ADR 0047) looks beside its textures; only on a fluid, which without it is opaque and
    /// hides nearly everything from an eye inside.
    #[serde(default)]
    pub fluid: Option<FluidEntry>,
    /// `translucent: true`: drawn blended with what lies behind it, each texel as opaque as its
    /// alpha says, on a block that is `opaque: false` and not `render: cutout` (ADR 0022,
    /// amendment of 2026-12-23). Only its faces turned to the eye are drawn, and none between two
    /// such blocks unless `connect` says `inner_faces: true`. A fluid says it in `fluid`.
    #[serde(default)]
    pub translucent: bool,
    /// `animation: (speed: 0.5, states: [(when: {"active": false}, speed: 0)])`: how fast this
    /// block plays the animations of its textures (their `.mossmeta` files, ADR 0022 stage C).
    #[serde(default)]
    pub animation: Option<BlockAnimation>,
    /// `glow: (states: [(when: {"active": false}, on: false)])`: in which states the glows of
    /// its textures (their `<name>_glow.png`, [`GLOW_SUFFIX`]) are drawn. Always, without it.
    #[serde(default)]
    pub glow: Option<BlockGlow>,
    /// `connect: (with: same_block, inner_faces: false)`: the blocks its faces join, for its
    /// textures with tiles (their `.mossmeta` files' `tiles`, ADR 0022 stage C). Without it a
    /// block with such a texture joins its own kind, and so does a `translucent` one, without
    /// `inner_faces` (one translucent in some states only joins its own state).
    #[serde(default)]
    pub connect: Option<Connect>,
    /// `offset: (sideways: 2, rotate: true)`: each block of it drawn a little beside its place,
    /// or turned, by its position ([`OffsetEntry`]), so that many of them do not stand in rows.
    #[serde(default)]
    pub offset: Option<OffsetEntry>,
    /// `states: [(when: {"part": "1"}, textures: all("block_upper"))]`: states drawn otherwise
    /// ([`DrawnStates`]). The first entry whose condition a state meets gives its look.
    #[serde(default)]
    pub states: Vec<DrawnStates>,
    /// `moving: [(name: "blades", boxes: [..], motions: [(does: turn(axis: z, ms: 400))])]`:
    /// its parts that turn, slide or grow ([`MovingPart`], ADR 0059), by its state and as time
    /// goes; at most [`MAX_MOVING_PARTS`](game_voxel::MAX_MOVING_PARTS).
    #[serde(default)]
    pub moving: Vec<MovingPart>,
    /// `body: false`: its `shape` is not drawn, its `moving` parts are all there is to see of it.
    /// For a block that hides none of its neighbours' faces.
    #[serde(default = "drawn")]
    pub body: bool,
}

fn drawn() -> bool {
    true
}

/// How far from its place a block is drawn, see [`AppearanceEntry::offset`]: chosen by its
/// position, the same on every client. Distances in sixteenths of a block, 0 to [`MAX_OFFSET`].
/// Only the look: what it collides with and is aimed at stays. For a block with a `shape` that
/// hides none of its neighbours' faces.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OffsetEntry {
    /// Farthest either way along x, and along z.
    pub sideways: u8,
    /// Farthest down (into the ground), and up.
    pub down: u8,
    pub up: u8,
    /// Between two places it may take, counted from its own: 1 (anywhere) to [`MAX_OFFSET`].
    pub step: u8,
    /// Also turned about the vertical by a random number of quarter turns, its boxes with its
    /// textures.
    pub rotate: bool,
    /// `false`: each block of a column stands its own way, instead of all alike (what a stack
    /// needs to stay in one piece).
    pub column: bool,
}

// The validation messages spell it out.
const _: () = assert!(MAX_OFFSET == 8);

impl Default for OffsetEntry {
    fn default() -> Self {
        Self {
            sideways: 0,
            down: 0,
            up: 0,
            step: 1,
            rotate: false,
            column: true,
        }
    }
}

impl OffsetEntry {
    /// What is wrong with it, if anything.
    fn problem(&self) -> Option<&'static str> {
        let farthest = self.sideways.max(self.down).max(self.up);
        if farthest > MAX_OFFSET || !(1..=MAX_OFFSET).contains(&self.step) {
            return Some(
                "`sideways`, `down` and `up` from 0 to 8 and `step` from 1 to 8, in sixteenths \
                 of a block",
            );
        }
        (farthest < self.step && !self.rotate)
            .then_some("at least one `step` sideways, down or up, or `rotate: true`")
    }

    /// The checked entry as the mesher reads it.
    fn offset(self) -> Offset {
        Offset {
            sideways: self.sideways,
            down: self.down,
            up: self.up,
            step: self.step,
            rotate: self.rotate,
            column: self.column,
        }
    }
}

/// Who a block's faces join and what a join does, see [`AppearanceEntry::connect`]; every value
/// is optional.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Connect {
    pub with: ConnectWith,
    /// `false`: nothing is drawn between two joined blocks, where one touches all of the other's
    /// face.
    pub inner_faces: bool,
    /// `false`: a neighbour whose face is hidden by the block in front of it does not join, so
    /// the texture's edge follows what is seen.
    pub under_covers: bool,
}

impl Default for Connect {
    fn default() -> Self {
        Self {
            with: ConnectWith::SameBlock,
            inner_faces: true,
            under_covers: true,
        }
    }
}

/// The blocks joined ([`Connect::with`]).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ConnectWith {
    /// The same block, in any state.
    SameBlock,
    /// The same block in the same state.
    SameState,
    /// `blocks(["ns:block", "ns:other"])`: these ones alone, in any state.
    Blocks(Vec<String>),
    /// `tag("ns:tag")`: every block of this tag ([`PackLooks::tags`]).
    Tag(String),
}

impl Connect {
    /// Who the states `ids` of one type join; the ids of `with` in `registry`, a name it does
    /// not have joining nobody. `tags`: at least the one it names.
    fn joins(
        &self,
        registry: &BlockRegistry,
        tags: &BTreeMap<String, BlockTag>,
        id: BlockId,
    ) -> Joins {
        let of_types = |names: &[&str]| -> Vec<BlockId> {
            let types: Vec<_> = names
                .iter()
                .filter_map(|name| registry.type_of(name))
                .collect();
            registry
                .ids()
                .filter(|&id| {
                    registry
                        .block_type(id)
                        .is_some_and(|block| types.contains(&block))
                })
                .collect()
        };
        let with = match &self.with {
            ConnectWith::SameState => vec![id],
            ConnectWith::SameBlock => of_types(&[file_name_of(registry, id)]),
            ConnectWith::Blocks(names) => {
                of_types(&names.iter().map(String::as_str).collect::<Vec<_>>())
            }
            ConnectWith::Tag(tag) => tags
                .get(tag)
                .map(|tag| of_types(&tag.members.iter().map(String::as_str).collect::<Vec<_>>()))
                .unwrap_or_default(),
        };
        Joins::new(with, self.inner_faces, self.under_covers)
    }
}

/// A texture with tiles among the layers ([`PackAppearances::tiled`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TiledTexture {
    /// The layer of its texture: its look where nothing chooses a tile.
    pub layer: u16,
    /// The layer number of its first tile, the others following; `None` when the shader
    /// chooses among the images of `layer` itself.
    pub first: Option<u16>,
    pub tiling: Tiling,
}

impl TiledTexture {
    /// The layer numbers of its tiles, in order; none when the shader chooses.
    pub fn numbers(&self) -> impl Iterator<Item = u16> {
        let tiles = self.tiling.method().map_or(0, |method| method.tiles());
        self.first
            .into_iter()
            .flat_map(move |first| (0..tiles).map(move |tile| first.saturating_add(tile)))
    }
}

/// Farthest an eye in a fluid may see ([`FluidEntry::fog_distance`]), in blocks.
pub const MAX_FLUID_FOG_DISTANCE: u16 = 1024;
// The validation message spells it out.
const _: () = assert!(MAX_FLUID_FOG_DISTANCE == 1024);

/// `fluid: (translucent: .., fog_color: .., fog_distance: .., flow: ..)`, see [`AppearanceEntry::fluid`].
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidEntry {
    /// Blended with what lies behind, by the texture's alpha; else drawn opaque, whatever the
    /// texture's alpha.
    #[serde(default)]
    pub translucent: bool,
    /// The colour everything fades to around an eye in the fluid, `#rrggbb`.
    pub fog_color: String,
    /// Where nothing shows any more, in blocks from the eye: 1 to [`MAX_FLUID_FOG_DISTANCE`].
    pub fog_distance: u16,
    /// The texture of its sides and of a surface that runs, drawn along the current (ADR 0047,
    /// step W8): painted running down. It repeats over neighbouring blocks. Without it the
    /// fluid's `textures` stay everywhere.
    #[serde(default)]
    pub flow: Option<String>,
}

impl FluidEntry {
    /// The checked entry as the mesher and the client read it.
    fn look(&self, layers: &Layers<'_>) -> FluidLook {
        FluidLook {
            translucent: self.translucent,
            fog_color: parse_hex_color(&self.fog_color).unwrap_or_default(),
            fog_distance: self.fog_distance,
            flow: self
                .flow
                .as_deref()
                .and_then(|name| layers.textures.get(name).copied()),
        }
    }
}

/// How fast a block plays its textures' animations, see [`AppearanceEntry::animation`]: 1 is
/// the texture's own speed, 0 stays on its first frame, a negative one plays it backwards; at
/// most [`MAX_ANIMATION_SPEED`] either way.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockAnimation {
    /// In the states no entry of `states` names.
    #[serde(default = "own_speed")]
    pub speed: f64,
    /// The first entry whose condition a state meets gives its speed.
    #[serde(default)]
    pub states: Vec<AnimatedStates>,
}

/// The speed in the states `when` names (as a permutation's condition: property to value, or
/// to a list of values).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatedStates {
    pub when: BTreeMap<String, Condition>,
    pub speed: f64,
}

/// In which states a block's textures glow, see [`AppearanceEntry::glow`].
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockGlow {
    /// In the states no entry of `states` names.
    #[serde(default = "glows")]
    pub on: bool,
    /// The first entry whose condition a state meets decides.
    #[serde(default)]
    pub states: Vec<GlowingStates>,
}

/// Whether the states `when` names glow.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlowingStates {
    pub when: BTreeMap<String, Condition>,
    pub on: bool,
}

fn glows() -> bool {
    true
}

/// Whether the state whose values are `values` meets the condition `when`.
fn meets(when: &BTreeMap<String, Condition>, values: &BTreeMap<&str, &str>) -> bool {
    when.iter().all(|(property, Condition(accepted))| {
        values
            .get(property.as_str())
            .is_some_and(|value| accepted.iter().any(|one| one == value))
    })
}

// Compared as the files wrote them; a NaN is refused before anything compares it.
impl Eq for BlockAnimation {}
impl Eq for AnimatedStates {}

fn own_speed() -> f64 {
    1.0
}

/// Thousandths of a texture's own speed: how two speeds are told apart.
const OWN_SPEED: i32 = 1000;

impl BlockAnimation {
    /// The speed in the state whose values are `values`, in thousandths.
    fn speed_in(&self, values: &BTreeMap<&str, &str>) -> i32 {
        let state = self.states.iter().find(|state| meets(&state.when, values));
        thousandths(state.map_or(self.speed, |state| state.speed))
    }

    /// Every speed written, in thousandths.
    fn speeds(&self) -> impl Iterator<Item = i32> {
        self.states
            .iter()
            .map(|states| states.speed)
            .chain([self.speed])
            .map(thousandths)
    }
}

impl BlockGlow {
    /// Whether the state whose values are `values` glows.
    fn on_in(&self, values: &BTreeMap<&str, &str>) -> bool {
        let state = self.states.iter().find(|state| meets(&state.when, values));
        state.map_or(self.on, |state| state.on)
    }

    /// Whether some state may not glow.
    fn goes_off(&self) -> bool {
        !self.on || self.states.iter().any(|state| !state.on)
    }
}

/// `speed` in thousandths (checked: within [`MAX_ANIMATION_SPEED`]).
fn thousandths(speed: f64) -> i32 {
    (speed * f64::from(OWN_SPEED)).round() as i32
}

/// A layer number of its own for a texture played at another speed than its own, or drawn
/// without its glow: the texture's images are not stored twice, the client only plays them
/// apart.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Replay {
    /// The texture's layer.
    pub layer: u16,
    /// In thousandths of the texture's own speed; 0 stays on the first frame.
    pub speed: i32,
    /// Whether the texture's glow is drawn (`true` for one without).
    pub glows: bool,
}

/// The glow of a texture ([`GLOW_SUFFIX`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GlowTexture {
    /// The glow's own image, `ns:<name>_glow`.
    pub texture: String,
    pub glow: Glow,
    /// Its own animation, over a still texture.
    pub animation: Option<TextureAnimation>,
}

/// `parts: (base: .., middle: .., tip: ..)`, see [`AppearanceEntry::parts`]: each the
/// textures of one part, as `textures` writes them.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parts {
    pub base: Textures,
    pub middle: Textures,
    pub tip: Textures,
}

impl Parts {
    /// `(name, textures)` of the three parts, in the order of the shapes' parts (base, middle,
    /// tip).
    fn all(&self) -> [(&'static str, &Textures); 3] {
        [
            ("base", &self.base),
            ("middle", &self.middle),
            ("tip", &self.tip),
        ]
    }

    fn all_mut(&mut self) -> [&mut Textures; 3] {
        [&mut self.base, &mut self.middle, &mut self.tip]
    }
}

impl AppearanceEntry {
    /// Every texture set its looks and its moving parts are drawn from.
    fn all_textures(&self) -> impl Iterator<Item = &Textures> {
        let moving = self.moving.iter().flat_map(MovingPart::written);
        self.drawings()
            .flat_map(Drawing::all_textures)
            .chain(moving)
    }

    /// The name of every texture it draws alone (an overlay is composed over its base): its
    /// faces' and its fluid's flow.
    fn played_textures(&self) -> impl Iterator<Item = &str> {
        let flow = self.fluid.iter().filter_map(|fluid| fluid.flow.as_deref());
        self.all_textures()
            .flat_map(Textures::slots)
            .map(|(_, name, _)| name)
            .chain(flow)
    }
}

/// `overlay: (texture: .., faces: [..])`, see [`AppearanceEntry::overlay`].
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub texture: String,
    pub faces: Vec<FaceName>,
}

/// One overlaid layer of the texture array: `overlay` drawn over `base`, both texture names.
/// The client composes it once at load (the overlay's coverage kept in the alpha channel), so
/// an overlaid face still needs a single layer per vertex and the vertex layout is unchanged.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct OverlaidLayer {
    pub base: String,
    pub overlay: String,
}

/// Which texture goes on which face. Compass names follow Minecraft: north is -Z, south +Z,
/// east +X, west -X, up +Y, down -Y. They name the block's default orientation, which is its
/// local frame (ADR 0034: front -Z, right +X), so `front`, `back`, `right` and `left` may be
/// written for `north`, `south`, `east` and `west` (step B3-5c); every state shows them turned
/// as its shapes are (`oriented`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Textures {
    /// `all("base")`: the same texture on the six faces.
    All(String),
    /// `top_bottom_side(top: .., bottom: .., side: ..)`: logs, blocks with a distinct top.
    TopBottomSide {
        top: String,
        bottom: String,
        side: String,
    },
    /// `faces(north: .., south: .., east: .., west: .., up: .., down: ..)`, or with `front`,
    /// `back`, `right`, `left`.
    Faces {
        #[serde(alias = "front")]
        north: String,
        #[serde(alias = "back")]
        south: String,
        #[serde(alias = "right")]
        east: String,
        #[serde(alias = "left")]
        west: String,
        up: String,
        down: String,
    },
}

/// `tint: (faces: [up], color: "#9aa82e")`: the faces multiplied by `color`, the block's
/// default tint until biome tint replaces it (ADR 0019).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tint {
    pub faces: Vec<FaceName>,
    /// sRGB `#rrggbb`, lowercase.
    pub color: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceName {
    #[serde(alias = "front")]
    North,
    #[serde(alias = "back")]
    South,
    #[serde(alias = "right")]
    East,
    #[serde(alias = "left")]
    West,
    Up,
    Down,
}

impl FaceName {
    pub fn face(self) -> Face {
        match self {
            Self::North => Face::NegZ,
            Self::South => Face::PosZ,
            Self::East => Face::PosX,
            Self::West => Face::NegX,
            Self::Up => Face::PosY,
            Self::Down => Face::NegY,
        }
    }
}

const SIDES: [Face; 4] = [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ];
const ALL_FACES: [Face; 6] = [
    Face::NegX,
    Face::PosX,
    Face::NegY,
    Face::PosY,
    Face::NegZ,
    Face::PosZ,
];

impl Textures {
    /// Every name prefixed with `pack:`, once the file was checked against its pack's textures:
    /// layers are named by pack, as blocks are (ADR 0039 amendment), so two packs may both
    /// ship `base.png`.
    fn qualify(&mut self, pack: &str) {
        let names: Vec<&mut String> = match self {
            Self::All(name) => vec![name],
            Self::TopBottomSide { top, bottom, side } => vec![top, bottom, side],
            Self::Faces {
                north,
                south,
                east,
                west,
                up,
                down,
            } => vec![north, south, east, west, up, down],
        };
        for name in names {
            *name = format!("{pack}:{name}");
        }
    }

    /// `(field path, texture name, faces it covers)`, one entry per name written in the file.
    fn slots(&self) -> Vec<(&'static str, &str, &'static [Face])> {
        match self {
            Self::All(name) => vec![("textures", name, &ALL_FACES)],
            Self::TopBottomSide { top, bottom, side } => vec![
                ("textures.top", top, &[Face::PosY]),
                ("textures.bottom", bottom, &[Face::NegY]),
                ("textures.side", side, &SIDES),
            ],
            Self::Faces {
                north,
                south,
                east,
                west,
                up,
                down,
            } => vec![
                ("textures.north", north, &[Face::NegZ]),
                ("textures.south", south, &[Face::PosZ]),
                ("textures.east", east, &[Face::PosX]),
                ("textures.west", west, &[Face::NegX]),
                ("textures.up", up, &[Face::PosY]),
                ("textures.down", down, &[Face::NegY]),
            ],
        }
    }

    /// The texture name written for `face`.
    fn texture_of(&self, face: Face) -> &str {
        self.slots()
            .into_iter()
            .find(|(_, _, faces)| faces.contains(&face))
            .map_or("", |(_, name, _)| name)
    }
}

/// The appearance of every block of a registry, ready for the client.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedAppearances {
    /// Texture names in layer order, starting at layer 1: layer 0 is the engine's missing
    /// texture ([`game_voxel::MISSING_TEXTURE_LAYER`]). Only textures some block uses, sorted
    /// by name, so the same pack always gives the same layers.
    pub textures: Vec<String>,
    /// The overlaid layers, after the textures (layer `textures.len() + 1` onwards), sorted.
    pub overlaid: Vec<OverlaidLayer>,
    /// The textures played at another speed, after the overlaid layers, sorted.
    pub replays: Vec<Replay>,
    /// The textures with tiles, whose numbers follow the replays', sorted by layer.
    pub tiled: Vec<TiledTexture>,
    /// Indexed by `BlockId`, like the registry it was resolved against.
    pub blocks: BlockAppearances,
}

/// Parses, validates and resolves the engine pack's appearance files against `registry`. No
/// I/O: the caller reads the disk, as for [`load_engine_pack`](crate::load_engine_pack).
///
/// - `pack_dir` is only used in messages (`content/mossholm`).
/// - `appearance_files`: `(file name, contents)` of `assets/blocks/`, listed like `blocks/`
///   (every entry but dotfiles, a subfolder as `name/`, sorted).
/// - `texture_files`: the file names in `assets/textures/blocks/`, listed the same way (none is
///   animated: a pack with `.mossmeta` files is loaded by [`load_appearances`]). Their
///   pixels are the client's business (size checks, mipmaps); here they are only names.
///
/// Every block but `mossholm:air` needs an appearance, except a world's placeholders (flag
/// `UNKNOWN`, a block no pack defines anymore, ADR 0009), which get the missing texture and
/// may not have one. All errors are reported at once, each
/// naming its file, with the line of the offending value for unknown names. The strict check
/// of a pack against its own blocks; a client resolving the server's registry uses
/// [`parse_engine_appearances`] and [`PackAppearances::resolve`] instead.
pub fn load_engine_appearances<S: AsRef<str>>(
    pack_dir: &str,
    registry: &BlockRegistry,
    appearance_files: &[(S, S)],
    texture_files: &[S],
) -> Result<ResolvedAppearances, LoadError> {
    load_appearances(
        &[PackLooks {
            dir: pack_dir,
            id: ENGINE_PACK_ID,
            appearance_files,
            texture_files,
            texture_meta_files: &[],
            tags: &BTreeMap::new(),
        }],
        registry,
    )
}

/// One pack's look files as the caller read them (ADR 0039 amendment): its folder as shown in
/// messages, its id (the namespace of its appearance files and textures), the files of its
/// `assets/blocks/` and the file names of its `assets/textures/blocks/`, each listed like
/// `blocks/` (every entry but dotfiles, a subfolder as `name/`, sorted). A pack without these
/// folders passes empty lists.
#[derive(Clone, Copy, Debug)]
pub struct PackLooks<'a, S> {
    pub dir: &'a str,
    pub id: &'a str,
    pub appearance_files: &'a [(S, S)],
    /// The `.mossmeta` files among them may be left in: they are read from
    /// `texture_meta_files`.
    pub texture_files: &'a [S],
    /// The `.mossmeta` files of the same folder, `(file name, contents)`.
    pub texture_meta_files: &'a [(S, S)],
    /// The block tags of the packs loaded with it ([`crate::block_tags`]), which a block's
    /// `connect` may name. From the packs' files and not from the registry: a server's holds only
    /// the tags its rules read.
    pub tags: &'a BTreeMap<String, BlockTag>,
}

/// [`load_engine_appearances`] over a set of packs: each pack's file `assets/blocks/x.ron` draws
/// `<its id>:x` with its own pack's textures, named `<its id>:<stem>` in the layers; every
/// block of `registry` but air and placeholders needs a file in one of them, and the layer cap
/// counts the layers of all the packs together.
pub fn load_appearances<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
    registry: &BlockRegistry,
) -> Result<ResolvedAppearances, LoadError> {
    let mut errors = Vec::new();
    let (entries, files_of, textures) = read_packs(packs, Some(registry), &mut errors);
    let known = textures.split();
    // Each missing file once, however many states its type has.
    let mut reported = BTreeSet::new();
    for (id, _, flags, _) in registry.iter().skip(1) {
        // A placeholder has no file: it is drawn with the missing texture. A block with states
        // has one file for all of them, named after its type (step B1-9).
        let name = file_name_of(registry, id);
        if !files_of.contains(name) && !flags.contains(BlockFlags::UNKNOWN) && reported.insert(name)
        {
            // Where the file was looked for: its namespace's pack.
            let namespace = name
                .split_once(':')
                .map_or(name, |(namespace, _)| namespace);
            let dir = packs
                .iter()
                .find(|pack| pack.id == namespace)
                .map_or(namespace, |pack| pack.dir);
            errors.push(ContentError::MissingEntry {
                at: format!("{dir}/assets/blocks"),
                name: name.to_owned(),
            });
        }
    }
    let used = used_layers(&layer_folders(packs), &entries, &known, &mut errors);
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let pack = PackAppearances::build(&used, &entries, &known, packs);
    let looks: Vec<Option<Drawn>> = registry
        .ids()
        .map(|id| pack.look_of(registry, id))
        .collect();
    let blocks: Vec<BlockAppearance> = registry
        .ids()
        .zip(&looks)
        .map(|(id, look)| {
            look.as_ref().map_or(BlockAppearance::MISSING, |look| {
                oriented(registry, id, look.whole)
            })
        })
        .collect();
    let variants = registry
        .ids()
        .zip(&looks)
        .map(|(id, look)| {
            look.as_ref()
                .and_then(|look| part_variants(registry, id, look))
        })
        .collect();
    let lying = registry
        .ids()
        .zip(&blocks)
        .map(|(id, own)| lying_looks(registry, id, *own))
        .collect();
    let fluids = pack.fluid_looks(registry);
    let (tiled, joins) = pack.joins(registry);
    let offsets = pack.offsets(registry);
    let translucent = pack.translucent(registry);
    let moving = pack.moving(registry);
    if moving.is_crowded() {
        return Err(LoadError::Invalid(vec![ContentError::OutOfRange {
            at: "moving".to_owned(),
            expected: "at most 4096 different moving boxes and 1024 different ways to hold them \
                       in all the packs, each counted once for each way its block is turned",
        }]));
    }
    Ok(ResolvedAppearances {
        textures: pack.textures,
        overlaid: pack.overlaid,
        replays: pack.replays,
        tiled: pack.tiled,
        blocks: BlockAppearances::new(blocks)
            .with_variants(variants)
            .with_lying(lying)
            .with_fluids(fluids)
            .with_translucent(translucent)
            .with_joins(tiled, joins)
            .with_offsets(offsets)
            .with_turns(fine_turns(registry))
            .with_moving(moving),
    })
}

/// The engine pack's appearances, checked on their own and turned into texture layers, before
/// any registry (step N8-5, ADR 0012 amendment of 2026-12-12, decision D11): a networked
/// client reads them at start-up, builds its texture array from [`textures`](Self::textures),
/// and gives each block of the registry the server sends its appearance by name
/// ([`resolve`](Self::resolve)). A block the client has no file for still plays with the
/// server's flags; a file no block of that registry names is ignored.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackAppearances {
    /// Texture names in layer order, starting at layer 1 (layer 0 is the missing texture):
    /// every texture an appearance file uses, sorted by name.
    pub textures: Vec<String>,
    /// The overlaid layers, after the textures (layer `textures.len() + 1` onwards), sorted:
    /// the client composes each from its two textures.
    pub overlaid: Vec<OverlaidLayer>,
    /// The textures played at another speed than their own or without their glow, after the
    /// overlaid layers, sorted.
    pub replays: Vec<Replay>,
    /// The textures with tiles among [`textures`](Self::textures), sorted by layer: each image
    /// is then a vertical strip of tiles.
    pub tiled: Vec<TiledTexture>,
    /// The animated textures among [`textures`](Self::textures): each image is then a vertical
    /// strip of frames.
    pub animations: BTreeMap<String, TextureAnimation>,
    /// The glows of the [`textures`](Self::textures), by the texture's name.
    pub glows: BTreeMap<String, GlowTexture>,
    /// The layers of the [`textures`](Self::textures) a translucent block or fluid draws: their
    /// alpha is how opaque a texel is, not where the texture has holes.
    pub blended: BTreeSet<u16>,
    /// Each file's appearance, by block name (`ns:block`).
    by_name: BTreeMap<String, Look>,
    /// The block tags the looks' `connect` names, with their members ([`PackLooks::tags`]).
    tags: BTreeMap<String, BlockTag>,
}

/// A file's appearance as mesher data.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Look {
    /// In the states no entry of `states` names.
    own: Drawn,
    /// The looks of its file's `states`: the first whose condition a state meets.
    states: Vec<(BTreeMap<String, Condition>, Drawn)>,
    /// How fast its textures play, by state.
    animation: Option<BlockAnimation>,
    /// In which states they glow.
    glow: Option<BlockGlow>,
    /// Who it joins: its file's `connect`, or its own kind when a texture of it has tiles.
    connect: Option<Connect>,
    /// Where it stands in its cell.
    offset: Option<Offset>,
    moving: Vec<moving::Part>,
    /// Whether its shape is drawn beside its moving parts.
    body: bool,
}

/// One look: the whole block's, and its parts' when it has `parts`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Drawn {
    whole: BlockAppearance,
    /// Base, middle and tip.
    parts: Option<[BlockAppearance; 3]>,
    fluid: Option<FluidLook>,
    translucent: bool,
}

impl Look {
    fn all(&self) -> impl Iterator<Item = Drawn> {
        std::iter::once(self.own).chain(self.states.iter().map(|&(_, drawn)| drawn))
    }

    /// The layers it draws blended, its moving parts' with it.
    fn blended(&self) -> BTreeSet<u16> {
        let looks: Vec<Drawn> = self.all().collect();
        let moving = self.moving.iter().flat_map(|part| part.blended(&looks));
        let still = looks.iter().flat_map(|look| look.blended());
        still.chain(moving).collect()
    }

    /// The look in the state whose values are `values`.
    fn of(&self, values: &BTreeMap<&str, &str>) -> Drawn {
        self.states
            .iter()
            .find(|(when, _)| meets(when, values))
            .map_or(self.own, |&(_, drawn)| drawn)
    }
}

impl Drawn {
    /// The layers it draws blended: a translucent block's, a translucent fluid's still faces and
    /// its flow, none for any other look.
    fn blended(self) -> impl Iterator<Item = u16> {
        let fluid = self.fluid.filter(|fluid| fluid.translucent);
        let blends = self.translucent || fluid.is_some();
        let looks = std::iter::once(self.whole).chain(self.parts.into_iter().flatten());
        looks
            .filter(move |_| blends)
            .flat_map(|look| look.faces.map(|face| face.layer))
            .chain(fluid.and_then(|fluid| fluid.flow))
    }

    /// The look with every layer replaced by the number `replayed` gives for it, if any.
    fn replayed(mut self, replayed: impl Fn(u16) -> Option<u16>) -> Self {
        let flow = self.fluid.as_mut().and_then(|fluid| fluid.flow.as_mut());
        let parts = self.parts.iter_mut().flatten();
        let faces = std::iter::once(&mut self.whole)
            .chain(parts)
            .flat_map(|appearance| &mut appearance.faces)
            .map(|face| &mut face.layer);
        for layer in faces.chain(flow) {
            if let Some(number) = replayed(*layer) {
                *layer = number;
            }
        }
        self
    }
}

/// What of a wanted `speed` and `glows` changes a texture, `animated` or not and with its
/// `glow` if it has one: `None` when it plays its own way.
fn replay_of(
    animated: bool,
    glow: Option<&GlowTexture>,
    speed: i32,
    glows: bool,
) -> Option<(i32, bool)> {
    let glows = glows || glow.is_none();
    let plays = animated || glows && glow.is_some_and(|glow| glow.animation.is_some());
    let speed = if plays { speed } else { OWN_SPEED };
    ((speed, glows) != (OWN_SPEED, true)).then_some((speed, glows))
}

/// A registry's appearances resolved tolerantly ([`PackAppearances::resolve`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TolerantAppearances {
    /// Indexed by `BlockId`, like the registry.
    pub blocks: BlockAppearances,
    /// The blocks drawn with the missing texture for want of a local file (placeholders and
    /// air excluded), in id order: the client logs each once.
    pub missing: Vec<String>,
}

impl PackAppearances {
    fn build<S>(
        used: &UsedLayers<'_>,
        entries: &BTreeMap<String, AppearanceEntry>,
        known: &PackTextures,
        packs: &[PackLooks<'_, S>],
    ) -> Self {
        let tilings = &known.tilings;
        // At most `MAX_LAYER_NUMBERS` in all (checked by `used_layers`): each fits in u16.
        let number = |i: usize| u16::try_from(i + 1).unwrap_or(u16::MAX);
        let layers = Layers {
            textures: used
                .textures
                .iter()
                .enumerate()
                .map(|(i, &name)| (name, number(i)))
                .collect(),
            overlaid: used
                .overlaid
                .iter()
                .enumerate()
                .map(|(i, &pair)| (pair, number(used.textures.len() + i)))
                .collect(),
        };
        let layer_of = |name: &str| layers.textures.get(name).copied().unwrap_or_default();
        let replays: Vec<Replay> = used
            .replays
            .iter()
            .map(|&(name, speed, glows)| Replay {
                layer: layer_of(name),
                speed,
                glows,
            })
            .collect();
        let first_replay = used.textures.len() + used.overlaid.len();
        let mut next = first_replay + replays.len();
        let tiled: Vec<TiledTexture> = used
            .textures
            .iter()
            .filter_map(|&name| Some((name, tilings.get(name)?)))
            .map(|(name, tiling)| TiledTexture {
                layer: layer_of(name),
                first: tiling.method().map(|method| {
                    let first = number(next);
                    next += usize::from(method.tiles());
                    first
                }),
                tiling: tiling.clone(),
            })
            .collect();
        let connect_of = |entry: &AppearanceEntry| {
            entry.connect.clone().or_else(|| {
                let tiled = entry
                    .played_textures()
                    .any(|name| tilings.get(name).is_some_and(|t| t.method().is_some()));
                let translucent = entry.drawings().any(|look| look.translucent);
                // Nothing would close a state seen whole beside one seen through.
                let some_only = translucent && !entry.drawings().all(|look| look.translucent);
                (tiled || translucent).then(|| Connect {
                    with: if some_only {
                        ConnectWith::SameState
                    } else {
                        ConnectWith::SameBlock
                    },
                    inner_faces: !translucent,
                    ..Connect::default()
                })
            })
        };
        let by_name: BTreeMap<String, Look> = entries
            .iter()
            .map(|(name, entry)| {
                let fluid = entry.fluid.as_ref().map(|fluid| fluid.look(&layers));
                let drawn = |look: Drawing<'_>| Drawn {
                    whole: resolve(look, look.textures, &layers),
                    parts: look.extras.parts.map(|parts| {
                        parts
                            .all()
                            .map(|(_, textures)| resolve(look, textures, &layers))
                    }),
                    fluid,
                    translucent: look.translucent,
                };
                let states = entry.states.iter();
                let look = Look {
                    own: drawn(entry.drawing()),
                    states: states
                        .map(|states| (states.when.clone(), drawn(entry.drawing_of(states))))
                        .collect(),
                    animation: entry.animation.clone(),
                    glow: entry.glow.clone(),
                    connect: connect_of(entry),
                    offset: entry.offset.map(OffsetEntry::offset),
                    moving: moving::parts(entry, &layers),
                    body: entry.body,
                };
                (name.clone(), look)
            })
            .collect();
        let connects = by_name.values().filter_map(|look| look.connect.as_ref());
        let named = connects.filter_map(|connect| match &connect.with {
            ConnectWith::Tag(tag) => Some(tag),
            _ => None,
        });
        let tags = named
            .filter_map(|tag| packs.iter().find_map(|pack| pack.tags.get_key_value(tag)))
            .map(|(id, tag)| (id.clone(), tag.clone()))
            .collect();
        Self {
            blended: by_name.values().flat_map(Look::blended).collect(),
            textures: used.textures.iter().map(|&name| name.to_owned()).collect(),
            overlaid: used
                .overlaid
                .iter()
                .map(|&(base, overlay)| OverlaidLayer {
                    base: base.to_owned(),
                    overlay: overlay.to_owned(),
                })
                .collect(),
            by_name,
            tags,
            animations: used
                .textures
                .iter()
                .filter_map(|&name| Some((name.to_owned(), known.animations.get(name)?.clone())))
                .collect(),
            glows: used
                .textures
                .iter()
                .filter_map(|&name| Some((name.to_owned(), known.glows.get(name)?.clone())))
                .collect(),
            replays,
            tiled,
        }
    }

    /// The tiles of each layer number and who each state joins, for
    /// [`BlockAppearances::with_joins`]; the states of a type share theirs.
    fn joins(&self, registry: &BlockRegistry) -> (Vec<Option<Tiled>>, Vec<Option<Arc<Joins>>>) {
        let mut tiled = Vec::new();
        for texture in &self.tiled {
            if let (Some(first), Some(method)) = (texture.first, texture.tiling.method()) {
                tiled.resize(usize::from(texture.layer) + 1, None);
                if let Some(slot) = tiled.last_mut() {
                    *slot = Some(Tiled { first, method });
                }
            }
        }
        let mut of_type: BTreeMap<&str, Arc<Joins>> = BTreeMap::new();
        let joins = registry
            .ids()
            .map(|id| {
                let name = file_name_of(registry, id);
                let connect = self.by_name.get(name)?.connect.as_ref()?;
                if connect.with == ConnectWith::SameState {
                    return Some(Arc::new(connect.joins(registry, &self.tags, id)));
                }
                Some(Arc::clone(of_type.entry(name).or_insert_with(|| {
                    Arc::new(connect.joins(registry, &self.tags, id))
                })))
            })
            .collect();
        (tiled, joins)
    }

    /// How each state's look stands in its cell, from its block's file; none for a state that
    /// must stay in its place ([`takes_offset`]).
    fn offsets(&self, registry: &BlockRegistry) -> Vec<Option<Offset>> {
        registry
            .ids()
            .map(|id| {
                let offset = self.by_name.get(file_name_of(registry, id))?.offset?;
                takes_offset(registry, id, offset).then_some(offset)
            })
            .collect()
    }

    /// Which states are drawn blended, from their block's file; never one that
    /// [must not](takes_translucent), whatever its file says.
    fn translucent(&self, registry: &BlockRegistry) -> Vec<bool> {
        let drawn = |id| {
            self.look_of(registry, id)
                .is_some_and(|look| look.translucent)
        };
        registry
            .ids()
            .map(|id| takes_translucent(registry, id) && drawn(id))
            .collect()
    }

    /// Each state's fluid look, from its block's file; none for a block that is no fluid.
    fn fluid_looks(&self, registry: &BlockRegistry) -> Vec<Option<FluidLook>> {
        registry
            .ids()
            .map(|id| {
                registry.fluid(id)?;
                self.look_of(registry, id)?.fluid
            })
            .collect()
    }

    /// The look of state `id` from its block's file, before its orientation.
    fn look_of(&self, registry: &BlockRegistry, id: BlockId) -> Option<Drawn> {
        let look = self.by_name.get(file_name_of(registry, id))?;
        if look.states.is_empty() && look.animation.is_none() && look.glow.is_none() {
            return Some(look.own);
        }
        let values = state_values(registry, id);
        Some(self.played(look, look.of(&values), &values))
    }

    /// `drawn`, of the block whose look is `look`, with its textures played and glowing as they
    /// are in the state whose values are `values`.
    fn played(&self, look: &Look, drawn: Drawn, values: &BTreeMap<&str, &str>) -> Drawn {
        let animation = look.animation.as_ref();
        let speed = animation.map_or(OWN_SPEED, |animation| animation.speed_in(values));
        let glows = look.glow.as_ref().is_none_or(|glow| glow.on_in(values));
        drawn.replayed(|layer| self.replayed(layer, speed, glows))
    }

    /// The number of the texture on `layer` played at `speed`, with its glow or not; `None`
    /// where that is its layer's own way, or no texture's (an overlaid layer).
    fn replayed(&self, layer: u16, speed: i32, glows: bool) -> Option<u16> {
        let name = self.textures.get(usize::from(layer).checked_sub(1)?)?;
        let (speed, glows) = replay_of(
            self.animations.contains_key(name),
            self.glows.get(name),
            speed,
            glows,
        )?;
        let replay = Replay {
            layer,
            speed,
            glows,
        };
        // Sorted by name, as the layers are.
        let at = self.replays.binary_search(&replay).ok()?;
        u16::try_from(self.textures.len() + self.overlaid.len() + at + 1).ok()
    }

    /// Every block of `registry` gets the appearance of the file of its name. A block without
    /// one is drawn with the missing texture tinted by its map colour (it keeps the registry's
    /// flags: prediction and culling never depend on local files), a world's placeholder
    /// (`UNKNOWN`) and air with the plain missing texture; files for blocks the registry does
    /// not have are ignored.
    pub fn resolve(&self, registry: &BlockRegistry) -> TolerantAppearances {
        let mut missing = Vec::new();
        let variants = registry
            .ids()
            .map(|id| {
                self.look_of(registry, id)
                    .and_then(|look| part_variants(registry, id, &look))
            })
            .collect();
        let blocks: Vec<BlockAppearance> = registry
            .iter()
            .map(|(id, _, flags, color)| {
                let file = file_name_of(registry, id);
                match self.look_of(registry, id) {
                    Some(look) => oriented(registry, id, look.whole),
                    None if id == BlockId::AIR || flags.contains(BlockFlags::UNKNOWN) => {
                        BlockAppearance::MISSING
                    }
                    None => {
                        // Each type once, however many states it has.
                        if !missing.iter().any(|name: &String| name == file) {
                            missing.push(file.to_owned());
                        }
                        missing_tinted(color)
                    }
                }
            })
            .collect();
        // A branching block without its file lies as it stands: its missing look.
        let lying = registry
            .ids()
            .zip(&blocks)
            .map(|(id, own)| lying_looks(registry, id, *own))
            .collect();
        let (tiled, joins) = self.joins(registry);
        TolerantAppearances {
            blocks: BlockAppearances::new(blocks)
                .with_variants(variants)
                .with_lying(lying)
                .with_fluids(self.fluid_looks(registry))
                .with_translucent(self.translucent(registry))
                .with_joins(tiled, joins)
                .with_offsets(self.offsets(registry))
                .with_turns(fine_turns(registry))
                .with_moving(self.moving(registry)),
            missing,
        }
    }
}

/// The name of the appearance file that draws `id`: its block type's (one file for every state
/// of a block, step B1-9), else its own (an untyped registry, a placeholder).
fn file_name_of(registry: &BlockRegistry, id: BlockId) -> &str {
    registry
        .block_type(id)
        .and_then(|block| registry.type_name(block))
        .or_else(|| registry.name(id))
        .unwrap_or_default()
}

/// `base` (a file's appearance, drawn as the block's default orientation, `facing=north` and
/// `axis=y`) turned to the orientation of state `id` with the turn its shapes take (step
/// B3-5c, ADR 0034 decision 4: a texture never turns without its shape, the audit's T1):
/// each world face shows the face of `base` the state's turn brings there (`half=top` swaps
/// the top and the bottom), its image turned by the quarter turns that keep it on the
/// rotation (`facing`, `axis`): a lying log's side grain follows its axis, a block's front
/// goes where it faces, the top of a turned block turns with it. A flip turns no image (an image
/// cannot be mirrored): an upside-down block's sides stay upright, as Minecraft's `uvlock`.
fn oriented(registry: &BlockRegistry, id: BlockId, base: BlockAppearance) -> BlockAppearance {
    let values = state_values(registry, id);
    base.turned(
        crate::blocks::turn_of(&values),
        crate::blocks::orientation_of(&values),
    )
}

/// The sixteenths of a turn each state's look makes past the quarter turns of its shapes
/// (`rotation`), whatever its file says: 0 where the look must stay as they are
/// ([`Offset::suits`]: a server's block may be anything).
fn fine_turns(registry: &BlockRegistry) -> Vec<i8> {
    registry
        .ids()
        .map(|id| {
            if Offset::suits(registry, id) {
                crate::blocks::fine_turn_of(&state_values(registry, id))
            } else {
                0
            }
        })
        .collect()
}

/// Whether the look of `id` may have an `offset`: one that also turns finely has none, since the
/// client draws a look away from its place one way or the other. The parts of a block of several
/// cells (ADR 0056) move together or not at all: those of one column, by an offset for the column.
fn takes_offset(registry: &BlockRegistry, id: BlockId, offset: Offset) -> bool {
    let whole = registry
        .block_type(id)
        .and_then(|block| registry.type_multi_cell(block))
        .is_none_or(|parts| {
            let above = |&[x, _, z]: &[i8; 3]| x == 0 && z == 0;
            offset.column && parts.cells.iter().all(above)
        });
    whole && Offset::suits(registry, id) && !state_values(registry, id).contains_key("rotation")
}

/// Whether the look of `id` may be `translucent`: what hides its neighbours' faces would show the
/// hole behind it, one with holes says so with its `render`, and a fluid has a look of its own.
fn takes_translucent(registry: &BlockRegistry, id: BlockId) -> bool {
    let otherwise = [BlockFlags::OPAQUE, BlockFlags::CUTOUT, BlockFlags::LIQUID];
    !otherwise.into_iter().any(|flag| registry.is(id, flag)) && registry.occluded_faces(id) == 0
}

/// The looks of branching state `id` lying along x and along z (forests stage B3, ADR 0022
/// amendment of 2026-12-21): its own look turned as a block's `axis` turns it (`axis=x`,
/// `axis=z`), so the mesher draws each box of a branch with its look along the box's long
/// axis. `None` for any other state.
fn lying_looks(
    registry: &BlockRegistry,
    id: BlockId,
    own: BlockAppearance,
) -> Option<Box<LyingAppearances>> {
    registry.branch(id)?;
    Some(Box::new([
        own.turned(CellTurn::UP_TO_X, CellTurn::UP_TO_X),
        own.turned(CellTurn::UP_TO_Z, CellTurn::UP_TO_Z),
    ]))
}

/// The look of each connected variant of state `id` when its file has `parts` and its block is
/// a tapered stack (it connects vertically): each variant's part ([`tapered_part`], the rule
/// its shapes follow) turned as the state's own look is, and a hanging one's side images half a
/// turn more (parts are painted standing, tip up, as their boxes are). `None` otherwise: a
/// server's registry may lack the tapered block a local file draws, which then keeps its whole
/// look.
///
/// [`tapered_part`]: crate::blocks::tapered_part
fn part_variants(
    registry: &BlockRegistry,
    id: BlockId,
    look: &Drawn,
) -> Option<Box<VariantAppearances>> {
    let parts = look.parts?;
    let block = registry.block_type(id)?;
    if !registry.type_connects_vertically(block) {
        return None;
    }
    let flipped = crate::blocks::is_flipped(&state_values(registry, id));
    let turned = parts.map(|part| {
        let mut turned = oriented(registry, id, part);
        if flipped {
            // A hanging tapered stack's side images turn half a turn with it, so the tip painted
            // pointing up points down: unlike other flipped blocks (`oriented`, `uvlock`),
            // a part's image belongs to its shape. Half a turn, never a mirror.
            for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
                if let Some(slot) = turned.faces.get_mut(face as usize) {
                    slot.flags = slot
                        .flags
                        .with_quarter_turns(slot.flags.quarter_turns() + 2);
                }
            }
        }
        turned
    });
    let variants: [BlockAppearance; CONNECTION_VARIANTS] = std::array::from_fn(|mask| {
        turned
            .get(crate::blocks::tapered_part(mask, flipped))
            .copied()
            .unwrap_or(look.whole)
    });
    Some(Box::new(variants))
}

/// The property values of state `id` by name (none for an untyped block).
fn state_values(registry: &BlockRegistry, id: BlockId) -> BTreeMap<&str, &str> {
    registry
        .block_type(id)
        .map(|block| {
            registry
                .properties(block)
                .iter()
                .filter_map(|property| {
                    let value = registry
                        .property_id(block, &property.name)
                        .and_then(|property| registry.value_name(id, property))?;
                    Some((property.name.as_str(), value))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The missing texture on every face, tinted by `color` (a block's map colour), so a block
/// the client has no file for is still told apart from its neighbours.
fn missing_tinted(color: [u8; 3]) -> BlockAppearance {
    let mut appearance = BlockAppearance::MISSING;
    for face in &mut appearance.faces {
        face.flags = face.flags.union(FaceFlags::TINTED);
    }
    appearance.tint = color;
    appearance
}

/// Parses and checks the engine pack's appearance files on their own (names, textures,
/// tints, rotations, the layer cap), for [`PackAppearances::resolve`]. Same arguments and
/// errors as [`load_engine_appearances`], without the checks against a registry.
pub fn parse_engine_appearances<S: AsRef<str>>(
    pack_dir: &str,
    appearance_files: &[(S, S)],
    texture_files: &[S],
) -> Result<PackAppearances, LoadError> {
    parse_appearances(&[PackLooks {
        dir: pack_dir,
        id: ENGINE_PACK_ID,
        appearance_files,
        texture_files,
        texture_meta_files: &[],
        tags: &BTreeMap::new(),
    }])
}

/// [`parse_engine_appearances`] over a set of packs, as [`load_appearances`] reads them.
pub fn parse_appearances<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
) -> Result<PackAppearances, LoadError> {
    let mut errors = Vec::new();
    let (entries, _, textures) = read_packs(packs, None, &mut errors);
    let known = textures.split();
    let used = used_layers(&layer_folders(packs), &entries, &known, &mut errors);
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    Ok(PackAppearances::build(&used, &entries, &known, packs))
}

/// A pack's textures, or every pack's: the names an appearance may use.
#[derive(Default)]
struct TextureSet {
    /// Each with what its `.mossmeta` says (nothing without one).
    names: BTreeMap<String, TextureMeta>,
    /// The glows, by the name of the texture they are over.
    glows: BTreeMap<String, GlowTexture>,
}

/// The same, sorted out for the layers.
#[derive(Default)]
struct PackTextures {
    names: BTreeSet<String>,
    animations: BTreeMap<String, TextureAnimation>,
    tilings: BTreeMap<String, Tiling>,
    glows: BTreeMap<String, GlowTexture>,
}

impl TextureSet {
    fn contains(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// Whether it plays, or its glow does.
    fn is_animated(&self, name: &str) -> bool {
        let glow = self.glows.get(name);
        self.names
            .get(name)
            .is_some_and(|meta| meta.animation.is_some())
            || glow.is_some_and(|glow| glow.animation.is_some())
    }

    fn has_tiles(&self, name: &str) -> bool {
        self.names
            .get(name)
            .is_some_and(|meta| meta.tiles.is_some())
    }

    fn glows(&self, name: &str) -> bool {
        self.glows.contains_key(name)
    }

    fn split(self) -> PackTextures {
        let mut split = PackTextures {
            glows: self.glows,
            ..PackTextures::default()
        };
        for (name, meta) in self.names {
            split.names.insert(name.clone());
            if let Some(animation) = meta.animation {
                split.animations.insert(name.clone(), animation);
            }
            if let Some(tiles) = meta.tiles {
                split.tilings.insert(name, tiles);
            }
        }
        split
    }

    /// Takes the `<name>_glow` textures out of the names, each beside the texture it is over.
    fn take_glows(&mut self, shown: impl Fn(&str) -> String, errors: &mut Vec<ContentError>) {
        let glows: Vec<String> = self
            .names
            .keys()
            .filter(|name| name.ends_with(GLOW_SUFFIX))
            .cloned()
            .collect();
        for texture in glows {
            let meta = self.names.remove(&texture).unwrap_or_default();
            let base = texture.strip_suffix(GLOW_SUFFIX).unwrap_or_default();
            let glow = meta.glow.unwrap_or_default();
            let over = self.names.get(base);
            let problem = match over {
                None => Some(("png", "the texture it is the glow of beside it")),
                Some(_) if meta.tiles.is_some() => Some((
                    TEXTURE_META_EXTENSION,
                    "no `tiles`: a glow has those of its texture",
                )),
                Some(over)
                    if meta.animation.is_some()
                        && (over.animation.is_some() || over.tiles.is_some()) =>
                {
                    Some((
                        TEXTURE_META_EXTENSION,
                        "no `animation`: the glow of a texture with frames or tiles follows them",
                    ))
                }
                Some(_) if glow.strength > 100 => {
                    Some((TEXTURE_META_EXTENSION, "a glow's `strength` of 0 to 100"))
                }
                Some(_) => None,
            };
            if let Some((extension, expected)) = problem {
                errors.push(ContentError::OutOfRange {
                    at: shown(&format!("{texture}.{extension}")),
                    expected,
                });
            }
            let base = base.to_owned();
            self.glows.insert(
                base,
                GlowTexture {
                    texture,
                    glow,
                    animation: meta.animation,
                },
            );
        }
        for (name, _) in self.names.iter().filter(|(_, meta)| meta.glow.is_some()) {
            errors.push(ContentError::OutOfRange {
                at: shown(&format!("{name}.{TEXTURE_META_EXTENSION}")),
                expected: "`glow` only beside a `<name>_glow.png`",
            });
        }
    }
}

/// Every pack's entries (their texture names qualified by their pack), the block names that
/// have a file, and every pack's textures, qualified.
fn read_packs<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
    registry: Option<&BlockRegistry>,
    errors: &mut Vec<ContentError>,
) -> (
    BTreeMap<String, AppearanceEntry>,
    BTreeSet<String>,
    TextureSet,
) {
    let (mut entries, mut files_of, mut qualified) =
        (BTreeMap::new(), BTreeSet::new(), TextureSet::default());
    for pack in packs {
        let textures = texture_set(pack, errors);
        let (found, files) = read_entries(
            pack.dir,
            pack.id,
            registry,
            pack.appearance_files,
            &textures,
            pack.tags,
            errors,
        );
        for (name, mut entry) in found {
            entry.qualify(pack.id);
            entries.insert(name, entry);
        }
        let full = |name: String| format!("{}:{name}", pack.id);
        qualified.names.extend(
            textures
                .names
                .into_iter()
                .map(|(name, meta)| (full(name), meta)),
        );
        qualified
            .glows
            .extend(textures.glows.into_iter().map(|(name, glow)| {
                let texture = full(glow.texture);
                (full(name), GlowTexture { texture, ..glow })
            }));
        files_of.extend(files);
    }
    (entries, files_of, qualified)
}

/// The packs' texture folders, as the layer cap's message names them.
fn layer_folders<S>(packs: &[PackLooks<'_, S>]) -> String {
    let folders: Vec<String> = packs
        .iter()
        .map(|pack| format!("{}/assets/textures/blocks", pack.dir))
        .collect();
    folders.join(", ")
}

/// Each appearance file parsed and checked, by block name; with a `registry`, a file naming
/// no block of it (or a placeholder) is an error and skipped. Also the names that have a
/// file, parsed or not (a file that does not parse is reported once, not also as missing).
fn read_entries<S: AsRef<str>>(
    pack_dir: &str,
    pack_id: &str,
    registry: Option<&BlockRegistry>,
    appearance_files: &[(S, S)],
    textures: &TextureSet,
    tags: &BTreeMap<String, BlockTag>,
    errors: &mut Vec<ContentError>,
) -> (BTreeMap<String, AppearanceEntry>, BTreeSet<String>) {
    // implicit_some: the file writes `tint: (..)`, not `tint: Some((..))`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let mut entries = BTreeMap::new();
    let mut files_of = BTreeSet::new();
    for (path, src) in appearance_files {
        let (path, src) = (path.as_ref(), src.as_ref());
        let file = format!("{pack_dir}/assets/blocks/{path}");
        let Some(stem) = file_stem(path, "ron") else {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            continue;
        };
        let name = format!("{pack_id}:{stem}");
        if name == AIR_NAME {
            errors.push(ContentError::OutOfRange {
                at: file,
                expected: "no appearance for `mossholm:air`, which is never drawn",
            });
            continue;
        }
        if let Some(registry) = registry {
            // A world's placeholder for a block no pack defines (ADR 0009) is not a block of
            // this pack either.
            let known = registry.type_of(&name).is_some()
                || registry
                    .id_of(&name)
                    .is_some_and(|id| !registry.is(id, BlockFlags::UNKNOWN));
            if !known {
                errors.push(ContentError::UnknownBlock { at: file, name });
                continue;
            }
        }
        files_of.insert(name.clone());
        match parse_ron_with::<AppearanceEntry>(&options, src) {
            Ok(entry) => {
                let origin = EntryAt {
                    pack_dir,
                    file: &file,
                    block: &name,
                    src,
                };
                check_entry(&origin, &entry, textures, errors);
                // Only a tapered stack says which part a segment is.
                let tapered = |registry: &BlockRegistry| {
                    registry
                        .type_of(&name)
                        .is_some_and(|block| registry.type_connects_vertically(block))
                };
                let in_parts = entry.drawings().any(|look| look.extras.parts.is_some());
                if in_parts && registry.is_some_and(|registry| !tapered(registry)) {
                    let at = match line_of(src, "parts:") {
                        Some(line) => format!("{file}:{line}: parts"),
                        None => format!("{file}: parts"),
                    };
                    errors.push(ContentError::OutOfRange {
                        at,
                        expected: "`parts` only on a `tapered` block, whose stack names its parts",
                    });
                }
                let fluid = |registry: &BlockRegistry| {
                    registry
                        .type_of(&name)
                        .and_then(|block| registry.default_state(block))
                        .is_some_and(|id| registry.fluid(id).is_some())
                };
                if entry.fluid.is_some() && registry.is_some_and(|registry| !fluid(registry)) {
                    let at = match line_of(src, "fluid:") {
                        Some(line) => format!("{file}:{line}: fluid"),
                        None => format!("{file}: fluid"),
                    };
                    errors.push(ContentError::OutOfRange {
                        at,
                        expected: "`fluid` only on a block with the `fluid` component",
                    });
                }
                if let (Some(offset), Some(registry)) = (entry.offset, registry)
                    && !registry.ids().any(|id| {
                        file_name_of(registry, id) == name
                            && takes_offset(registry, id, offset.offset())
                    })
                {
                    errors.push(ContentError::OutOfRange {
                        at: origin.at("offset:", "offset"),
                        expected: "`offset` only on a block with a `shape` that hides none of its \
                                   neighbours' faces, no branch and none that turns by less than \
                                   a quarter turn; on one of several cells, only `column: true` \
                                   with every cell above or under the first",
                    });
                }
                if let Some(registry) = registry
                    && entry.drawings().any(|look| look.translucent)
                    && registry.ids().any(|id| {
                        file_name_of(registry, id) == name && !takes_translucent(registry, id)
                    })
                {
                    errors.push(ContentError::OutOfRange {
                        at: origin.at("translucent:", "translucent"),
                        expected: "`translucent` only on a block with `opaque: false` and without \
                                   `render: cutout`; a fluid says it in its `fluid`",
                    });
                }
                if let Some(registry) = registry {
                    moving::check_block(&origin, &entry, registry, errors);
                    check_states(&origin, &entry, registry, errors);
                }
                check_connect(&origin, &entry, registry, tags, errors);
                entries.insert(name, entry);
            }
            Err(error) => errors.push(ContentError::Parse { file, error }),
        }
    }
    (entries, files_of)
}

/// The texture array's layers the entries use, by name, sorted.
struct UsedLayers<'a> {
    textures: Vec<&'a str>,
    /// `(base, overlay)` texture names.
    overlaid: Vec<(&'a str, &'a str)>,
    /// `(texture, speed in thousandths, with its glow)`.
    replays: Vec<(&'a str, i32, bool)>,
}

/// Layer numbers by name, for [`resolve`].
struct Layers<'a> {
    textures: BTreeMap<&'a str, u16>,
    overlaid: BTreeMap<(&'a str, &'a str), u16>,
}

/// The layers the entries use (only they become layers: the packs ship some textures for
/// later stages): the textures, sorted, then each (face texture, overlay) pair, sorted, then
/// each texture played at another speed or without its glow; checked against the layer cap, as
/// the entries' tints are against theirs. Unknown names are left out (`check_entry` reports them).
fn used_layers<'a>(
    folders: &str,
    entries: &'a BTreeMap<String, AppearanceEntry>,
    known: &PackTextures,
    errors: &mut Vec<ContentError>,
) -> UsedLayers<'a> {
    let (textures, tilings) = (&known.names, &known.tilings);
    let used: BTreeSet<&str> = entries
        .values()
        .flat_map(AppearanceEntry::played_textures)
        .filter(|&name| textures.contains(name))
        .collect();
    let overlaid: BTreeSet<(&str, &str)> = entries
        .values()
        .flat_map(AppearanceEntry::drawings)
        .flat_map(Drawing::overlaid)
        .filter(|&(base, overlay)| textures.contains(base) && textures.contains(overlay))
        .collect();
    let mut replays: BTreeSet<(&str, i32, bool)> = BTreeSet::new();
    for entry in entries.values() {
        let speeds: BTreeSet<i32> = match &entry.animation {
            Some(animation) => animation.speeds().collect(),
            None => BTreeSet::from([OWN_SPEED]),
        };
        let off = entry.glow.as_ref().is_some_and(BlockGlow::goes_off);
        for name in entry
            .played_textures()
            .filter(|&name| textures.contains(name))
        {
            let animated = known.animations.contains_key(name);
            let glow = known.glows.get(name);
            for &speed in &speeds {
                let ways = [true, false].into_iter().filter(|&glows| glows || off);
                replays.extend(
                    ways.filter_map(|glows| replay_of(animated, glow, speed, glows))
                        .map(|(speed, glows)| (name, speed, glows)),
                );
            }
        }
    }
    if used.len() + overlaid.len() + replays.len() >= MAX_TEXTURE_LAYERS {
        errors.push(ContentError::OutOfRange {
            at: folders.to_owned(),
            expected: "at most 255 textures, overlaid textures and textures played at another \
                       speed or without their glow used by blocks (256 array layers with the missing texture, the \
                       WebGPU minimum)",
        });
    }
    let tiles: usize = used
        .iter()
        .filter_map(|&name| tilings.get(name)?.method())
        .map(|method| usize::from(method.tiles()))
        .sum();
    if used.len() + overlaid.len() + replays.len() + tiles >= MAX_LAYER_NUMBERS {
        errors.push(ContentError::OutOfRange {
            at: folders.to_owned(),
            expected: "at most 4095 layer numbers: a texture, overlaid texture or texture at \
                       another speed takes one, a texture joining its neighbours one more a tile \
                       (47 for `full` and `compact`)",
        });
    }
    // White is the first of them (`BlockAppearances::tints`).
    let tints: BTreeSet<[u8; 3]> = entries
        .values()
        .filter_map(|entry| parse_hex_color(&entry.tint.as_ref()?.color))
        .filter(|color| *color != BlockAppearance::MISSING.tint)
        .collect();
    if tints.len() >= MAX_TINTS {
        errors.push(ContentError::OutOfRange {
            at: folders.to_owned(),
            expected: "at most 4095 different tint colours besides white: what a vertex can \
                       number",
        });
    }
    UsedLayers {
        textures: used.into_iter().collect(),
        overlaid: overlaid.into_iter().collect(),
        replays: replays.into_iter().collect(),
    }
}

/// The pack's textures by the stem of their file names, with their `.mossmeta` animations; an
/// error for each other entry, and for metadata without its image.
fn texture_set<S: AsRef<str>>(
    pack: &PackLooks<'_, S>,
    errors: &mut Vec<ContentError>,
) -> TextureSet {
    let mut textures = TextureSet::default();
    let shown = |file: &str| format!("{}/assets/textures/blocks/{file}", pack.dir);
    for file in pack.texture_files {
        let file = file.as_ref();
        match file_stem(file, "png") {
            Some(stem) => {
                textures
                    .names
                    .insert(stem.to_owned(), TextureMeta::default());
            }
            None if file_stem(file, TEXTURE_META_EXTENSION).is_some() => {}
            None => errors.push(ContentError::InvalidFileName {
                file: shown(file),
                extension: "png",
            }),
        }
    }
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    for (path, src) in pack.texture_meta_files {
        let (path, src) = (path.as_ref(), src.as_ref());
        let file = shown(path);
        let texture =
            file_stem(path, TEXTURE_META_EXTENSION).and_then(|stem| textures.names.get_mut(stem));
        let Some(texture) = texture else {
            errors.push(ContentError::OutOfRange {
                at: file,
                expected: "the PNG of the same name beside it",
            });
            continue;
        };
        match parse_ron_with::<TextureMeta>(&options, src) {
            Ok(meta) => {
                if meta.animation.is_some() && meta.tiles.is_some() {
                    errors.push(ContentError::OutOfRange {
                        at: format!("{file}: tiles"),
                        expected: "`animation` or `tiles`, not both",
                    });
                }
                if meta.tiles.as_ref().is_some_and(|tiles| !tiles.is_valid()) {
                    errors.push(ContentError::OutOfRange {
                        at: format!("{file}: tiles"),
                        expected: "1 to 256 tiles, weights adding up to 1 to 1024",
                    });
                }
                if let Some(Err(error)) = meta.animation.as_ref().map(TextureAnimation::check) {
                    errors.push(ContentError::Animation { file, error });
                }
                *texture = meta;
            }
            Err(error) => errors.push(ContentError::Parse { file, error }),
        }
    }
    textures.take_glows(shown, errors);
    textures
}

/// Every block the entry's `connect` names is in the registry, when there is one, and every tag
/// among `tags`.
fn check_connect(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: Option<&BlockRegistry>,
    tags: &BTreeMap<String, BlockTag>,
    errors: &mut Vec<ContentError>,
) {
    let at = |name: &str| origin.at(&format!("\"{name}\""), "connect.with");
    match entry.connect.as_ref().map(|connect| &connect.with) {
        Some(ConnectWith::Blocks(names)) => {
            let absent =
                |name: &&String| registry.is_some_and(|registry| registry.type_of(name).is_none());
            for name in names.iter().filter(absent) {
                errors.push(ContentError::UnknownBlock {
                    at: at(name),
                    name: name.clone(),
                });
            }
        }
        Some(ConnectWith::Tag(tag)) if !tags.contains_key(tag) => {
            errors.push(ContentError::UnknownTag {
                file: at(tag),
                tag: tag.clone(),
            });
        }
        _ => {}
    }
}

/// Every condition of the entry's `states`, `animation`, `glow` and `moving` names a property of
/// the block and values it has.
fn check_states(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let properties = registry
        .type_of(origin.block)
        .map_or(&[][..], |block| registry.properties(block));
    let drawn = entry.states.iter().map(|state| &state.when);
    let animated = entry.animation.iter().flat_map(|animation| {
        let states = animation.states.iter();
        states.map(|state| &state.when)
    });
    let glowing = entry.glow.iter().flat_map(|glow| {
        let states = glow.states.iter();
        states.map(|state| &state.when)
    });
    let moving = entry.moving.iter().enumerate().flat_map(|(i, part)| {
        let conditions = part.conditions();
        conditions.map(move |(field, when)| (format!("moving[{i}].{field}"), when))
    });
    let conditions = (drawn.enumerate().map(|(i, when)| ("states", i, when)))
        .chain((animated.enumerate()).map(|(i, when)| ("animation.states", i, when)))
        .chain((glowing.enumerate()).map(|(i, when)| ("glow.states", i, when)))
        .map(|(list, i, when)| (format!("{list}[{i}].when"), when))
        .chain(moving);
    for (field, when) in conditions {
        for (property, Condition(values)) in when {
            let known = properties
                .iter()
                .find(|known| known.name == *property)
                .is_some_and(|known| values.iter().all(|value| known.values.contains(value)));
            if !known {
                errors.push(ContentError::OutOfRange {
                    at: origin.at_one(&format!("\"{property}\""), &field),
                    expected: "a property of the block and values it has",
                });
            }
        }
    }
}

/// Where an appearance entry comes from, for its errors.
struct EntryAt<'a> {
    /// As messages name the pack folder (`content/mossholm`).
    pack_dir: &'a str,
    /// The file as messages name it (`content/ns/assets/blocks/block.ron`).
    file: &'a str,
    /// The block (type) the file draws (`ns:block`).
    block: &'a str,
    /// The file's text, to find a value's line.
    src: &'a str,
}

impl EntryAt<'_> {
    /// `file:line: field`, or `file: field` if the value cannot be found in the text.
    fn at(&self, needle: &str, field: &str) -> String {
        match line_of(self.src, needle) {
            Some(line) => format!("{}:{line}: {field}", self.file),
            None => format!("{}: {field}", self.file),
        }
    }

    /// [`Self::at`] for a field of one entry of a list, which its number tells: the line only when
    /// `needle` stands once in the file.
    fn at_one(&self, needle: &str, field: &str) -> String {
        if self.src.matches(needle).count() == 1 {
            self.at(needle, field)
        } else {
            format!("{}: {field}", self.file)
        }
    }

    /// An unknown texture `name` written at `at`: the block and the PNG that would provide it
    /// (owner's audit V3, O01-a).
    fn unknown_texture(&self, at: String, name: &str) -> ContentError {
        ContentError::UnknownTexture {
            at,
            block: self.block.to_owned(),
            texture: name.to_owned(),
            expected: format!("{}/assets/textures/blocks/{name}.png", self.pack_dir),
        }
    }
}

/// The rules serde cannot check: its looks' (`states::check_looks`), then those of what the
/// block has once.
fn check_entry(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    let at = |needle: &str, field: &str| origin.at(needle, field);
    states::check_looks(origin, entry, textures, errors);
    moving::check(origin, entry, textures, errors);
    if let Some(animation) = &entry.animation {
        let speeds = animation.states.iter().map(|states| states.speed);
        if speeds
            .chain([animation.speed])
            .any(|speed| speed.is_nan() || speed.abs() > MAX_ANIMATION_SPEED)
        {
            errors.push(ContentError::OutOfRange {
                at: at("animation:", "animation"),
                expected: "speeds between -8 and 8 times the texture's own",
            });
        }
        if animation
            .states
            .iter()
            .any(|states| states.when.is_empty() || states.when.values().any(|v| v.0.is_empty()))
        {
            errors.push(ContentError::OutOfRange {
                at: at("animation:", "animation.states"),
                expected: "a condition in each entry, with a value for each property",
            });
        }
        let animated = entry
            .all_textures()
            .flat_map(Textures::slots)
            .any(|(_, name, _)| textures.is_animated(name));
        if !animated {
            errors.push(ContentError::OutOfRange {
                at: at("animation:", "animation"),
                expected: "a texture of the block with a `.mossmeta` animation beside its PNG",
            });
        }
    }
    if let Some(glow) = &entry.glow {
        let mut states = glow.states.iter();
        if states.any(|state| state.when.is_empty() || state.when.values().any(|v| v.0.is_empty()))
        {
            errors.push(ContentError::OutOfRange {
                at: at("glow:", "glow.states"),
                expected: "a condition in each entry, with a value for each property",
            });
        }
        let mut glowing = entry
            .played_textures()
            .filter(|&name| textures.glows(name))
            .peekable();
        if glowing.peek().is_none() {
            errors.push(ContentError::OutOfRange {
                at: at("glow:", "glow"),
                expected: "a texture of the block with a `<name>_glow.png` beside its PNG",
            });
        }
        if glow.goes_off() && glowing.any(|name| textures.has_tiles(name)) {
            errors.push(ContentError::OutOfRange {
                at: at("glow:", "glow"),
                expected: "no glow turned off on a texture with tiles",
            });
        }
    }
    if let Some(problem) = entry.offset.as_ref().and_then(OffsetEntry::problem) {
        errors.push(ContentError::OutOfRange {
            at: at("offset:", "offset"),
            expected: problem,
        });
    }
    if let Some(Connect {
        with: ConnectWith::Blocks(names),
        ..
    }) = &entry.connect
        && names.is_empty()
    {
        errors.push(ContentError::EmptyTable(at("connect:", "connect.with")));
    }
    let tiles = |name: &str| textures.has_tiles(name);
    if entry.fluid.is_some() && entry.played_textures().any(tiles) {
        errors.push(ContentError::OutOfRange {
            at: at("fluid:", "fluid"),
            expected: "no texture with tiles on a fluid",
        });
    }
    if let Some(fluid) = &entry.fluid {
        if parse_hex_color(&fluid.fog_color).is_none() {
            errors.push(ContentError::InvalidColor {
                at: at("fog_color:", "fluid.fog_color"),
                value: fluid.fog_color.clone(),
            });
        }
        if !(1..=MAX_FLUID_FOG_DISTANCE).contains(&fluid.fog_distance) {
            errors.push(ContentError::OutOfRange {
                at: at("fog_distance:", "fluid.fog_distance"),
                expected: "1 to 1024 blocks",
            });
        }
        if let Some(flow) = &fluid.flow
            && !textures.contains(flow.as_str())
        {
            errors.push(origin.unknown_texture(at(&format!("\"{flow}\""), "fluid.flow"), flow));
        }
    }
}

/// A checked look as mesher data, drawn with `textures` (its own, or one of its parts').
fn resolve(look: Drawing<'_>, textures: &Textures, layers: &Layers<'_>) -> BlockAppearance {
    let mut appearance = BlockAppearance::MISSING;
    for (_, name, faces) in textures.slots() {
        let layer = layers.textures.get(name).copied().unwrap_or_default();
        for &face in faces {
            appearance.faces[face as usize] = FaceTexture {
                layer,
                flags: FaceFlags::default(),
            };
        }
    }
    if let Some(tint) = look.extras.tint {
        for face in &tint.faces {
            let flags = &mut appearance.faces[face.face() as usize].flags;
            *flags = flags.union(FaceFlags::TINTED);
        }
        appearance.tint = parse_hex_color(&tint.color).unwrap_or([255; 3]);
    }
    for face in look.extras.random_rotation.into_iter().flatten() {
        appearance.random_rotation[face.face() as usize] = true;
    }
    if let Some(overlay) = look.extras.overlay {
        for face in &overlay.faces {
            let face = face.face();
            let pair = (look.textures.texture_of(face), overlay.texture.as_str());
            let slot = &mut appearance.faces[face as usize];
            slot.layer = layers.overlaid.get(&pair).copied().unwrap_or_default();
            slot.flags = slot.flags.union(FaceFlags::OVERLAY);
        }
    }
    appearance
}

#[cfg(test)]
mod animation_tests;
#[cfg(test)]
mod connect_tests;
#[cfg(test)]
mod fluid_tests;
#[cfg(test)]
mod glow_tests;
#[cfg(test)]
mod moving_tests;
#[cfg(test)]
mod offset_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod states_tests;
#[cfg(test)]
mod translucent_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, GAME_TEXTURE_FILES, game_looks};
    use game_voxel::MISSING_TEXTURE_LAYER;

    fn shipped_registry() -> BlockRegistry {
        crate::test_support::shipped_registry()
    }

    /// A registry of air, `mossholm:a` and `mossholm:b`.
    fn small_registry() -> BlockRegistry {
        let files = [
            ("a.ron", "(color: (1, 2, 3))"),
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("b.ron", "(color: (1, 2, 3))"),
        ];
        crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
    }

    const TEXTURES: &[&str] = &["dirt.png", "grass_top.png", "stone.png"];

    fn load(files: &[(&str, &str)]) -> Result<ResolvedAppearances, LoadError> {
        load_engine_appearances(ENGINE_DIR, &small_registry(), files, TEXTURES)
    }

    fn errors(files: &[(&str, &str)]) -> Vec<ContentError> {
        match load(files) {
            Err(LoadError::Invalid(errors)) => errors,
            other => panic!("expected content errors, got {other:?}"),
        }
    }

    const B_STONE: (&str, &str) = ("b.ron", r#"(textures: all("stone"))"#);

    #[test]
    fn shipped_appearances_load() {
        let registry = shipped_registry();
        let resolved = load_appearances(&[game_looks()], &registry).unwrap();
        // The fluids (ADR 0047) are drawn with their still textures.
        for texture in ["water_still", "lava_still"] {
            assert!(
                resolved
                    .textures
                    .contains(&format!("mossholm_survival:{texture}"))
            );
        }
        let layer = |name: &str| {
            let name = format!("mossholm_survival:{name}");
            let i = resolved.textures.iter().position(|t| *t == name).unwrap();
            u16::try_from(i + 1).unwrap()
        };
        let grass = resolved
            .blocks
            .get(registry.id_of("mossholm_survival:grass_block").unwrap());
        assert_eq!(grass.face(Face::PosY).layer, layer("grass_block_top"));
        assert!(grass.face(Face::PosY).flags.contains(FaceFlags::TINTED));
        assert_eq!(grass.face(Face::NegY).layer, layer("dirt"));
        assert_eq!(grass.face(Face::NegY).flags, FaceFlags::default());
        // The sides: the grass fringe overlaid on the dirt, one layer after the textures.
        assert_eq!(
            resolved.overlaid,
            [OverlaidLayer {
                base: "mossholm_survival:dirt".to_owned(),
                overlay: "mossholm_survival:grass_block_side_overlay".to_owned(),
            }]
        );
        let overlaid = u16::try_from(resolved.textures.len() + 1).unwrap();
        for face in SIDES {
            assert_eq!(grass.face(face).layer, overlaid, "{face:?}");
            assert_eq!(grass.face(face).flags, FaceFlags::OVERLAY, "{face:?}");
        }
        // Only as an overlay: no layer of its own.
        assert!(
            !resolved
                .textures
                .iter()
                .any(|t| t == "mossholm_survival:grass_block_side_overlay")
        );
        assert_eq!(grass.tint, [0x8c, 0xb9, 0x50]);
        // No face turns: the top tiles with itself and stays aligned with the side's fringe.
        assert_eq!(grass.random_rotation, [false; 6]);
        let log_of = |axis: &str| {
            resolved.blocks.get(
                registry
                    .id_of(&format!("mossholm_survival:oak_log[axis={axis}]"))
                    .unwrap(),
            )
        };
        let log = log_of("y");
        assert_eq!(log.face(Face::PosY).layer, layer("oak_log_top"));
        assert_eq!(log.face(Face::NegY).layer, layer("oak_log_top"));
        assert_eq!(log.face(Face::PosZ).layer, layer("oak_log_side"));
        assert_eq!(log.random_rotation, [false; 6], "bark has a vertical grain");
        // Step B1-9: a lying log shows its rings on the ends of its axis and its bark, its grain
        // along the axis, on the four other faces; since step B3-5c the images turn as the
        // log's shape does (`oriented`), so opposite faces turn opposite ways.
        let (top, side) = (layer("oak_log_top"), layer("oak_log_side"));
        let faces = |log: BlockAppearance| -> Vec<(u16, u8)> {
            log.faces
                .iter()
                .map(|face| (face.layer, face.flags.quarter_turns()))
                .collect()
        };
        assert_eq!(
            faces(log),
            [
                (side, 0),
                (side, 0),
                (top, 0),
                (top, 0),
                (side, 0),
                (side, 0)
            ]
        );
        assert_eq!(
            faces(log_of("x")),
            [
                (top, 1),
                (top, 1),
                (side, 1),
                (side, 1),
                (side, 3),
                (side, 1)
            ]
        );
        assert_eq!(
            faces(log_of("z")),
            [
                (side, 1),
                (side, 3),
                (side, 0),
                (side, 2),
                (top, 2),
                (top, 0)
            ]
        );
        let rotation_of = |name: &str| {
            resolved
                .blocks
                .get(registry.id_of(name).unwrap())
                .random_rotation
        };
        // The owner's choice of 2026-12-21: dirt, stone and planks no longer turn.
        assert_eq!(
            rotation_of("mossholm_survival:oak_leaves[placed=false]"),
            [true; 6]
        );
        assert_eq!(
            rotation_of("mossholm_survival:cobblestone"),
            rotating(&[Face::PosY, Face::NegY]),
            "baked light from above: sides stay upright"
        );
        assert_eq!(rotation_of("mossholm_survival:stone"), [false; 6]);
        // Every block but air is textured from the pack.
        for (id, name, _, _) in registry.iter().skip(1) {
            let appearance = resolved.blocks.get(id);
            assert!(
                appearance
                    .faces
                    .iter()
                    .all(|f| f.layer != MISSING_TEXTURE_LAYER),
                "{name}"
            );
        }
    }

    /// A world that still holds `mossholm:gone`, a block its pack no longer defines (ADR 0009):
    /// the placeholder needs no appearance file, gets the missing texture, and a leftover
    /// file for it is still an unknown block.
    #[test]
    fn a_world_placeholder_needs_no_appearance() {
        let table: Vec<_> = ["mossholm:air", "mossholm:gone", "mossholm:a", "mossholm:b"]
            .iter()
            .enumerate()
            .map(|(i, name)| game_voxel::BlockNameRow {
                id: BlockId(u16::try_from(i).unwrap()),
                name: (*name).to_owned(),
            })
            .collect();
        let world = crate::assign_block_ids(&small_registry(), &table).unwrap();
        assert_eq!(world.placeholders, ["mossholm:gone"]);
        let a = ("a.ron", r#"(textures: all("dirt"))"#);
        let resolved =
            load_engine_appearances(ENGINE_DIR, &world.registry, &[a, B_STONE], TEXTURES).unwrap();
        assert_eq!(resolved.blocks.get(BlockId(1)), BlockAppearance::MISSING);
        assert_ne!(resolved.blocks.get(BlockId(2)), BlockAppearance::MISSING);
        let leftover = ("gone.ron", r#"(textures: all("dirt"))"#);
        match load_engine_appearances(
            ENGINE_DIR,
            &world.registry,
            &[a, B_STONE, leftover],
            TEXTURES,
        ) {
            Err(LoadError::Invalid(errors)) => assert!(
                matches!(&errors[..], [ContentError::UnknownBlock { name, .. }] if name == "mossholm:gone"),
                "{errors:?}"
            ),
            other => panic!("expected an unknown block, got {other:?}"),
        }
    }

    #[test]
    fn layers_are_the_used_textures_sorted_after_the_missing_one() {
        let resolved = load(&[
            (
                "a.ron",
                r#"(textures: top_bottom_side(top: "stone", bottom: "dirt", side: "dirt"))"#,
            ),
            B_STONE,
        ])
        .unwrap();
        // `grass_top.png` exists but no block uses it.
        // Named by their pack (ADR 0039 amendment).
        assert_eq!(resolved.textures, ["mossholm:dirt", "mossholm:stone"]);
        let a = resolved.blocks.get(BlockId(1));
        assert_eq!(a.face(Face::PosY).layer, 2);
        assert_eq!(a.face(Face::NegY).layer, 1);
        assert_eq!(a.face(Face::PosX).layer, 1);
        assert_eq!(a.tint, [255; 3], "untinted blocks are white");
        assert_eq!(resolved.blocks.get(BlockId::AIR), BlockAppearance::MISSING);
    }

    /// The audit's witness T1 (step B3-5c, ADR 0034 decision 4): an oriented block's front
    /// texture, its front shape and its front support turn together, in the four facings; its
    /// top turns with it. The file names its faces in the local frame (`front`, `left`...).
    #[test]
    fn an_oriented_blocks_texture_shape_and_support_turn_together() {
        let registry = crate::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                (
                    "oven.ron",
                    "(color: (1, 2, 3), components: [orientable(family: horizontal), \
                     shape(collision: boxes([(0, 0, 0, 16, 16, 8)])), \
                     support(faces: { front: full, back: none, left: none, right: none, up: none, down: none })])",
                ),
            ],
        )
        .unwrap();
        let resolved = load_engine_appearances(
            ENGINE_DIR,
            &registry,
            &[(
                "oven.ron",
                r##"(textures: faces(front: "grass_top", back: "stone", left: "stone", right: "stone", up: "dirt", down: "stone"), tint: (faces: [front], color: "#808080"))"##,
            )],
            TEXTURES,
        )
        .unwrap();
        let layer = |name: &str| {
            u16::try_from(
                TEXTURES
                    .iter()
                    .position(|t| *t == format!("{name}.png"))
                    .unwrap()
                    + 1,
            )
            .unwrap()
        };
        for (facing, front, top_turns) in [
            ("north", Face::NegZ, 0),
            ("east", Face::PosX, 1),
            ("south", Face::PosZ, 2),
            ("west", Face::NegX, 3),
        ] {
            let id = registry
                .id_of(&format!("mossholm:oven[facing={facing}]"))
                .unwrap();
            let look = resolved.blocks.get(id);
            let shows_front: Vec<Face> = Face::ALL
                .into_iter()
                .filter(|&face| look.face(face).layer == layer("grass_top"))
                .collect();
            let supports: Vec<Face> = Face::ALL
                .into_iter()
                .filter(|&face| registry.support_offered(id, face) == game_voxel::FaceSupport::Full)
                .collect();
            assert_eq!(shows_front, [front], "{facing}");
            assert_eq!(supports, [front], "{facing}");
            // The tint named for the front follows it too.
            assert!(
                look.face(front).flags.contains(FaceFlags::TINTED),
                "{facing}"
            );
            assert_eq!(
                Face::ALL
                    .into_iter()
                    .filter(|&face| look.face(face).flags.contains(FaceFlags::TINTED))
                    .count(),
                1
            );
            assert_eq!(look.face(Face::PosY).layer, layer("dirt"), "{facing}");
            assert_eq!(
                look.face(Face::PosY).flags.quarter_turns(),
                top_turns,
                "{facing}"
            );
        }
    }

    #[test]
    fn per_face_textures_follow_the_compass() {
        let resolved = load(&[
            (
                "a.ron",
                r#"(textures: faces(north: "dirt", south: "stone", east: "grass_top",
                    west: "dirt", up: "stone", down: "grass_top"))"#,
            ),
            B_STONE,
        ])
        .unwrap();
        // Layers: dirt 1, grass_top 2, stone 3.
        let a = resolved.blocks.get(BlockId(1));
        let layers = [
            (Face::NegZ, 1),
            (Face::PosZ, 3),
            (Face::PosX, 2),
            (Face::NegX, 1),
            (Face::PosY, 3),
            (Face::NegY, 2),
        ];
        for (face, layer) in layers {
            assert_eq!(a.face(face).layer, layer, "{face:?}");
        }
    }

    #[test]
    fn tint_flags_only_the_listed_faces() {
        let resolved = load(&[
            (
                "a.ron",
                r##"(textures: all("grass_top"), tint: (faces: [up, north], color: "#78bc60"))"##,
            ),
            B_STONE,
        ])
        .unwrap();
        let a = resolved.blocks.get(BlockId(1));
        for face in ALL_FACES {
            let tinted = matches!(face, Face::PosY | Face::NegZ);
            assert_eq!(
                a.face(face).flags.contains(FaceFlags::TINTED),
                tinted,
                "{face:?}"
            );
        }
        assert_eq!(a.tint, [0x78, 0xbc, 0x60]);
    }

    #[test]
    fn overlays_get_one_layer_per_base_after_the_textures() {
        // `a` overlays grass on its dirt sides and its stone bottom; `b` shares the dirt pair.
        let files = [
            (
                "a.ron",
                r##"(
    textures: faces(north: "dirt", south: "dirt", east: "dirt", west: "dirt", up: "grass_top",
                    down: "stone"),
    tint: (faces: [up], color: "#8cb950"),
    overlay: (texture: "grass_top", faces: [north, south, down]),
)"##,
            ),
            (
                "b.ron",
                r#"(textures: all("dirt"), overlay: (texture: "grass_top", faces: [up]))"#,
            ),
        ];
        let resolved = load(&files).unwrap();
        assert_eq!(
            resolved.textures,
            ["mossholm:dirt", "mossholm:grass_top", "mossholm:stone"]
        );
        let pair = |base: &str| OverlaidLayer {
            base: format!("mossholm:{base}"),
            overlay: "mossholm:grass_top".to_owned(),
        };
        // Sorted after the three textures: (dirt, grass_top) is layer 4, (stone, ..) layer 5.
        assert_eq!(resolved.overlaid, [pair("dirt"), pair("stone")]);
        let a = resolved.blocks.get(BlockId(1));
        let b = resolved.blocks.get(BlockId(2));
        for (face, layer) in [(Face::NegZ, 4), (Face::PosZ, 4), (Face::NegY, 5)] {
            assert_eq!(a.face(face).layer, layer, "{face:?}");
            assert_eq!(a.face(face).flags, FaceFlags::OVERLAY, "{face:?}");
        }
        // Faces without the overlay keep their own texture and flags.
        assert_eq!(a.face(Face::PosX).layer, 1);
        assert_eq!(a.face(Face::PosX).flags, FaceFlags::default());
        assert_eq!(a.face(Face::PosY).flags, FaceFlags::TINTED);
        // No tint: the overlay is multiplied by white.
        assert_eq!(b.face(Face::PosY).layer, 4);
        assert_eq!(b.face(Face::PosY).flags, FaceFlags::OVERLAY);
        assert_eq!(b.tint, [255; 3]);
    }

    #[test]
    fn bad_overlays_are_reported_with_their_line() {
        let errors = errors(&[
            (
                "a.ron",
                "(
    textures: all(\"dirt\"),
    overlay: (texture: \"moss\", faces: []),
)",
            ),
            (
                "b.ron",
                "(
    textures: all(\"dirt\"),
    tint: (faces: [up], color: \"#8cb950\"),
                     overlay: (texture: \"grass_top\", faces: [north, up]),
)",
            ),
        ]);
        let messages: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(messages.len(), 3, "{messages:#?}");
        assert!(
            messages[0].contains("a.ron:3: overlay.texture") && messages[0].contains("moss"),
            "{messages:#?}"
        );
        assert!(
            messages[1].contains("a.ron:3: overlay.faces"),
            "{messages:#?}"
        );
        assert!(
            messages[2].contains("b.ron:4: overlay.faces")
                && messages[2].contains("not also in tint.faces"),
            "{messages:#?}"
        );
    }

    /// `random_rotation` as resolved: `true` on the given faces.
    fn rotating(faces: &[Face]) -> [bool; 6] {
        let mut rotation = [false; 6];
        for &face in faces {
            rotation[face as usize] = true;
        }
        rotation
    }

    #[test]
    fn random_rotation_marks_only_the_listed_faces() {
        let resolved = load(&[
            (
                "a.ron",
                r#"(textures: all("stone"), random_rotation: [up, north, down])"#,
            ),
            B_STONE,
        ])
        .unwrap();
        let a = resolved.blocks.get(BlockId(1));
        assert_eq!(
            a.random_rotation,
            rotating(&[Face::PosY, Face::NegZ, Face::NegY])
        );
        // Default: nothing rotates, and rotation never touches layers or flags.
        let b = resolved.blocks.get(BlockId(2));
        assert_eq!(b.random_rotation, [false; 6]);
        assert_eq!(a.faces, b.faces);
    }

    #[test]
    fn bad_random_rotations_are_reported_with_their_line() {
        let found = errors(&[
            (
                "a.ron",
                "(
    textures: all(\"stone\"),
    random_rotation: [],
)",
            ),
            (
                "b.ron",
                "(
    textures: all(\"stone\"),
    random_rotation: [up, top],
)",
            ),
        ]);
        let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_eq!(shown.len(), 2, "{shown:#?}");
        assert_eq!(
            shown[0],
            "content/mossholm/assets/blocks/a.ron:3: random_rotation: must not be empty"
        );
        assert!(
            shown[1].starts_with("content/mossholm/assets/blocks/b.ron:3:")
                && shown[1].contains("top"),
            "{}",
            shown[1]
        );
    }

    #[test]
    fn unknown_textures_name_their_file_line_and_field() {
        let found = errors(&[
            (
                "a.ron",
                "(\n    textures: top_bottom_side(\n        top: \"stone\",\n        bottom: \"dirt\",\n        side: \"cobble\",\n    ),\n)",
            ),
            // The comment line naming it is skipped.
            ("b.ron", "// \"granite\" soon\n(textures: all(\"granite\"))"),
        ]);
        assert_eq!(
            found,
            [
                ContentError::UnknownTexture {
                    at: "content/mossholm/assets/blocks/a.ron:5: textures.side".into(),
                    block: "mossholm:a".into(),
                    texture: "cobble".into(),
                    expected: "content/mossholm/assets/textures/blocks/cobble.png".into(),
                },
                ContentError::UnknownTexture {
                    at: "content/mossholm/assets/blocks/b.ron:2: textures".into(),
                    block: "mossholm:b".into(),
                    texture: "granite".into(),
                    expected: "content/mossholm/assets/textures/blocks/granite.png".into(),
                },
            ]
        );
        assert_eq!(
            found[0].to_string(),
            "content/mossholm/assets/blocks/a.ron:5: textures.side: block `mossholm:a`: unknown \
             texture `cobble`, expected the file `content/mossholm/assets/textures/blocks/cobble.png`"
        );
    }

    /// Owner's audit V3, D12.2 (O01): the shipped packs with one texture file gone; each error
    /// names the appearance file and line, the block it draws, and the PNG expected.
    #[test]
    fn a_missing_texture_names_its_file_block_and_resource() {
        let textures: Vec<&str> = GAME_TEXTURE_FILES
            .iter()
            .copied()
            .filter(|&name| name != "cobblestone.png")
            .collect();
        assert_eq!(textures.len() + 1, GAME_TEXTURE_FILES.len());
        let looks = PackLooks {
            texture_files: &textures[..],
            ..game_looks()
        };
        let found = match load_appearances(&[looks], &shipped_registry()) {
            Err(LoadError::Invalid(errors)) => errors,
            other => panic!("expected content errors, got {other:?}"),
        };
        let unknown = |file: &str, line: usize| ContentError::UnknownTexture {
            at: format!("content/mossholm_survival/assets/blocks/{file}.ron:{line}: textures"),
            block: format!("mossholm_survival:{file}"),
            texture: "cobblestone".into(),
            expected: "content/mossholm_survival/assets/textures/blocks/cobblestone.png".into(),
        };
        // Five files draw with it; a block with states (the slab) is named by its type.
        assert_eq!(
            found,
            [
                unknown("cobblestone", 4),
                // Generated files (audit D05): two header lines before the appearance's own.
                unknown("cobblestone_slab", 7),
                unknown("cobblestone_stairs", 7),
                unknown("cobblestone_wall", 7),
                unknown("lever", 8),
            ]
        );
        assert_eq!(
            found[1].to_string(),
            "content/mossholm_survival/assets/blocks/cobblestone_slab.ron:7: textures: block \
             `mossholm_survival:cobblestone_slab`: unknown texture `cobblestone`, expected the file \
             `content/mossholm_survival/assets/textures/blocks/cobblestone.png`"
        );
    }

    /// A type of several states without its file is reported once, in the strict check and in
    /// the client's tolerant resolution (each state drawn with the missing texture).
    #[test]
    fn a_missing_appearance_is_reported_once_per_type() {
        let registry = crate::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                (
                    "furnace.ron",
                    "(color: (1, 2, 3), components: [orientable(family: horizontal)])",
                ),
            ],
        )
        .unwrap();
        let found = match load_engine_appearances(ENGINE_DIR, &registry, &[], TEXTURES) {
            Err(LoadError::Invalid(errors)) => errors,
            other => panic!("expected content errors, got {other:?}"),
        };
        let missing = found
            .iter()
            .filter(|error| matches!(error, ContentError::MissingEntry { .. }))
            .count();
        assert_eq!(missing, 1, "{found:?}");
        let pack = parse_engine_appearances::<&str>(ENGINE_DIR, &[], TEXTURES).unwrap();
        assert_eq!(pack.resolve(&registry).missing, ["mossholm:furnace"]);
    }

    #[test]
    fn every_block_but_air_needs_an_appearance_and_air_has_none() {
        let found = errors(&[("air.ron", r#"(textures: all("stone"))"#), B_STONE]);
        assert_eq!(
            found,
            [
                ContentError::OutOfRange {
                    at: "content/mossholm/assets/blocks/air.ron".into(),
                    expected: "no appearance for `mossholm:air`, which is never drawn",
                },
                ContentError::MissingEntry {
                    at: "content/mossholm/assets/blocks".into(),
                    name: "mossholm:a".into(),
                },
            ]
        );
    }

    #[test]
    fn appearance_of_an_unknown_block_is_reported() {
        let found = errors(&[
            ("a.ron", r#"(textures: all("stone"))"#),
            B_STONE,
            ("c.ron", r#"(textures: all("stone"))"#),
        ]);
        assert_eq!(
            found,
            [ContentError::UnknownBlock {
                at: "content/mossholm/assets/blocks/c.ron".into(),
                name: "mossholm:c".into(),
            }]
        );
    }

    #[test]
    fn bad_tints_parse_errors_and_file_names_are_all_reported() {
        let found = errors(&[
            (
                "a.ron",
                "(\n    textures: all(\"stone\"),\n    tint: (faces: [], color: \"#9AA82E\"),\n)",
            ),
            ("b.ron", r#"(textures: all("stone"), color: (1, 2, 3))"#),
            ("B.ron", r#"(textures: all("stone"))"#),
        ]);
        let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_eq!(shown.len(), 4, "{shown:#?}");
        assert_eq!(
            shown[0],
            "content/mossholm/assets/blocks/a.ron:3: tint.faces: must not be empty"
        );
        assert_eq!(
            shown[1],
            "content/mossholm/assets/blocks/a.ron:3: tint.color: invalid colour `#9AA82E`, expected \
             `#rrggbb` (lowercase)"
        );
        assert!(
            shown[2].starts_with("content/mossholm/assets/blocks/b.ron:1:")
                && shown[2].contains("Unexpected field named `color`"),
            "{}",
            shown[2]
        );
        assert_eq!(
            shown[3],
            "content/mossholm/assets/blocks/B.ron: invalid file name, expected `[a-z0-9_]+.ron` \
             directly in the folder"
        );
    }

    #[test]
    fn bad_texture_file_names_are_reported() {
        let found = match load_engine_appearances(
            ENGINE_DIR,
            &small_registry(),
            &[("a.ron", r#"(textures: all("stone"))"#), B_STONE],
            &[
                "stone.png",
                "Stone.png",
                "stone.png.bak",
                "stone.jpg",
                "old/",
            ],
        ) {
            Err(LoadError::Invalid(errors)) => errors,
            other => panic!("{other:?}"),
        };
        let files: Vec<_> = found
            .iter()
            .map(|e| match e {
                ContentError::InvalidFileName { file, extension } => {
                    assert_eq!(*extension, "png");
                    file.as_str()
                }
                other => panic!("{other}"),
            })
            .collect();
        assert_eq!(
            files,
            [
                "content/mossholm/assets/textures/blocks/Stone.png",
                "content/mossholm/assets/textures/blocks/stone.png.bak",
                "content/mossholm/assets/textures/blocks/stone.jpg",
                "content/mossholm/assets/textures/blocks/old/",
            ]
        );
    }

    #[test]
    fn more_textures_than_array_layers_are_refused() {
        // 255 used textures + the missing one = 256 layers: accepted; one more is not.
        let names: Vec<String> = (0..256).map(|i| format!("t{i}")).collect();
        let pngs: Vec<String> = names.iter().map(|n| format!("{n}.png")).collect();
        let faces = |n: &[String]| {
            format!(
                r#"(textures: faces(north: "{}", south: "{}", east: "{}", west: "{}", up: "{}", down: "{}"))"#,
                n[0], n[1], n[2], n[3], n[4], n[5]
            )
        };
        let mut blocks = vec![(
            "air.ron".to_owned(),
            "(solid: false, color: (0, 0, 0))".to_owned(),
        )];
        let mut appearances = Vec::new();
        for (i, chunk) in names.chunks(6).enumerate() {
            let mut six = chunk.to_vec();
            six.resize(6, chunk[0].clone());
            blocks.push((format!("b{i:02}.ron"), "(color: (1, 2, 3))".to_owned()));
            appearances.push((format!("b{i:02}.ron"), faces(&six)));
        }
        let registry = crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
        let too_many = load_engine_appearances(ENGINE_DIR, &registry, &appearances, &pngs);
        assert!(
            matches!(&too_many, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
            "{too_many:?}"
        );
        // Drop `t255` (the last block's only texture) for a `t0` face: 255 textures fit.
        if let Some(last) = appearances.last_mut() {
            last.1 = last.1.replace("t255", "t0");
        }
        let fits = load_engine_appearances(ENGINE_DIR, &registry, &appearances, &pngs).unwrap();
        assert_eq!(fits.textures.len() + 1, MAX_TEXTURE_LAYERS);
        // An overlaid layer is a layer too: the same 255 textures plus one overlay do not fit.
        if let Some(last) = appearances.last_mut() {
            last.1 = last
                .1
                .replacen('(', "(overlay: (texture: \"t1\", faces: [up]), ", 1);
        }
        let overlaid = load_engine_appearances(ENGINE_DIR, &registry, &appearances, &pngs);
        assert!(
            matches!(&overlaid, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
            "{overlaid:?}"
        );
    }

    /// More tints than a vertex can number were drawn white, and nothing said so (audit A65).
    #[test]
    fn too_many_tints_are_refused() {
        let files = |tints: u32| -> Vec<(String, String)> {
            (0..tints)
                .map(|i| {
                    (
                        format!("b{i}.ron"),
                        format!(
                            r##"(textures: all("stone"), tint: (faces: [up], color: "#{i:06x}"))"##
                        ),
                    )
                })
                .collect()
        };
        let parse = |files: &[(String, String)]| {
            parse_engine_appearances(ENGINE_DIR, files, &["stone.png".to_owned()])
        };
        let mut most = files(4095);
        // White is always there: a block tinted white takes no other place.
        most.push((
            "white.ron".to_owned(),
            r##"(textures: all("stone"), tint: (faces: [up], color: "#ffffff"))"##.to_owned(),
        ));
        assert!(parse(&most).is_ok());
        let too_many = parse(&files(4096));
        assert!(
            matches!(&too_many, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
            "{too_many:?}"
        );
    }

    /// Step N8-5: the tolerant path gives the shipped registry exactly what the strict one does.
    #[test]
    fn the_shipped_packs_resolve_the_same_both_ways() {
        let registry = shipped_registry();
        let strict = load_appearances(&[game_looks()], &registry).unwrap();
        let pack = parse_appearances(&[game_looks()]).unwrap();
        assert_eq!(pack.textures, strict.textures);
        let tolerant = pack.resolve(&registry);
        assert_eq!(tolerant.blocks, strict.blocks);
        assert!(tolerant.missing.is_empty());
    }

    /// Forests stage B3 (ADR 0022 amendment of 2026-12-21, bark along each box): a branching
    /// state lying along x or z looks exactly as its wood's log lying on that axis (the same
    /// files, turned by the same rule), and stands upright as the log's `axis=y`; a block that
    /// is not branching has no lying look.
    #[test]
    fn a_branch_lies_along_each_axis_as_its_log_does() {
        let registry = shipped_registry();
        let resolved = load_appearances(&[game_looks()], &registry).unwrap();
        let id = |key: &str| registry.id_of(&format!("mossholm_survival:{key}")).unwrap();
        for radius in [1, 4, 7] {
            let branch = id(&format!("oak_branch[radius={radius}]"));
            for (axis, log) in [(0, "x"), (1, "y"), (2, "z")] {
                assert_eq!(
                    resolved.blocks.get_along(branch, axis),
                    resolved.blocks.get(id(&format!("oak_log[axis={log}]"))),
                    "radius {radius}, axis {log}"
                );
            }
        }
        // The log itself has no lying look: it is drawn by its own state's.
        let log = id("oak_log[axis=y]");
        assert_eq!(resolved.blocks.get_along(log, 0), resolved.blocks.get(log));
    }

    /// Step N8-5 (decision D11): against the server's registry, a block the client has no
    /// file for is drawn with the missing texture tinted by its map colour and listed; a file
    /// for a block the registry lacks is ignored; a world's placeholder keeps the plain
    /// missing texture and is not listed.
    #[test]
    fn a_server_registry_resolves_tolerantly() {
        let files = [
            ("a.ron", r#"(textures: all("stone"))"#),
            ("gone.ron", r#"(textures: all("dirt"))"#),
        ];
        let pack = parse_engine_appearances(ENGINE_DIR, &files, TEXTURES).unwrap();
        assert_eq!(
            pack.textures,
            ["mossholm:dirt", "mossholm:stone"],
            "every file's textures are layers"
        );
        // air, `mossholm:a` (a file), `mossholm:b` (no file, map colour (1, 2, 3)), and a placeholder.
        let registry = BlockRegistry::new(vec![
            game_voxel::BlockDef {
                name: AIR_NAME.to_owned(),
                flags: BlockFlags::default(),
                color: [0; 3],
            },
            game_voxel::BlockDef {
                name: "mossholm:a".to_owned(),
                flags: BlockFlags::SOLID,
                color: [9; 3],
            },
            game_voxel::BlockDef {
                name: "mossholm:b".to_owned(),
                flags: BlockFlags::SOLID,
                color: [1, 2, 3],
            },
            game_voxel::BlockDef {
                name: "mossholm:old".to_owned(),
                flags: BlockFlags::UNKNOWN_BLOCK,
                color: crate::UNKNOWN_BLOCK_COLOR,
            },
        ])
        .unwrap();
        let resolved = pack.resolve(&registry);
        assert_eq!(resolved.missing, ["mossholm:b"]);
        let a = resolved.blocks.get(BlockId(1));
        assert!(
            a.faces.iter().all(|face| face.layer == 2),
            "stone is layer 2"
        );
        let b = resolved.blocks.get(BlockId(2));
        assert!(
            b.faces
                .iter()
                .all(|face| face.layer == MISSING_TEXTURE_LAYER
                    && face.flags.contains(FaceFlags::TINTED))
        );
        assert_eq!(b.tint, [1, 2, 3]);
        assert_eq!(resolved.blocks.get(BlockId(3)), BlockAppearance::MISSING);
        assert_eq!(resolved.blocks.get(BlockId::AIR), BlockAppearance::MISSING);
    }

    /// The pack's own rules still hold without a registry: an unknown texture is an error.
    #[test]
    fn appearance_files_are_checked_without_a_registry() {
        let files = [("a.ron", r#"(textures: all("nope"))"#)];
        assert!(parse_engine_appearances(ENGINE_DIR, &files, TEXTURES).is_err());
        let air = [("air.ron", r#"(textures: all("stone"))"#)];
        assert!(parse_engine_appearances(ENGINE_DIR, &air, TEXTURES).is_err());
    }

    /// Two packs may both ship `stone.png` (ADR 0039 amendment): each file draws its own pack's
    /// block with its own pack's texture, every layer named by its pack, and a block without a
    /// file is looked for in its own pack's folder.
    #[test]
    fn two_packs_textures_of_one_name_are_two_layers() {
        let engine = r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#;
        let game = r#"(id: "stone_age", version: "1.0.0", api_version: 1,
                       depends: [(id: "mossholm", version: "^0.1")])"#;
        let engine_blocks = [
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("marker.ron", "(color: (1, 2, 3))"),
        ];
        let game_blocks = [
            ("stone.ron", "(color: (1, 2, 3))"),
            ("gap.ron", "(color: (1, 2, 3))"),
        ];
        let registry = crate::load_packs(&[
            crate::PackSource {
                dir: "content/mossholm",
                manifest: engine,
                block_files: &engine_blocks,
                tag_files: &[],
            },
            crate::PackSource {
                dir: "content/stone_age",
                manifest: game,
                block_files: &game_blocks,
                tag_files: &[],
            },
        ])
        .unwrap()
        .registry;
        let engine_looks = [("marker.ron", r#"(textures: all("stone"))"#)];
        let game_looks = [("stone.ron", r#"(textures: all("stone"))"#)];
        let stone = ["stone.png"];
        let packs = [
            PackLooks {
                dir: "content/mossholm",
                id: "mossholm",
                appearance_files: &engine_looks[..],
                texture_files: &stone[..],
                texture_meta_files: &[],
                tags: &BTreeMap::new(),
            },
            PackLooks {
                dir: "content/stone_age",
                id: "stone_age",
                appearance_files: &game_looks[..],
                texture_files: &stone[..],
                texture_meta_files: &[],
                tags: &BTreeMap::new(),
            },
        ];
        match load_appearances(&packs, &registry) {
            Err(LoadError::Invalid(errors)) => assert_eq!(
                errors,
                [ContentError::MissingEntry {
                    at: "content/stone_age/assets/blocks".into(),
                    name: "stone_age:gap".into(),
                }]
            ),
            other => panic!("expected the missing file, got {other:?}"),
        }
        let parsed = parse_appearances(&packs).unwrap();
        assert_eq!(parsed.textures, ["mossholm:stone", "stone_age:stone"]);
        let resolved = parsed.resolve(&registry);
        let layer = |name: &str| {
            resolved
                .blocks
                .get(registry.id_of(name).unwrap())
                .face(Face::PosY)
                .layer
        };
        assert_eq!(layer("mossholm:marker"), 1);
        assert_eq!(layer("stone_age:stone"), 2);
        assert_eq!(resolved.missing, ["stone_age:gap"]);
    }
}
